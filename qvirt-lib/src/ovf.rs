// SPDX-License-Identifier: GPL-3.0-only

//! An appliance's descriptor (`.ovf`, alone or in an `.ova`) read for import. VirtualBox's export
//! carries the machine's own settings (`vbox:Machine`): they are read as a `.vbox` is, its
//! drives' disks being the appliance's by their UUID, and the same notes come of them. Another
//! program's appliance (`VMware`, Proxmox and others) is read from the standard sections: the
//! processors, memory, controllers, disks, CD drives, cards and USB of `VirtualHardwareSection`,
//! `VMware`'s firmware setting and the system `OperatingSystemSection` names. Its cards come on NAT.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::hardware::{DiskBus, Firmware, Nic, Usb};
use crate::network::{self, Network};
use crate::ova::Member;
use crate::template::{self, Template};
use crate::vbox::{
    self, ImportNote, Medium, NOTE_CD_EMPTY, NOTE_CONTROLLER, NOTE_FLOPPY, NOTE_NETWORK_NAMED, NOTE_NIC_MODEL, NOTE_UEFI_VARIABLES, Parts, Plan,
    SourceDisk, child, children,
};

/// An attribute by its local name, in any namespace: OVF's are `ovf:id`, `VMware`'s `vmw:key`.
fn attr<'a>(node: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes().find(|attribute| attribute.name() == name).map(|attribute| attribute.value())
}

/// The text of the child element `name` of `node`, trimmed; empty when it has none.
fn field<'a>(node: roxmltree::Node<'a, '_>, name: &'static str) -> &'a str {
    child(node, name).and_then(|node| node.text()).map_or("", str::trim)
}

/// The template of a system as a front end has it, else the generic one.
fn template(id: &str) -> &'static Template {
    template::find(id).or_else(|| template::find("other")).unwrap_or(&template::TEMPLATES[0])
}

/// The template of a `VMware` guest type (`vmw:osType`, as `windows9_64Guest`); `None` for one it
/// names none of.
fn vmware_template(os_type: &str) -> Option<&'static str> {
    let lower = os_type.to_ascii_lowercase();
    let kind = lower.strip_suffix("guest").unwrap_or(&lower);
    let linux = ["rhel", "centos", "oracle", "sles", "suse", "vmwarephoton", "rocky", "alma", "amazon", "asianux", "mandr", "turbolinux"];
    Some(match kind {
        "windows11_64" | "windows12_64" => "windows11",
        "windows9_64" => "windows10",
        "windows9" => "windows10-32",
        "windows8_64" => "windows81",
        "windows8" => "windows81-32",
        "windows7_64" => "windows7",
        "windows7" => "windows7-32",
        "winvista64" => "windowsvista",
        "winvista" => "windowsvista-32",
        "winlonghorn64" | "windows7server64" => "server2008r2",
        "winlonghorn" => "server2008",
        "windows8server64" => "server2012r2",
        "windows9server64" => "server2016",
        "windows2019srv_64" => "server2019",
        "windows2019srvnext_64" => "server2022",
        "windows2022srvnext_64" => "server2025",
        _ if kind.starts_with("winxp") => "windowsxp",
        _ if kind.starts_with("win2000") => "windows2000",
        _ if kind.starts_with("winnet") => "server2003",
        _ if kind.starts_with("ubuntu") => "ubuntu",
        _ if kind.starts_with("debian") => "debian",
        _ if kind.starts_with("fedora") => "fedora",
        _ if kind.starts_with("opensuse") => "opensuse",
        _ if kind.contains("linux") || linux.iter().any(|name| kind.starts_with(name)) => template::FALLBACK,
        _ => return None,
    })
}

/// The template of a system by its CIM number (`OperatingSystemSection`'s `ovf:id`, the table
/// of VirtualBox's `ovfreader.h`); `None` for one it names none of.
fn cim_template(id: u32) -> Option<&'static str> {
    Some(match id {
        58 => "windows2000",
        67 | 71 => "windowsxp",
        69 | 70 => "server2003",
        73 => "windowsvista-32",
        74 => "windowsvista",
        76 => "server2008",
        77 | 103 => "server2008r2",
        105 => "windows7",
        112 | 115 => "server2012r2",
        113 | 116 => "windows81-32",
        114 | 117 => "windows81",
        118 => "server2016",
        119 => "windows10-32",
        120 => "windows10",
        93 | 94 => "ubuntu",
        95 | 96 => "debian",
        36 | 79 | 80 | 82..=92 | 97..=101 | 106..=109 => template::FALLBACK,
        _ => return None,
    })
}

/// The template of the system `OperatingSystemSection` names: VirtualBox's type, `VMware`'s, the
/// CIM number, the words of its description; else the generic one.
fn system_template(section: Option<roxmltree::Node<'_, '_>>) -> &'static Template {
    let Some(section) = section else {
        return template("other");
    };
    let vbox_type = attr(section, "ostype").or_else(|| child(section, "OSType").and_then(|node| node.text())).map(str::trim);
    if let Some(os_type) = vbox_type.filter(|os_type| !os_type.is_empty()) {
        return vbox::template_of(os_type);
    }
    let id = attr(section, "osType")
        .and_then(vmware_template)
        .or_else(|| attr(section, "id").and_then(|id| id.trim().parse().ok()).and_then(cim_template))
        .or_else(|| {
            let words = field(section, "Description").to_ascii_lowercase();
            [("windows 11", "windows11"), ("windows 10", "windows10"), ("ubuntu", "ubuntu"), ("debian", "debian"), ("fedora", "fedora"), ("linux", template::FALLBACK)]
                .into_iter()
                .find(|(word, _)| words.contains(word))
                .map(|(_, id)| id)
        });
    template(id.unwrap_or("other"))
}

/// Bytes in one of `units`, as `AllocationUnits` writes them: `byte * 2^20`, `MegaBytes`; MiB
/// when it says nothing else.
fn unit_bytes(units: &str) -> u64 {
    let units = units.replace(' ', "").to_ascii_lowercase();
    if let Some(power) = units.strip_prefix("byte*2^") {
        return power.parse().ok().and_then(|power| 1u64.checked_shl(power)).unwrap_or(1 << 20);
    }
    match units.as_str() {
        "byte" | "bytes" => 1,
        "kilobytes" | "kb" => 1 << 10,
        "gigabytes" | "gb" => 1 << 30,
        _ => 1 << 20,
    }
}

/// A device of `VirtualHardwareSection`: an `Item`, or OVF 2's `StorageItem` and
/// `EthernetPortItem`, which have the same fields.
struct Item<'a> {
    kind: u32,
    id: &'a str,
    sub: &'a str,
    parent: &'a str,
    address: u32,
    host: &'a str,
    quantity: u64,
    units: &'a str,
    connection: &'a str,
    mac: &'a str,
}

impl<'a> Item<'a> {
    fn of(node: roxmltree::Node<'a, '_>) -> Self {
        Self {
            kind: field(node, "ResourceType").parse().unwrap_or(0),
            id: field(node, "InstanceID"),
            sub: field(node, "ResourceSubType"),
            parent: field(node, "Parent"),
            address: field(node, "AddressOnParent").parse().unwrap_or(0),
            host: field(node, "HostResource"),
            quantity: field(node, "VirtualQuantity").parse().unwrap_or(0),
            units: field(node, "AllocationUnits"),
            connection: field(node, "Connection"),
            mac: field(node, "Address"),
        }
    }
}

/// What `HostResource` names: `ovf:/disk/vmdisk1` is the disk `vmdisk1`, `ovf:/file/file2` the
/// file `file2`.
fn resource<'a>(host: &'a str, kind: &str) -> Option<&'a str> {
    let host = host.strip_prefix("ovf:").unwrap_or(host);
    host.strip_prefix('/').and_then(|host| host.strip_prefix(kind)).and_then(|host| host.strip_prefix('/')).filter(|id| !id.is_empty())
}

/// Reads the descriptor `xml` of an appliance. `locate` finds a file it names: a file beside the
/// descriptor, or one in its archive.
///
/// # Errors
///
/// The text is no OVF appliance, or one QVirt does not take: several machines, none, no disk, a
/// disk compressed or split into chunks, of a format other than VMDK or whose file is not there,
/// or what [`vbox::plan`] refuses of VirtualBox's machine; in words for the daemon's refusal.
#[allow(clippy::too_many_lines)] // one part of the machine after another
pub fn plan(xml: &str, locate: impl Fn(&str) -> Option<(PathBuf, Option<Member>)>) -> Result<Plan, String> {
    let document = roxmltree::Document::parse(xml).map_err(|error| format!("the file is no OVF appliance: {error}"))?;
    let envelope = document.root_element();
    if !envelope.has_tag_name("Envelope") {
        return Err("the file is no OVF appliance: it has no Envelope element".into());
    }
    if child(envelope, "VirtualSystemCollection").is_some() {
        return Err("the appliance holds several machines; QVirt imports one machine".into());
    }
    let Some(system) = child(envelope, "VirtualSystem") else {
        return Err("the appliance has no machine: it has no VirtualSystem element".into());
    };

    let files: HashMap<&str, roxmltree::Node<'_, '_>> = child(envelope, "References")
        .into_iter()
        .flat_map(|list| children(list, "File"))
        .filter_map(|file| Some((attr(file, "id")?, file)))
        .collect();
    let disk_nodes: Vec<roxmltree::Node<'_, '_>> = child(envelope, "DiskSection").into_iter().flat_map(|list| children(list, "Disk")).collect();
    let medium = |disk: roxmltree::Node<'_, '_>| -> Result<Medium, String> {
        let id = attr(disk, "diskId").unwrap_or_default();
        let Some(file) = attr(disk, "fileRef").and_then(|reference| files.get(reference)) else {
            return Err(format!("disk {id} of the appliance has no file: QVirt imports disks with their contents"));
        };
        let href = attr(*file, "href").unwrap_or_default();
        if attr(*file, "compression").is_some_and(|compression| compression != "identity") {
            return Err(format!("{href} is compressed in the appliance: export it again without compression"));
        }
        if attr(*file, "chunkSize").is_some() {
            return Err(format!("{href} is split into chunks in the appliance: export it again in one piece"));
        }
        let format = attr(disk, "format").unwrap_or_default();
        if !format.to_ascii_lowercase().contains("vmdk") {
            return Err(format!("disk {href} is in a format QVirt does not take: {format}"));
        }
        let Some((path, within)) = locate(href) else {
            return Err(format!("the appliance has no file {href}"));
        };
        Ok(Medium { path, within, format: "VMDK".into(), differencing: false })
    };

    // VirtualBox's export: its machine as VirtualBox had it.
    if let Some(machine) = child(system, "Machine") {
        let mut hard_disks = HashMap::new();
        for disk in &disk_nodes {
            if let Some(uuid) = attr(*disk, "uuid") {
                hard_disks.insert(vbox::uuid_key(uuid), medium(*disk)?);
            }
        }
        let mut plan = vbox::machine_plan(machine, &hard_disks, &HashMap::new(), Path::new("/"), |uuid| {
            format!("disk {uuid} of the VirtualBox machine is not among the appliance's disks")
        })?;
        // Their paths are of the computer the machine was exported on: here they would give the
        // guest whatever has the same path.
        vbox::leave_folders(&mut plan);
        return Ok(plan);
    }

    let mut notes = Vec::new();
    let mut note = |code: &str, detail: String| notes.push(ImportNote { code: code.to_owned(), detail });
    let name = Some(field(system, "Name")).filter(|name| !name.is_empty()).or_else(|| attr(system, "id")).unwrap_or("OVF").trim().to_owned();
    let template = system_template(child(system, "OperatingSystemSection"));
    let Some(section) = child(system, "VirtualHardwareSection") else {
        return Err("the appliance's machine has no hardware: it has no VirtualHardwareSection element".into());
    };
    // Of the configurations an appliance offers, its default one.
    let configurations: Vec<roxmltree::Node<'_, '_>> = child(envelope, "DeploymentOptionSection").into_iter().flat_map(|list| children(list, "Configuration")).collect();
    let configuration = configurations
        .iter()
        .find(|option| attr(**option, "default") == Some("true"))
        .or(configurations.first())
        .and_then(|option| attr(*option, "id"));
    let items: Vec<Item<'_>> = section
        .children()
        .filter(|node| node.is_element() && matches!(node.tag_name().name(), "Item" | "StorageItem" | "EthernetPortItem"))
        .filter(|node| attr(*node, "configuration").is_none_or(|list| configuration.is_some_and(|id| list.split_whitespace().any(|name| name == id))))
        .map(Item::of)
        .collect();

    let cpus = items.iter().find(|item| item.kind == 3).map_or(1, |item| u32::try_from(item.quantity).unwrap_or(1));
    let memory_mib = items
        .iter()
        .find(|item| item.kind == 4)
        .map(|item| item.quantity.saturating_mul(unit_bytes(item.units)) >> 20)
        .and_then(|mib| u32::try_from(mib).ok())
        .filter(|mib| *mib > 0)
        .unwrap_or(template.memory_mib);
    let firmware = section
        .children()
        .filter(|node| node.is_element() && matches!(node.tag_name().name(), "Config" | "ExtraConfig"))
        .find(|config| attr(*config, "key") == Some("firmware"))
        .and_then(|config| attr(config, "value"))
        .map_or(Firmware::Bios, |value| if value.eq_ignore_ascii_case("efi") { Firmware::Uefi } else { Firmware::Bios });
    if firmware == Firmware::Uefi {
        note(NOTE_UEFI_VARIABLES, String::new());
    }

    // The controllers, in the order of the section: the bus of their disks, and the name of one
    // QVirt has not.
    let controllers: HashMap<&str, (usize, DiskBus, Option<&str>)> = items
        .iter()
        .enumerate()
        .filter_map(|(order, item)| {
            let sub = item.sub.to_ascii_lowercase();
            let (bus, unknown) = match item.kind {
                5 => (DiskBus::Ide, None),
                6 | 20 if sub.contains("virtio") => (DiskBus::Virtio, None),
                20 if sub == "ahci" => (DiskBus::Sata, None),
                6 => (DiskBus::Sata, Some(if item.sub.is_empty() { "SCSI" } else { item.sub })),
                20 => (DiskBus::Sata, Some(if item.sub.is_empty() { "storage" } else { item.sub })),
                _ => return None,
            };
            Some((item.id, (order, bus, unknown)))
        })
        .collect();
    let mut drives: Vec<(usize, u32, &Item<'_>)> = items
        .iter()
        .filter(|item| item.kind == 17)
        .map(|item| (controllers.get(item.parent).map_or(usize::MAX, |controller| controller.0), item.address, item))
        .collect();
    drives.sort_by_key(|(order, address, _)| (*order, *address));
    let mut disks = Vec::new();
    let mut controllers_noted = Vec::new();
    for (_, _, item) in drives {
        // A disk of no contents is made new by the deploying program: none here.
        let Some(id) = resource(item.host, "disk") else {
            continue;
        };
        let Some(disk) = disk_nodes.iter().find(|disk| attr(**disk, "diskId") == Some(id)) else {
            return Err(format!("the appliance's machine has disk {id}, which its DiskSection has not"));
        };
        let found = medium(*disk)?;
        let (bus, unknown) = controllers.get(item.parent).map_or((DiskBus::Sata, None), |controller| (controller.1, controller.2));
        if let Some(name) = unknown.filter(|name| !controllers_noted.contains(name)) {
            controllers_noted.push(name);
            note(NOTE_CONTROLLER, name.to_owned());
        }
        disks.push(SourceDisk { path: found.path, within: found.within, format: crate::storage::Format::Vmdk, bus });
    }
    if disks.is_empty() {
        return Err("the appliance's machine has no disk".into());
    }
    let mut cds = Vec::new();
    for item in items.iter().filter(|item| matches!(item.kind, 15 | 16)) {
        cds.push(None);
        if let Some(file) = resource(item.host, "file") {
            let href = files.get(file).and_then(|file| attr(*file, "href")).unwrap_or(file);
            note(NOTE_CD_EMPTY, href.to_owned());
        }
    }
    if items.iter().any(|item| item.kind == 14) {
        note(NOTE_FLOPPY, String::new());
    }
    let usb = items.iter().find(|item| item.kind == 23).map_or(template.hardware.usb, |item| {
        let sub = item.sub.to_ascii_lowercase();
        if sub.contains("xhci") || sub.contains("ehci") { Usb::Xhci } else { Usb::Uhci }
    });

    let mut networks = Vec::new();
    for item in items.iter().filter(|item| item.kind == 10) {
        let number = networks.len() + 1;
        let nic = match item.sub.to_ascii_lowercase().as_str() {
            "" => template.hardware.nic,
            "e1000" => Nic::E1000,
            "e1000e" => Nic::E1000e,
            "pcnet32" | "pcnet" => Nic::Pcnet,
            "virtio" | "virtio-net" => Nic::Virtio,
            _ => {
                note(NOTE_NIC_MODEL, format!("{number} {}", item.sub));
                Nic::E1000
            }
        };
        // "None" is VMware's word for a card on no network.
        if !item.connection.is_empty() && !["nat", "none"].iter().any(|word| item.connection.eq_ignore_ascii_case(word)) {
            note(NOTE_NETWORK_NAMED, format!("{number} {}", item.connection));
        }
        let mac = network::parse_mac(&item.mac.replace('-', ":").to_ascii_lowercase()).or_else(|| vbox::mac_of(item.mac)).unwrap_or_default();
        networks.push(Network { nic: Some(nic), mac, link: true, ..Network::default() });
    }

    let hardware = template.hardware;
    Ok(vbox::assemble(Parts {
        name,
        group: String::new(),
        template,
        memory_mib,
        cpus,
        firmware,
        video: hardware.video,
        usb,
        tpm: hardware.tpm,
        clock: hardware.clock,
        hyperv: hardware.hyperv,
        disks,
        cds,
        networks,
        folders: Vec::new(),
        notes,
    }))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::plan;
    use crate::hardware::{Clock, DiskBus, Firmware, Nic, Usb};
    use crate::network::Mode;
    use crate::ova::Member;
    use crate::storage::Format;
    use crate::vbox::{ImportNote, NOTE_CONTROLLER, NOTE_NETWORK_NAMED, NOTE_NIC_MODEL, NOTE_UEFI_VARIABLES};

    /// The files of an `.ova` at `/vms/a.ova`, each a kilobyte apart.
    fn in_archive(name: &str) -> Option<(PathBuf, Option<Member>)> {
        let names = ["xp-disk001.vmdk", "photon-disk1.vmdk", "photon-disk2.vmdk"];
        let index = names.iter().position(|known| *known == name)?;
        Some((PathBuf::from("/vms/a.ova"), Some(Member { name: name.to_owned(), offset: 1024 * (index as u64 + 1), size: 512 })))
    }

    /// Windows XP as VirtualBox 7 exports it in OVF 1.0: the standard sections and its own
    /// machine, whose disk is the appliance's by its UUID.
    const VIRTUALBOX: &str = r#"<?xml version="1.0"?>
<Envelope ovf:version="1.0" xml:lang="en-US" xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData" xmlns:vssd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:vbox="http://www.virtualbox.org/ovf/machine">
  <References>
    <File ovf:id="file1" ovf:href="xp-disk001.vmdk"/>
  </References>
  <DiskSection>
    <Info>List of the virtual disks used in the package</Info>
    <Disk ovf:capacity="21474836480" ovf:diskId="vmdisk1" ovf:fileRef="file1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized" vbox:uuid="5b3c1e2a-0000-4000-8000-000000000001"/>
  </DiskSection>
  <NetworkSection>
    <Info>Logical networks used in the package</Info>
    <Network ovf:name="Bridged"><Description>Logical network used by this appliance.</Description></Network>
  </NetworkSection>
  <VirtualSystem ovf:id="WinXP">
    <Info>A virtual machine</Info>
    <OperatingSystemSection ovf:id="67">
      <Info>The kind of installed guest operating system</Info>
      <Description>WindowsXP</Description>
      <vbox:OSType ovf:required="false">WindowsXP</vbox:OSType>
    </OperatingSystemSection>
    <VirtualHardwareSection>
      <Info>Virtual hardware requirements for a virtual machine</Info>
      <Item><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>2</rasd:VirtualQuantity><rasd:InstanceID>1</rasd:InstanceID></Item>
      <Item><rasd:AllocationUnits>MegaBytes</rasd:AllocationUnits><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>2048</rasd:VirtualQuantity><rasd:InstanceID>2</rasd:InstanceID></Item>
    </VirtualHardwareSection>
    <vbox:Machine ovf:required="false" version="1.19-linux" uuid="{0a1b2c3d-0000-4000-8000-000000000009}" name="WinXP" OSType="WindowsXP" snapshotFolder="Snapshots">
      <ovf:Info>Complete VirtualBox machine configuration in VirtualBox format</ovf:Info>
      <Hardware>
        <CPU count="2"/>
        <Memory RAMSize="2048"/>
        <Network>
          <Adapter slot="0" enabled="true" MACAddress="0800271A2B3C" type="Am79C973"><BridgedInterface name="enp3s0"/></Adapter>
        </Network>
        <StorageControllers>
          <StorageController name="IDE" type="PIIX4" PortCount="2">
            <AttachedDevice type="HardDisk" port="0" device="0"><Image uuid="{5B3C1E2A-0000-4000-8000-000000000001}"/></AttachedDevice>
            <AttachedDevice passthrough="false" type="DVD" port="1" device="0"/>
          </StorageController>
        </StorageControllers>
      </Hardware>
    </vbox:Machine>
  </VirtualSystem>
</Envelope>"#;

    /// Photon OS as `VMware`'s ovftool exports it: EFI, a paravirtual SCSI controller with two
    /// disks, an IDE CD drive, a VMXNET3 card on "VM Network", and a large configuration offered
    /// besides the default.
    const VMWARE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Envelope vmw:buildId="build-1" xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData" xmlns:vmw="http://www.vmware.com/schema/ovf" xmlns:vssd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_VirtualSystemSettingData" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <References>
    <File ovf:href="photon-disk1.vmdk" ovf:id="file1" ovf:size="300000000"/>
    <File ovf:href="photon-disk2.vmdk" ovf:id="file2" ovf:size="70000"/>
  </References>
  <DiskSection>
    <Info>Virtual disk information</Info>
    <Disk ovf:capacity="16" ovf:capacityAllocationUnits="byte * 2^30" ovf:diskId="vmdisk1" ovf:fileRef="file1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized" ovf:populatedSize="700000000"/>
    <Disk ovf:capacity="1" ovf:capacityAllocationUnits="byte * 2^30" ovf:diskId="vmdisk2" ovf:fileRef="file2" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/>
  </DiskSection>
  <DeploymentOptionSection>
    <Info>Deployment options</Info>
    <Configuration ovf:id="small" ovf:default="true"><Label>Small</Label><Description>2 CPUs</Description></Configuration>
    <Configuration ovf:id="large"><Label>Large</Label><Description>8 CPUs</Description></Configuration>
  </DeploymentOptionSection>
  <VirtualSystem ovf:id="photon-hw15-5.0">
    <Info>A virtual machine</Info>
    <Name>photon-hw15-5.0</Name>
    <OperatingSystemSection ovf:id="36" vmw:osType="vmwarePhoton64Guest">
      <Info>The kind of installed guest operating system</Info>
      <Description>VMware Photon OS (64-bit)</Description>
    </OperatingSystemSection>
    <VirtualHardwareSection>
      <Info>Virtual hardware requirements</Info>
      <System><vssd:VirtualSystemType>vmx-15</vssd:VirtualSystemType></System>
      <Item ovf:configuration="small"><rasd:AllocationUnits>hertz * 10^6</rasd:AllocationUnits><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>2</rasd:VirtualQuantity></Item>
      <Item ovf:configuration="large"><rasd:AllocationUnits>hertz * 10^6</rasd:AllocationUnits><rasd:InstanceID>1</rasd:InstanceID><rasd:ResourceType>3</rasd:ResourceType><rasd:VirtualQuantity>8</rasd:VirtualQuantity></Item>
      <Item><rasd:AllocationUnits>byte * 2^20</rasd:AllocationUnits><rasd:InstanceID>2</rasd:InstanceID><rasd:ResourceType>4</rasd:ResourceType><rasd:VirtualQuantity>2048</rasd:VirtualQuantity></Item>
      <Item><rasd:Address>0</rasd:Address><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceSubType>VirtualSCSI</rasd:ResourceSubType><rasd:ResourceType>6</rasd:ResourceType></Item>
      <Item><rasd:Address>1</rasd:Address><rasd:InstanceID>4</rasd:InstanceID><rasd:ResourceType>5</rasd:ResourceType></Item>
      <Item ovf:required="false"><rasd:AutomaticAllocation>false</rasd:AutomaticAllocation><rasd:InstanceID>5</rasd:InstanceID><rasd:Parent>4</rasd:Parent><rasd:ResourceSubType>vmware.cdrom.remotepassthrough</rasd:ResourceSubType><rasd:ResourceType>15</rasd:ResourceType></Item>
      <Item><rasd:AddressOnParent>1</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/vmdisk2</rasd:HostResource><rasd:InstanceID>7</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
      <Item><rasd:AddressOnParent>0</rasd:AddressOnParent><rasd:HostResource>ovf:/disk/vmdisk1</rasd:HostResource><rasd:InstanceID>6</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
      <Item><rasd:AddressOnParent>7</rasd:AddressOnParent><rasd:AutomaticAllocation>true</rasd:AutomaticAllocation><rasd:Connection>VM Network</rasd:Connection><rasd:InstanceID>8</rasd:InstanceID><rasd:ResourceSubType>VmxNet3</rasd:ResourceSubType><rasd:ResourceType>10</rasd:ResourceType></Item>
      <Item ovf:required="false"><rasd:InstanceID>9</rasd:InstanceID><rasd:ResourceSubType>vmware.usb.xhci</rasd:ResourceSubType><rasd:ResourceType>23</rasd:ResourceType></Item>
      <vmw:Config ovf:required="false" vmw:key="firmware" vmw:value="efi"/>
    </VirtualHardwareSection>
  </VirtualSystem>
</Envelope>"#;

    #[test]
    fn virtualbox_s_export_reads_as_its_machine() {
        let plan = plan(VIRTUALBOX, in_archive).unwrap();
        assert_eq!((plan.name.as_str(), plan.template.id, plan.memory_mib, plan.cpus), ("WinXP", "windowsxp", 2048, 2));
        assert_eq!((plan.hardware.firmware, plan.hardware.disk_bus, plan.hardware.nic), (Firmware::Bios, DiskBus::Ide, Nic::Pcnet));
        let disk = &plan.disks[0];
        assert_eq!((disk.path.as_path(), disk.format), (Path::new("/vms/a.ova"), Format::Vmdk));
        assert_eq!(disk.within, Some(Member { name: "xp-disk001.vmdk".into(), offset: 1024, size: 512 }));
        assert_eq!(disk.shown(), Path::new("/vms/a.ova/xp-disk001.vmdk"));
        assert_eq!(plan.sources(), [Path::new("/vms/a.ova")]);
        // The bridged card waits for the host's bridge, as a .vbox's does.
        assert_eq!((plan.networks[0].mode, plan.networks[0].bridge.as_str(), plan.networks[0].mac.as_str()), (Mode::Bridge, "enp3s0", "08:00:27:1a:2b:3c"));
        assert_eq!(plan.cds, [None]);
        assert!(plan.notes.is_empty(), "{:?}", plan.notes);
        // A shared folder is another computer's: a directory of the same path here is not given.
        let shared = r#"<SharedFolders><SharedFolder name="root" hostPath="/" writable="true"/></SharedFolders><StorageControllers>"#;
        let with_folder = super::plan(&VIRTUALBOX.replacen("<StorageControllers>", shared, 1), in_archive).unwrap();
        assert_eq!(with_folder.folders, []);
        assert_eq!((with_folder.notes[0].code.as_str(), with_folder.notes[0].detail.as_str()), (crate::vbox::NOTE_SHARED_FOLDERS, "1"));
        assert_eq!(with_folder.sources(), [Path::new("/vms/a.ova")]);

        let lost = VIRTUALBOX.replace("vbox:uuid=\"5b3c1e2a-0000-4000-8000-000000000001\"", "vbox:uuid=\"{other}\"");
        assert!(super::plan(&lost, in_archive).unwrap_err().contains("not among the appliance's disks"));
    }

    #[test]
    fn another_program_s_export_reads_from_the_standard_sections() {
        let plan = plan(VMWARE, in_archive).unwrap();
        assert_eq!((plan.name.as_str(), plan.template.id, plan.memory_mib), ("photon-hw15-5.0", "linux", 2048));
        // The default configuration's processors, not the large one's.
        assert_eq!(plan.cpus, 2);
        let hardware = plan.hardware;
        assert_eq!((hardware.firmware, hardware.disk_bus, hardware.nic, hardware.usb, hardware.clock), (Firmware::Uefi, DiskBus::Sata, Nic::E1000, Usb::Xhci, Clock::Utc));
        // The disks by their place on the controller, not by their order in the section.
        let names: Vec<&str> = plan.disks.iter().filter_map(|disk| disk.within.as_ref()).map(|member| member.name.as_str()).collect();
        assert_eq!(names, ["photon-disk1.vmdk", "photon-disk2.vmdk"]);
        assert_eq!(plan.cds, [None]);
        assert_eq!(plan.networks.len(), 1);
        assert_eq!((plan.networks[0].mode, plan.networks[0].nic), (Mode::Nat, None));
        // No address of its own: the plan shows none, the machine makes it.
        assert_eq!(plan.info().networks[0].mac, "");
        for (code, detail) in [(NOTE_UEFI_VARIABLES, ""), (NOTE_CONTROLLER, "VirtualSCSI"), (NOTE_NIC_MODEL, "1 VmxNet3"), (NOTE_NETWORK_NAMED, "1 VM Network")] {
            assert!(plan.notes.contains(&ImportNote { code: code.into(), detail: detail.into() }), "{code} in {:?}", plan.notes);
        }
        let unconnected = VMWARE.replace("<rasd:Connection>VM Network</rasd:Connection>", "<rasd:Connection>None</rasd:Connection>");
        assert!(!super::plan(&unconnected, in_archive).unwrap().notes.iter().any(|note| note.code == NOTE_NETWORK_NAMED));
        let large = VMWARE.replace("ovf:id=\"small\" ovf:default=\"true\"", "ovf:id=\"small\"").replace("ovf:id=\"large\"", "ovf:id=\"large\" ovf:default=\"true\"");
        assert_eq!(super::plan(&large, in_archive).unwrap().cpus, 8);
        let windows = VMWARE.replace("vmwarePhoton64Guest", "windows9_64Guest");
        assert_eq!(super::plan(&windows, in_archive).unwrap().template.id, "windows10");
        let cim = VMWARE.replace(" vmw:osType=\"vmwarePhoton64Guest\"", "").replace("ovf:id=\"36\"", "ovf:id=\"94\"");
        assert_eq!(super::plan(&cim, in_archive).unwrap().template.id, "ubuntu");
    }

    #[test]
    fn what_an_appliance_cannot_bring_is_refused() {
        let error = |xml: &str| super::plan(xml, in_archive).unwrap_err();
        assert!(error(&VMWARE.replace("ovf:id=\"file1\"", "ovf:id=\"file1\" ovf:compression=\"gzip\"")).contains("compressed"));
        assert!(error(&VMWARE.replace("ovf:id=\"file1\"", "ovf:id=\"file1\" ovf:chunkSize=\"1000\"")).contains("chunks"));
        assert!(error(&VMWARE.replace("photon-disk1.vmdk", "photon-disk9.vmdk")).contains("has no file photon-disk9.vmdk"));
        let qcow = VMWARE.replace("ovf:diskId=\"vmdisk1\" ovf:fileRef=\"file1\" ovf:format=\"http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized\"", "ovf:diskId=\"vmdisk1\" ovf:fileRef=\"file1\" ovf:format=\"http://www.gnome.org/~markmc/qcow-image-format.html\"");
        assert!(error(&qcow).contains("format QVirt does not take"));
        assert!(error(&VMWARE.replace("<rasd:ResourceType>17</rasd:ResourceType>", "<rasd:ResourceType>1</rasd:ResourceType>")).contains("no disk"));
        assert!(error(&VMWARE.replace("<VirtualSystem ovf:id", "<VirtualSystemCollection><VirtualSystem ovf:id").replace("</VirtualSystem>", "</VirtualSystem></VirtualSystemCollection>")).contains("several machines"));
        assert!(error("<VirtualBox/>").contains("no OVF appliance"));
        assert!(error("not xml").contains("no OVF appliance"));
    }
}
