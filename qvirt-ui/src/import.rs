// SPDX-License-Identifier: GPL-3.0-only

//! The "Import a machine" dialog: the plan the daemon's `InspectImport` made of a VirtualBox
//! machine's settings file or of an appliance (`.ova`, `.ovf`), the name, the group and whether
//! the disks are copied (an appliance's always are), the lines of what comes along and the notes
//! on what does not, and the options of `ImportMachine`. The options carry the plan's sources,
//! so a file that changed since it was inspected is refused rather than imported as it now is.

use std::path::{Path, PathBuf};

use qvirt_lib::ImportOptions;
use qvirt_lib::hardware::{Clock, DiskBus, Firmware, Hardware, Nic, Usb, Video};
use qvirt_lib::storage::Format;
use qvirt_lib::template;
use qvirt_lib::vbox::{self, ImportNote, ImportPlan};

use crate::{fl, names, text, units};

/// The files the chooser of an import offers: `*.vbox`, `*.ova`, `*.ovf`.
pub use qvirt_lib::ova::IMPORT_PATTERNS as PATTERNS;

pub struct ImportForm {
    /// The settings file or the appliance, absolute.
    pub path: PathBuf,
    pub plan: ImportPlan,
    /// VirtualBox's name to begin with.
    pub name: String,
    /// VirtualBox's first group to begin with.
    pub group: String,
    /// The disks stay where they are, shared with VirtualBox; else they are copied. Only a
    /// VirtualBox machine's may stay ([`Self::can_link`]).
    pub link: bool,
    /// The daemon is importing the machine: copying the disks takes a while.
    pub busy: bool,
    /// How far the copy is, bytes done of the total, from the daemon's `ImportProgress`; none
    /// before its first.
    pub progress: Option<(u64, u64)>,
    pub error: Option<String>,
}

impl ImportForm {
    #[must_use]
    pub fn new(path: PathBuf, plan: ImportPlan) -> Self {
        Self { name: plan.name.clone(), group: plan.group.clone(), path, plan, link: false, busy: false, progress: None, error: None }
    }

    /// Whether the disks may stay where they are: a VirtualBox machine's may, an appliance's are
    /// always copied. A frontend offers `link` only then.
    #[must_use]
    pub fn can_link(&self) -> bool {
        !qvirt_lib::ova::is_appliance(&self.path)
    }

    /// Whether the disks stay where they are.
    fn linked(&self) -> bool {
        self.link && self.can_link()
    }

    /// What `ImportMachine` takes, or `None` while the name is empty. VirtualBox's name, left as
    /// it is, goes as none: the daemon numbers it when a machine has it, as it would refuse a
    /// taken name given.
    #[must_use]
    pub fn options(&self) -> Option<ImportOptions> {
        let name = self.name.trim();
        (!name.is_empty()).then(|| ImportOptions {
            name: (name != self.plan.name).then(|| name.to_owned()),
            group: Some(self.group.clone()),
            link: Some(self.linked()),
            sources: Some(self.plan.sources.clone()),
            forward_addr: None,
            bridges: None,
            folders: None,
        })
    }

    /// The import goes: busy, with no progress yet and no error.
    pub fn start(&mut self) {
        (self.busy, self.progress, self.error) = (true, None, None);
    }

    /// The import ended, with the daemon's refusal or none.
    pub fn stop(&mut self, error: Option<String>) {
        (self.busy, self.progress, self.error) = (false, None, error);
    }

    /// Takes an `ImportProgress` of the settings file `path`, when it is this dialog's.
    pub fn take_progress(&mut self, path: &str, done: u64, total: u64) {
        if self.busy && Path::new(path) == self.path {
            self.progress = Some((done.min(total), total));
        }
    }

    /// How far the copy is, 0 to 1; none before the daemon says, and with `link`, where nothing
    /// is copied: a frontend shows a busy indicator then.
    #[must_use]
    pub fn fraction(&self) -> Option<f32> {
        // reason: a share of two sizes, 0 to 1, shown on a bar.
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        self.progress.filter(|(_, total)| *total > 0).map(|(done, total)| (done as f64 / total as f64) as f32)
    }

    /// The line under the bar while the import goes: the copy's share and sizes, or what goes
    /// before it.
    #[must_use]
    pub fn progress_text(&self) -> String {
        match self.progress {
            Some((done, total)) if total > 0 => {
                // reason: a percent of two sizes, 0 to 100.
                #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let percent = (done as f64 * 100.0 / total as f64).floor() as u64;
                let (done, total) = (units::size(done), units::size(total));
                // An appliance's sums are checked before the copy, on the same bar.
                if self.can_link() {
                    fl!("import-copying", percent = percent, done = done, total = total)
                } else {
                    fl!("import-checking", percent = percent, done = done, total = total)
                }
            }
            _ => fl!("import-preparing"),
        }
    }

    /// What the copies of the disks take, about: what the images take now.
    #[must_use]
    pub fn copy_size(&self) -> u64 {
        self.plan.disks.iter().map(|disk| disk.used).sum()
    }

    /// The hardware of the plan, as `names::hardware` words it.
    #[must_use]
    pub fn hardware(&self) -> Hardware {
        let plan = &self.plan;
        Hardware {
            firmware: Firmware::parse(&plan.firmware).unwrap_or_default(),
            disk_bus: DiskBus::parse(&plan.disk_bus).unwrap_or_default(),
            nic: Nic::parse(&plan.nic).unwrap_or_default(),
            video: Video::parse(&plan.video).unwrap_or_default(),
            usb: Usb::parse(&plan.usb).unwrap_or_default(),
            tpm: plan.tpm,
            clock: Clock::parse(&plan.clock).unwrap_or_default(),
            hyperv: plan.hyperv,
            ..Hardware::default()
        }
    }

    /// What comes along, a name and its value a line: the system, the numbers, the hardware, each
    /// disk with what its copy takes, each CD drive, each card and each shared folder.
    #[must_use]
    pub fn lines(&self) -> Vec<(String, String)> {
        let plan = &self.plan;
        let mut lines = vec![
            (fl!("field-os"), template::find(&plan.os).map_or_else(|| fl!("unknown"), names::template)),
            (fl!("field-cpus"), plan.cpus.to_string()),
            (fl!("field-memory-size"), units::size(u64::from(plan.memory_mib) << 20)),
            (fl!("import-hardware"), names::hardware(self.hardware())),
        ];
        let several = |count: usize| count > 1;
        for (index, disk) in plan.disks.iter().enumerate() {
            let label = if several(plan.disks.len()) { fl!("device-disk-n", number = (index + 1).to_string()) } else { fl!("field-disk-size") };
            let format = Format::parse(&disk.format).map_or_else(|| disk.format.clone(), |format| names::disk_format(format).to_owned());
            let bus = DiskBus::parse(&disk.bus).map_or_else(|| disk.bus.clone(), |bus| names::disk_bus(bus).to_owned());
            let file = text::file_name(&disk.source);
            let size = if disk.size > 0 { units::size(disk.size) } else { fl!("unknown") };
            let value = if self.linked() {
                fl!("import-disk-link", file = file, format = format, bus = bus, size = size)
            } else {
                fl!("import-disk-copy", file = file, format = format, bus = bus, size = size, used = units::size(disk.used))
            };
            lines.push((label, value));
        }
        for (index, cd) in plan.cds.iter().enumerate() {
            let label = if several(plan.cds.len()) { fl!("device-cd-n", number = (index + 1).to_string()) } else { fl!("field-iso") };
            lines.push((label, if cd.is_empty() { fl!("no-iso") } else { text::file_name(cd) }));
        }
        for (index, card) in plan.networks.iter().enumerate() {
            let label = if several(plan.networks.len()) { fl!("field-network-n", number = (index + 1).to_string()) } else { fl!("field-network") };
            // A card of an appliance may bring no address: the machine gives it one.
            let mac = fl!("field-mac");
            lines.extend(text::network_lines(card, label, false).into_iter().filter(|(name, value)| *name != mac || !value.is_empty()));
        }
        lines.extend(text::folder_lines(&plan.folders).into_iter().map(|line| (line.label, line.value)));
        lines
    }

    /// The notes on what does not come along or comes changed, worded.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        self.plan.notes.iter().map(note).collect()
    }

    /// The settings file's name, for the dialog's head.
    #[must_use]
    pub fn file_name(&self) -> String {
        self.path.file_name().unwrap_or(self.path.as_os_str()).to_string_lossy().into_owned()
    }
}

/// A VirtualBox attachment mode as a person knows it.
fn mode(name: &str) -> String {
    match name {
        "BridgedInterface" | "HostInterface" => fl!("import-mode-bridged"),
        "HostOnlyInterface" | "HostOnlyNetwork" => fl!("import-mode-host-only"),
        "NATNetwork" => fl!("import-mode-nat-network"),
        other => other.to_owned(),
    }
}

/// A note worded; a code this frontend does not know is the daemon's English.
#[must_use]
pub fn note(note: &ImportNote) -> String {
    let detail = note.detail.clone();
    // "3 BridgedInterface": the card's number, then what it is about.
    let (number, rest) = detail.split_once(' ').map_or((detail.clone(), String::new()), |(number, rest)| (number.to_owned(), rest.to_owned()));
    // A folder's path, then what it is about, on a line each.
    let (first, second) = detail.split_once('\n').map_or((detail.clone(), String::new()), |(first, second)| (first.to_owned(), second.to_owned()));
    match note.code.as_str() {
        vbox::NOTE_SAVED_STATE => fl!("import-note-saved-state"),
        vbox::NOTE_SNAPSHOTS => fl!("import-note-snapshots"),
        vbox::NOTE_UEFI_VARIABLES => fl!("import-note-uefi-variables"),
        vbox::NOTE_TPM_STATE => fl!("import-note-tpm-state"),
        vbox::NOTE_TPM_12 => fl!("import-note-tpm-12"),
        vbox::NOTE_CONTROLLER => fl!("import-note-controller", controller = detail),
        vbox::NOTE_IDE_TO_SATA => fl!("import-note-ide-to-sata"),
        vbox::NOTE_NETWORK_MODE => fl!("import-note-network-mode", card = number, mode = mode(&rest)),
        vbox::NOTE_NOT_ATTACHED => fl!("import-note-not-attached", card = number),
        vbox::NOTE_BRIDGE => fl!("import-note-bridge", card = number, device = rest),
        vbox::NOTE_BRIDGE_OFF => fl!("import-note-bridge-off", card = number, device = rest),
        vbox::NOTE_NIC_MODEL => fl!("import-note-nic-model", card = number, model = rest),
        vbox::NOTE_CD_EMPTY => fl!("import-note-cd-empty", image = Path::new(&detail).file_name().map_or(detail.clone(), |name| name.to_string_lossy().into_owned())),
        vbox::NOTE_FLOPPY => fl!("import-note-floppy"),
        vbox::NOTE_SHARED_FOLDERS => fl!("import-note-shared-folders", count = detail),
        vbox::NOTE_FOLDER_MISSING => fl!("import-note-folder-missing", path = detail),
        vbox::NOTE_FOLDER_READ_ONLY => fl!("import-note-folder-read-only", path = first, used = second),
        vbox::NOTE_FOLDER_REPLACEABLE => fl!("import-note-folder-replaceable", path = first, machine = second),
        vbox::NOTE_FOLDERS_MOUNT => fl!("import-note-folders-mount"),
        vbox::NOTE_3D => fl!("import-note-3d"),
        vbox::NOTE_TOO_MANY => fl!("import-note-too-many", what = detail),
        vbox::NOTE_NESTED_GROUP => fl!("import-note-nested-group", group = detail),
        vbox::NOTE_NETWORK_NAMED => fl!("import-note-network-named", card = number, network = rest),
        vbox::NOTE_SIGNATURE => fl!("import-note-signature"),
        _ => vbox::note_text(note),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use qvirt_lib::vbox::{ImportDisk, ImportNote, ImportPlan, NOTE_FOLDER_READ_ONLY, NOTE_FOLDER_REPLACEABLE, NOTE_NETWORK_MODE, NOTE_SAVED_STATE};

    use super::{ImportForm, note};

    fn plan() -> ImportPlan {
        ImportPlan {
            name: "Win 10".into(),
            group: "Lab".into(),
            os: "windows10".into(),
            memory_mib: 4096,
            cpus: 2,
            firmware: "uefi".into(),
            disk_bus: "sata".into(),
            nic: "e1000".into(),
            video: "vga".into(),
            usb: "xhci".into(),
            disks: vec![ImportDisk { source: "/vms/Win 10/Win 10.vdi".into(), format: "vdi".into(), bus: "sata".into(), size: 40 << 30, used: 15 << 30, reserved: 0 }],
            cds: vec![String::new()],
            sources: vec!["/vms/Win 10/Win 10.vdi".into()],
            notes: vec![
                ImportNote { code: NOTE_SAVED_STATE.into(), detail: String::new() },
                ImportNote { code: NOTE_NETWORK_MODE.into(), detail: "2 BridgedInterface".into() },
                ImportNote { code: "a-new-one".into(), detail: "x".into() },
            ],
            ..ImportPlan::default()
        }
    }

    #[test]
    fn the_form_sends_what_it_shows_and_the_sources_it_read() {
        let mut form = ImportForm::new(PathBuf::from("/vms/Win 10/Win 10.vbox"), plan());
        assert_eq!((form.name.as_str(), form.group.as_str(), form.link), ("Win 10", "Lab", false));
        assert_eq!(form.file_name(), "Win 10.vbox");
        let options = form.options().unwrap();
        assert_eq!((options.link, options.sources.as_deref()), (Some(false), Some(["/vms/Win 10/Win 10.vdi".to_owned()].as_slice())));
        // VirtualBox's name goes as none, for the daemon to number; another as it is.
        assert_eq!(options.name, None);
        form.name = "Work".into();
        assert_eq!(form.options().unwrap().name.as_deref(), Some("Work"));
        assert_eq!(form.copy_size(), 15 << 30);
        form.name = "  ".into();
        assert!(form.options().is_none());
        // The lines: the system, the numbers, the hardware, the disk, the CD drive.
        let lines = form.lines();
        assert_eq!(lines.len(), 6, "{lines:?}");
        assert!(lines[4].1.contains("Win 10.vdi") && lines[4].1.contains("VDI"), "{lines:?}");
        // What the guest would write to is among them.
        form.plan.folders = vec![qvirt_lib::folder::FolderInfo { path: "/home/u/Docs".into(), tag: "docs".into(), read_only: false, state: "ready".into() }];
        assert_eq!(form.lines()[6].1, "docs, /home/u/Docs");
        form.link = true;
        assert_ne!(form.lines()[4].1, lines[4].1);
        // The copy's progress is this dialog's alone, and only while it imports.
        assert_eq!(form.fraction(), None);
        form.take_progress("/vms/Win 10/Win 10.vbox", 1, 2);
        assert_eq!(form.progress, None);
        form.start();
        form.take_progress("/vms/other.vbox", 1, 2);
        assert_eq!(form.progress, None);
        form.take_progress("/vms/Win 10/Win 10.vbox", 3 << 30, 12 << 30);
        assert_eq!(form.fraction(), Some(0.25));
        assert!(form.progress_text().contains("25"), "{}", form.progress_text());
        form.stop(Some("no".into()));
        assert_eq!((form.busy, form.progress, form.error.as_deref()), (false, None, Some("no")));
        // Notes: each worded, an unknown code in the daemon's English.
        let notes = form.notes();
        assert_eq!(notes.len(), 3);
        assert!(notes[1].contains('2'), "{notes:?}");
        assert_eq!(note(&ImportNote { code: "a-new-one".into(), detail: "x".into() }), "a-new-one x");
        // A path has spaces in it: what a note is about besides is on a line of its own.
        for code in [NOTE_FOLDER_READ_ONLY, NOTE_FOLDER_REPLACEABLE] {
            let text = note(&ImportNote { code: code.into(), detail: "/home/u/My docs\nWin 10".into() });
            assert!(text.contains("/home/u/My docs ") && text.contains("Win 10") && !text.contains('\n'), "{text}");
        }
    }

    #[test]
    fn an_appliance_s_disks_are_always_copied() {
        let vbox = ImportForm::new(PathBuf::from("/vms/Win 10/Win 10.vbox"), plan());
        assert!(vbox.can_link());
        let mut form = ImportForm::new(PathBuf::from("/vms/win10.ova"), plan());
        assert!(!form.can_link());
        // A toggle left on, as a frontend might, sends no link.
        form.link = true;
        assert_eq!(form.options().unwrap().link, Some(false));
        assert!(form.lines()[4].1.contains(&crate::units::size(15 << 30)), "{:?}", form.lines());
        form.start();
        form.take_progress("/vms/win10.ova", 1, 4);
        let mut copying = vbox;
        copying.start();
        copying.take_progress("/vms/Win 10/Win 10.vbox", 1, 4);
        assert_ne!(form.progress_text(), copying.progress_text());
        assert_eq!(super::PATTERNS, ["*.vbox", "*.ova", "*.ovf"]);
    }
}
