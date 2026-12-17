// SPDX-License-Identifier: GPL-3.0-only

//! An appliance (`.ova`, `.ovf`) for import: its descriptor read out of its archive or from
//! beside its disks, its manifest's sums found for the descriptor and the disks and checked,
//! and the name QEMU reads a disk by. A disk in an `.ova` is read where it is, through QEMU's
//! `raw` driver with the offset and size of its bytes in the archive: nothing is unpacked.

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

use qvirt_lib::ova::{self, Digest, Member};
use qvirt_lib::{ovf, vbox};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::process::Command;

/// Far more than any appliance's descriptor or manifest.
const MAX_TEXT: u64 = 16 << 20;

/// A file of an appliance whose sum its manifest gives.
pub struct Check {
    /// The file, or the archive it is in.
    pub path: PathBuf,
    pub within: Option<Member>,
    /// Its name in the manifest.
    pub name: String,
    pub digest: Digest,
    pub sum: String,
}

impl Check {
    /// Its size in bytes.
    pub fn size(&self) -> u64 {
        self.within.as_ref().map_or_else(|| std::fs::metadata(&self.path).map_or(0, |meta| meta.len()), |member| member.size)
    }
}

/// What an import reads, and the sums to check before it copies.
pub struct Import {
    pub plan: vbox::Plan,
    /// An appliance's, whose disks are always copied; else a VirtualBox machine's.
    pub appliance: bool,
    /// The descriptor's sum, when the manifest gives it.
    pub descriptor: Option<Check>,
    /// The disks' sums the manifest gives.
    pub disks: Vec<Check>,
}

/// The text of `size` bytes at `offset` of `file`, a descriptor or a manifest.
fn text_at(file: &mut std::fs::File, offset: u64, size: u64, name: &str) -> Result<String, String> {
    if size > MAX_TEXT {
        return Err(format!("{name} is too large for an appliance's"));
    }
    let mut bytes = vec![0u8; usize::try_from(size).unwrap_or(0)];
    file.seek(SeekFrom::Start(offset)).and_then(|_| file.read_exact(&mut bytes)).map_err(|error| format!("cannot read {name}: {error}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{name} is not text"))
}

/// The text of the file `path`, a descriptor or a manifest.
fn text_of(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let size = file.metadata().map_or(0, |meta| meta.len());
    text_at(&mut file, 0, size, &path.display().to_string())
}

/// The check of the manifest's sum of the file `name`, if it gives one.
fn check(sums: &[ova::Sum], name: &str, path: &Path, within: Option<&Member>) -> Option<Check> {
    sums.iter().find(|sum| sum.file == name).map(|sum| Check {
        path: path.to_path_buf(),
        within: within.cloned(),
        name: name.to_owned(),
        digest: sum.digest,
        sum: sum.sum.clone(),
    })
}

/// Reads the appliance `path`, an absolute `.ova` or `.ovf`.
///
/// # Errors
///
/// What the archive, the manifest or the descriptor are refused for; in words for the daemon's
/// refusal.
pub fn read(path: &Path) -> Result<Import, String> {
    let archive = path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extension.eq_ignore_ascii_case("ova"));
    if archive { read_ova(path) } else { read_ovf(path) }
}

/// The note that the appliance is signed.
fn signed() -> vbox::ImportNote {
    vbox::ImportNote { code: vbox::NOTE_SIGNATURE.into(), detail: String::new() }
}

fn read_ova(path: &Path) -> Result<Import, String> {
    // QEMU is given the archive's path in JSON.
    if path.to_str().is_none() {
        return Err(format!("{} is no path in UTF-8, which QEMU is given an archive's", path.display()));
    }
    let mut file = std::fs::File::open(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let members = ova::index(&mut file)?;
    let ends = |member: &Member, extension: &str| member.name.to_ascii_lowercase().ends_with(extension);
    let Some(descriptor) = members.iter().find(|member| ends(member, ".ovf")) else {
        return Err("the archive holds no descriptor (.ovf): it is no OVA".into());
    };
    let xml = text_at(&mut file, descriptor.offset, descriptor.size, &descriptor.name)?;
    let sums = match members.iter().find(|member| ends(member, ".mf")) {
        Some(manifest) => ova::manifest(&text_at(&mut file, manifest.offset, manifest.size, &manifest.name)?)?,
        None => Vec::new(),
    };
    let mut plan = ovf::plan(&xml, |href| members.iter().find(|member| member.name == href).map(|member| (path.to_path_buf(), Some(member.clone()))))?;
    if members.iter().any(|member| ends(member, ".cert")) {
        plan.notes.push(signed());
    }
    let disks = plan.disks.iter().filter_map(|disk| disk.within.as_ref()).filter_map(|member| check(&sums, &member.name, path, Some(member))).collect();
    Ok(Import { descriptor: check(&sums, &descriptor.name, path, Some(descriptor)), disks, plan, appliance: true })
}

fn read_ovf(path: &Path) -> Result<Import, String> {
    let xml = text_of(path)?;
    let dir = path.parent().unwrap_or(Path::new("/"));
    let manifest = path.with_extension("mf");
    let sums = if manifest.is_file() {
        // The manifest is read before the caller sees what the import reads: a link out of the
        // descriptor's directory is not followed.
        let home = |path: &Path| path.canonicalize().ok().and_then(|path| path.parent().map(Path::to_path_buf));
        if home(&manifest).is_none() || home(&manifest) != home(path) {
            return Err(format!("{} leads out of the appliance's directory: it is not read", manifest.display()));
        }
        ova::manifest(&text_of(&manifest)?)?
    } else {
        Vec::new()
    };
    // A file of the appliance is beside its descriptor or under it: not a URL, nor anywhere else
    // on the host.
    let mut plan = ovf::plan(&xml, |href| {
        let relative = Path::new(href);
        let plain = !href.contains("://") && relative.components().all(|component| matches!(component, Component::Normal(_)));
        let file = dir.join(relative);
        (plain && file.is_file()).then_some((file, None))
    })?;
    if path.with_extension("cert").is_file() {
        plan.notes.push(signed());
    }
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let disks = plan
        .disks
        .iter()
        .filter_map(|disk| {
            let sum = sums.iter().find(|sum| dir.join(&sum.file) == disk.path)?;
            check(&sums, &sum.file, &disk.path, None)
        })
        .collect();
    Ok(Import { descriptor: check(&sums, &name, path, None), disks, plan, appliance: true })
}

/// The name QEMU reads a disk by: its file, or, for one in an archive, a `json:` name of the
/// archive's bytes at its offset. A format driver is given beside it (`-f vmdk`).
pub fn qemu_name(path: &Path, within: Option<&Member>) -> PathBuf {
    match within {
        None => path.to_path_buf(),
        Some(member) => {
            let name = serde_json::json!({
                "file": {
                    "driver": "raw",
                    "offset": member.offset,
                    "size": member.size,
                    "file": { "driver": "file", "filename": path.to_string_lossy() },
                },
            });
            PathBuf::from(OsString::from(format!("json:{name}")))
        }
    }
}

/// Checks the sum of `check`, telling `progress` how many of its bytes are read so far.
///
/// # Errors
///
/// The sum differs, the file cannot be read or the program that sums it cannot be run.
pub async fn verify(program: &Path, check: &Check, mut progress: impl FnMut(u64)) -> Result<(), String> {
    let mut child = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("cannot run {}: {error}", program.display()))?;
    let mut stdin = child.stdin.take().ok_or("no input of the sum's program")?;
    let read = async {
        let mut file = tokio::fs::File::open(&check.path).await.map_err(|error| format!("cannot read {}: {error}", check.path.display()))?;
        let offset = check.within.as_ref().map_or(0, |member| member.offset);
        file.seek(SeekFrom::Start(offset)).await.map_err(|error| format!("cannot read {}: {error}", check.path.display()))?;
        let mut left = check.size();
        let mut buffer = vec![0u8; 1 << 20];
        let mut done = 0;
        while left > 0 {
            let want = usize::try_from(left).unwrap_or(usize::MAX).min(buffer.len());
            let read = file.read(&mut buffer[..want]).await.map_err(|error| format!("cannot read {}: {error}", check.name))?;
            if read == 0 {
                return Err(format!("{} ends before its size", check.name));
            }
            stdin.write_all(&buffer[..read]).await.map_err(|error| format!("cannot sum {}: {error}", check.name))?;
            left -= read as u64;
            done += read as u64;
            progress(done);
        }
        Ok(())
    }
    .await;
    drop(stdin);
    let output = child.wait_with_output().await.map_err(|error| format!("{} did not end: {error}", program.display()))?;
    read?;
    let text = String::from_utf8_lossy(&output.stdout);
    let sum = text.split_whitespace().next().unwrap_or_default();
    if !output.status.success() || sum.is_empty() {
        return Err(format!("{} did not sum {}", program.display(), check.name));
    }
    if !sum.eq_ignore_ascii_case(&check.sum) {
        return Err(format!("{} does not match the sum in the appliance's manifest: the appliance is damaged or was changed", check.name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use qvirt_lib::ova::Member;

    use super::{qemu_name, read, verify};

    /// An appliance of one IDE disk, `href`.
    fn descriptor(href: &str) -> String {
        format!(
            r#"<Envelope xmlns="http://schemas.dmtf.org/ovf/envelope/1" xmlns:ovf="http://schemas.dmtf.org/ovf/envelope/1" xmlns:rasd="http://schemas.dmtf.org/wbem/wscim/1/cim-schema/2/CIM_ResourceAllocationSettingData">
  <References><File ovf:id="file1" ovf:href="{href}"/></References>
  <DiskSection><Disk ovf:diskId="vmdisk1" ovf:fileRef="file1" ovf:format="http://www.vmware.com/interfaces/specifications/vmdk.html#streamOptimized"/></DiskSection>
  <VirtualSystem ovf:id="t">
    <VirtualHardwareSection>
      <Item><rasd:InstanceID>3</rasd:InstanceID><rasd:ResourceType>5</rasd:ResourceType></Item>
      <Item><rasd:HostResource>ovf:/disk/vmdisk1</rasd:HostResource><rasd:InstanceID>4</rasd:InstanceID><rasd:Parent>3</rasd:Parent><rasd:ResourceType>17</rasd:ResourceType></Item>
    </VirtualHardwareSection>
  </VirtualSystem>
</Envelope>"#
        )
    }

    /// A ustar header of the file `name` of `size` bytes.
    fn header(name: &str, size: usize) -> Vec<u8> {
        let mut block = vec![0u8; 512];
        block[..name.len()].copy_from_slice(name.as_bytes());
        block[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        block[156] = b'0';
        block[257..265].copy_from_slice(b"ustar\x0000");
        block[148..156].copy_from_slice(b"        ");
        let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
        block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        block
    }

    /// The SHA-256 of `bytes`, as sha256sum gives it.
    fn sha256(dir: &Path, bytes: &[u8]) -> String {
        let file = dir.join("sum-input");
        std::fs::write(&file, bytes).unwrap();
        let output = std::process::Command::new("sha256sum").arg(&file).output().unwrap();
        String::from_utf8_lossy(&output.stdout).split_whitespace().next().unwrap().to_owned()
    }

    #[tokio::test]
    async fn an_appliance_s_files_are_found_and_checked() {
        let dir = std::env::temp_dir().join(format!("qvirt-appliance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ovf = descriptor("t-disk1.vmdk");
        let mut disk = b"KDMV".to_vec();
        disk.resize(1000, 7);
        let manifest = format!("SHA256(t.ovf)= {}\nSHA256(t-disk1.vmdk)= {}\n", sha256(&dir, ovf.as_bytes()), sha256(&dir, &disk));

        // An .ova: the descriptor first, then the manifest and the disk.
        let mut tar = Vec::new();
        for (name, bytes) in [("t.ovf", ovf.as_bytes()), ("t.mf", manifest.as_bytes()), ("t-disk1.vmdk", disk.as_slice())] {
            tar.extend(header(name, bytes.len()));
            tar.extend(bytes);
            tar.resize(tar.len().div_ceil(512) * 512, 0);
        }
        tar.extend(vec![0u8; 1024]);
        let ova = dir.join("t.ova");
        std::fs::write(&ova, &tar).unwrap();
        let import = read(&ova).unwrap();
        assert!(import.appliance);
        let member = import.plan.disks[0].within.clone().unwrap();
        assert_eq!((member.name.as_str(), member.size), ("t-disk1.vmdk", 1000));
        assert_eq!(&tar[usize::try_from(member.offset).unwrap()..][..4], b"KDMV");
        let program = PathBuf::from("sha256sum");
        verify(&program, import.descriptor.as_ref().unwrap(), |_| {}).await.unwrap();
        let mut read_so_far = 0;
        verify(&program, &import.disks[0], |done| read_so_far = done).await.unwrap();
        assert_eq!(read_so_far, 1000);
        tar[usize::try_from(member.offset).unwrap() + 10] ^= 1;
        std::fs::write(&ova, &tar).unwrap();
        assert!(verify(&program, &import.disks[0], |_| {}).await.unwrap_err().contains("does not match"));

        // An .ovf with its files beside it.
        std::fs::write(dir.join("t.ovf"), &ovf).unwrap();
        std::fs::write(dir.join("t-disk1.vmdk"), &disk).unwrap();
        std::fs::write(dir.join("t.mf"), &manifest).unwrap();
        let import = read(&dir.join("t.ovf")).unwrap();
        assert_eq!((import.plan.disks[0].path.clone(), import.plan.disks[0].within.clone()), (dir.join("t-disk1.vmdk"), None));
        verify(&program, &import.disks[0], |_| {}).await.unwrap();
        // A file anywhere else on the host is none of the appliance's.
        std::fs::write(dir.join("up.ovf"), descriptor("../etc/passwd")).unwrap();
        assert!(read(&dir.join("up.ovf")).err().unwrap().contains("has no file"));
        // Nor is a manifest that leads out of its directory, nor is a line of it quoted.
        let outside = std::env::temp_dir().join(format!("qvirt-appliance-secret-{}", std::process::id()));
        std::fs::write(&outside, "secret token\n").unwrap();
        std::fs::remove_file(dir.join("t.mf")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("t.mf")).unwrap();
        let refused = read(&dir.join("t.ovf")).err().unwrap();
        assert!(refused.contains("leads out of the appliance's directory") && !refused.contains("secret"), "{refused}");
        std::fs::remove_file(dir.join("t.mf")).unwrap();
        std::fs::write(dir.join("t.mf"), "secret token\n").unwrap();
        assert_eq!(read(&dir.join("t.ovf")).err().unwrap(), "line 1 of the manifest is no sum");
        std::fs::remove_file(&outside).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_disk_in_an_archive_is_read_where_it_is() {
        assert_eq!(qemu_name(Path::new("/vms/disk.vmdk"), None), Path::new("/vms/disk.vmdk"));
        let member = Member { name: "a-disk1.vmdk".into(), offset: 1536, size: 179_712 };
        let name = qemu_name(Path::new("/vms/my \"a\".ova"), Some(&member));
        let text = name.to_str().unwrap().strip_prefix("json:").unwrap();
        let json: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(json["file"]["offset"], 1536);
        assert_eq!(json["file"]["size"], 179_712);
        assert_eq!(json["file"]["driver"], "raw");
        assert_eq!(json["file"]["file"]["filename"], "/vms/my \"a\".ova");
    }
}
