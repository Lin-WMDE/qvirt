// SPDX-License-Identifier: GPL-3.0-only

//! An appliance's archive (`.ova`), read in place: a tar file of its descriptor (`.ovf`), its
//! manifest (`.mf`) and its disks. The index says where each file's bytes are, and QEMU reads a
//! disk there, so nothing is unpacked. The manifest's sums are read here and checked by the
//! daemon.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// What an import is given: a VirtualBox machine's settings file, or an appliance.
pub const IMPORT_PATTERNS: [&str; 3] = ["*.vbox", "*.ova", "*.ovf"];

/// Whether `path` names an appliance, by its extension: `.ova` or `.ovf`. Its disks are always
/// copied: an `.ova`'s are in the archive, and QEMU writes no streamOptimized VMDK.
#[must_use]
pub fn is_appliance(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extension.eq_ignore_ascii_case("ova") || extension.eq_ignore_ascii_case("ovf"))
}

/// A file of an archive: its name and where its bytes are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    /// Where its bytes begin in the archive.
    pub offset: u64,
    pub size: u64,
}

const BLOCK: u64 = 512;
/// Far more than an appliance has: a damaged archive stops here.
const MAX_MEMBERS: usize = 4096;
/// A long name or a pax header larger than this is no appliance's.
const MAX_HEADER_DATA: u64 = 1 << 20;

/// A number of a tar header: octal, or base-256 big-endian when its first byte has the high bit
/// set (GNU tar's way for sizes of 8 GiB and more).
fn number(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|byte| byte & 0x80 != 0) {
        let mut value: u64 = u64::from(field[0] & 0x7f);
        for byte in &field[1..] {
            value = value.checked_mul(256)?.checked_add(u64::from(*byte))?;
        }
        return Some(value);
    }
    let text = std::str::from_utf8(field).ok()?;
    let text = text.trim_matches(|c: char| c == '\0' || c == ' ');
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

/// A text field of a tar header: up to its first zero byte.
fn text(field: &[u8]) -> String {
    let end = field.iter().position(|byte| *byte == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

/// Whether the header's checksum is right: the sum of its bytes, the checksum's own taken as
/// spaces.
fn checked(header: &[u8; 512]) -> bool {
    let sum: u64 = header.iter().enumerate().map(|(index, byte)| if (148..156).contains(&index) { 32 } else { u64::from(*byte) }).sum();
    number(&header[148..156]) == Some(sum)
}

/// The records of a pax header that matter here: the path and the size.
fn pax(data: &[u8]) -> (Option<String>, Option<u64>) {
    let (mut path, mut size) = (None, None);
    let mut rest = data;
    // Each record is "LENGTH KEY=VALUE\n", LENGTH counting the whole record.
    while let Some(space) = rest.iter().position(|byte| *byte == b' ') {
        let Some(length) = std::str::from_utf8(&rest[..space]).ok().and_then(|length| length.parse::<usize>().ok()) else {
            break;
        };
        if length <= space || length > rest.len() {
            break;
        }
        let record = String::from_utf8_lossy(&rest[space + 1..length]);
        let record = record.strip_suffix('\n').unwrap_or(&record);
        match record.split_once('=') {
            Some(("path", value)) => path = Some(value.to_owned()),
            Some(("size", value)) => size = value.parse().ok(),
            _ => {}
        }
        rest = &rest[length..];
    }
    (path, size)
}

/// The regular files of the tar archive `file`, in order. ustar, pax and GNU tar's long names
/// and large sizes are read.
///
/// # Errors
///
/// The file is no tar archive, or a damaged one; in words for the daemon's refusal.
pub fn index(file: &mut (impl Read + Seek)) -> Result<Vec<Member>, String> {
    let length = file.seek(SeekFrom::End(0)).map_err(|error| format!("cannot read the archive: {error}"))?;
    let mut members = Vec::new();
    let mut at = 0;
    let (mut long_name, mut pax_path, mut pax_size): (Option<String>, Option<String>, Option<u64>) = (None, None, None);
    while at + BLOCK <= length {
        let mut header = [0u8; 512];
        file.seek(SeekFrom::Start(at)).and_then(|_| file.read_exact(&mut header)).map_err(|error| format!("cannot read the archive: {error}"))?;
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        if &header[257..262] != b"ustar" || !checked(&header) {
            return Err(if at == 0 { "the file is no tar archive".into() } else { "the archive is damaged: a header does not read".into() });
        }
        let size = pax_size.take().map_or_else(|| number(&header[124..136]).ok_or("the archive is damaged: a size does not read"), Ok)?;
        let data = at + BLOCK;
        if data.checked_add(size).is_none_or(|end| end > length) {
            return Err("the archive is cut short: a file runs past its end".into());
        }
        let read_data = |file: &mut dyn ReadSeek| -> Result<Vec<u8>, String> {
            if size > MAX_HEADER_DATA {
                return Err("the archive is damaged: a header's data is too large".into());
            }
            let mut buffer = vec![0u8; usize::try_from(size).unwrap_or(0)];
            file.seek(SeekFrom::Start(data)).and_then(|_| file.read_exact(&mut buffer)).map_err(|error| format!("cannot read the archive: {error}"))?;
            Ok(buffer)
        };
        match header[156] {
            b'L' => long_name = Some(text(&read_data(file)?)),
            b'x' => {
                let (path, size) = pax(&read_data(file)?);
                (pax_path, pax_size) = (path, size);
            }
            b'0' | 0 => {
                let name = pax_path.take().or_else(|| long_name.take()).unwrap_or_else(|| {
                    let name = text(&header[0..100]);
                    // ustar keeps a long path's directories apart; GNU tar's header has other
                    // things there.
                    let prefix = if &header[257..263] == b"ustar\0" { text(&header[345..500]) } else { String::new() };
                    if prefix.is_empty() { name } else { format!("{prefix}/{name}") }
                });
                // Some writers put every name under "./".
                let name = name.strip_prefix("./").map(str::to_owned).unwrap_or(name);
                if members.len() == MAX_MEMBERS {
                    return Err("the archive has too many files for an appliance".into());
                }
                members.push(Member { name, offset: data, size });
            }
            _ => (long_name, pax_path) = (None, None),
        }
        at = data + size.div_ceil(BLOCK) * BLOCK;
    }
    Ok(members)
}

/// What `index` reads and seeks through.
trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

/// A digest a manifest gives sums in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Digest {
    Sha1,
    Sha256,
    Sha512,
}

impl Digest {
    /// The program of coreutils that computes it.
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::Sha1 => "sha1sum",
            Self::Sha256 => "sha256sum",
            Self::Sha512 => "sha512sum",
        }
    }

    /// The length of its sum in hexadecimal digits.
    const fn digits(self) -> usize {
        match self {
            Self::Sha1 => 40,
            Self::Sha256 => 64,
            Self::Sha512 => 128,
        }
    }
}

/// A line of an appliance's manifest: the sum of one of its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sum {
    pub digest: Digest,
    pub file: String,
    /// Lowercase hexadecimal.
    pub sum: String,
}

/// The sums of an appliance's manifest (`.mf`): lines as `SHA256(name.ovf)= 0123...`.
///
/// # Errors
///
/// A line is not a sum, or of a digest OVF does not name; in words for the daemon's refusal,
/// which name the line by its number and quote nothing of the file.
pub fn manifest(text: &str) -> Result<Vec<Sum>, String> {
    let mut sums = Vec::new();
    for (number, line) in text.lines().enumerate().map(|(index, line)| (index + 1, line.trim())).filter(|(_, line)| !line.is_empty()) {
        let wrong = || format!("line {number} of the manifest is no sum");
        let (digest, rest) = line.split_once('(').ok_or_else(wrong)?;
        let (file, sum) = rest.rsplit_once(')').ok_or_else(wrong)?;
        let sum = sum.trim_start().strip_prefix('=').ok_or_else(wrong)?.trim().to_ascii_lowercase();
        let digest = match digest.trim().to_ascii_uppercase().as_str() {
            "SHA1" => Digest::Sha1,
            "SHA256" => Digest::Sha256,
            "SHA512" => Digest::Sha512,
            _ => return Err(format!("line {number} of the manifest gives a sum of a digest QVirt does not check")),
        };
        if sum.len() != digest.digits() || !sum.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(wrong());
        }
        sums.push(Sum { digest, file: file.trim().to_owned(), sum });
    }
    Ok(sums)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{Digest, Member, index, is_appliance, manifest};

    /// A tar header of `name`, `size` bytes, of type `kind`, `magic` its magic and version.
    fn header(name: &str, size: u64, kind: u8, magic: [u8; 8]) -> Vec<u8> {
        let mut block = vec![0u8; 512];
        block[..name.len()].copy_from_slice(name.as_bytes());
        block[100..107].copy_from_slice(b"0000644");
        let size = format!("{size:011o}");
        block[124..135].copy_from_slice(size.as_bytes());
        block[156] = kind;
        block[257..265].copy_from_slice(&magic);
        block[148..156].copy_from_slice(b"        ");
        let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
        block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        block
    }

    /// `data` padded to whole blocks.
    fn blocks(data: &[u8]) -> Vec<u8> {
        let mut data = data.to_vec();
        data.resize(data.len().div_ceil(512) * 512, 0);
        data
    }

    #[test]
    fn an_archive_s_files_are_found_where_they_are() {
        const USTAR: [u8; 8] = *b"ustar\x0000";
        const GNU: [u8; 8] = *b"ustar  \0";
        let long = format!("{}.vmdk", "d".repeat(120));
        let mut tar = Vec::new();
        tar.extend(header("vm.ovf", 5, b'0', USTAR));
        tar.extend(blocks(b"<ovf>"));
        // A GNU long name, then its file.
        tar.extend(header("././@LongLink", long.len() as u64 + 1, b'L', GNU));
        tar.extend(blocks(format!("{long}\0").as_bytes()));
        tar.extend(header("ddddd", 600, b'0', GNU));
        tar.extend(blocks(&[7u8; 600]));
        // A pax header gives the next file's name and size.
        let record = "22 path=pax-disk.vmdk\n";
        tar.extend(header("PaxHeaders/x", record.len() as u64, b'x', USTAR));
        tar.extend(blocks(record.as_bytes()));
        tar.extend(header("ignored", 3, b'0', USTAR));
        tar.extend(blocks(b"abc"));
        // A directory is no file.
        tar.extend(header("dir/", 0, b'5', USTAR));
        tar.extend(vec![0u8; 1024]);
        let members = index(&mut Cursor::new(&tar)).unwrap();
        assert_eq!(members, [
            Member { name: "vm.ovf".into(), offset: 512, size: 5 },
            Member { name: long, offset: 512 * 5, size: 600 },
            Member { name: "pax-disk.vmdk".into(), offset: 512 * 10, size: 3 },
        ]);
        assert_eq!(&tar[512 * 10..512 * 10 + 3], b"abc");

        // A size in base-256, as GNU tar writes 8 GiB and more.
        let mut big = header("big.vmdk", 0, b'0', GNU);
        big[124..136].copy_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x02, 0x00]);
        big[148..156].copy_from_slice(b"        ");
        let sum: u32 = big.iter().map(|byte| u32::from(*byte)).sum();
        big[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        big.extend(vec![0u8; 512]);
        assert_eq!(index(&mut Cursor::new(&big)).unwrap()[0].size, 512);

        assert_eq!(index(&mut Cursor::new(vec![b'x'; 2048])).unwrap_err(), "the file is no tar archive");
        let mut cut = header("vm.ovf", 5000, b'0', USTAR);
        cut.extend(vec![0u8; 512]);
        assert!(index(&mut Cursor::new(&cut)).unwrap_err().contains("cut short"));
        let mut damaged = tar.clone();
        damaged[0] = b'w';
        assert!(index(&mut Cursor::new(&damaged)).is_err());
    }

    #[test]
    fn an_appliance_is_named_by_its_extension() {
        use std::path::Path;
        assert!(is_appliance(Path::new("/vms/a.OVA")) && is_appliance(Path::new("/vms/a.ovf")));
        assert!(!is_appliance(Path::new("/vms/a.vbox")) && !is_appliance(Path::new("/vms/ova")));
    }

    #[test]
    fn a_manifest_gives_the_sums() {
        let sha1 = "a".repeat(40);
        let sha256 = "B".repeat(64);
        let text = format!("SHA1(vm.ovf)= {sha1}\nSHA256 (vm-disk1.vmdk) = {sha256}\n\n");
        let sums = manifest(&text).unwrap();
        assert_eq!((sums[0].digest, sums[0].file.as_str(), sums[0].sum.as_str()), (Digest::Sha1, "vm.ovf", sha1.as_str()));
        assert_eq!((sums[1].digest, sums[1].file.as_str()), (Digest::Sha256, "vm-disk1.vmdk"));
        assert_eq!(sums[1].sum, "b".repeat(64));
        assert_eq!(Digest::Sha512.program(), "sha512sum");
        assert_eq!(manifest("MD5(vm.ovf)= 00").unwrap_err(), "line 1 of the manifest gives a sum of a digest QVirt does not check");
        assert!(manifest("SHA1(vm.ovf)= 00").is_err());
        // A refusal quotes nothing of the file: it may be any file a link points to.
        assert_eq!(manifest("\nsecret token").unwrap_err(), "line 2 of the manifest is no sum");
    }
}
