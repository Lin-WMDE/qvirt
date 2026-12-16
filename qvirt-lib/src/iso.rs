// SPDX-License-Identifier: GPL-3.0-only

//! The volume label of an installation image, which says what system it installs (see
//! [`crate::template::detect`]).

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// ISO 9660 puts its primary volume descriptor in sector 16, sectors being 2048 bytes.
const DESCRIPTOR: u64 = 16 * 2048;

/// The label of the ISO 9660 image at `path`; `None` when it cannot be read or is no ISO 9660.
/// Windows media are UDF with an ISO 9660 bridge, which carries the label too.
#[must_use]
pub fn volume_label(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(DESCRIPTOR)).ok()?;
    let mut descriptor = [0; 72];
    file.read_exact(&mut descriptor).ok()?;
    label_of(&descriptor)
}

/// The label in the first bytes of a volume descriptor: type 1 (primary), `CD001`, and the
/// volume identifier at 40..72, padded with spaces. Control characters are dropped: the image's
/// maker wrote them, and a terminal the label is printed to would act on them.
fn label_of(descriptor: &[u8; 72]) -> Option<String> {
    if descriptor[0] != 1 || &descriptor[1..6] != b"CD001" {
        return None;
    }
    let label: String = String::from_utf8_lossy(&descriptor[40..72]).chars().filter(|c| !c.is_control()).collect();
    let label = label.trim().to_owned();
    (!label.is_empty()).then_some(label)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::{DESCRIPTOR, volume_label};

    #[test]
    fn the_label_comes_from_the_primary_descriptor() {
        let dir = std::env::temp_dir().join(format!("qvirt-iso-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.iso");
        let mut image = vec![0; usize::try_from(DESCRIPTOR).unwrap() + 2048];
        let at = usize::try_from(DESCRIPTOR).unwrap();
        image[at] = 1;
        image[at + 1..at + 6].copy_from_slice(b"CD001");
        let mut label = [b' '; 32];
        label[..11].copy_from_slice(b"ARCH_202512");
        image[at + 40..at + 72].copy_from_slice(&label);
        std::fs::File::create(&path).unwrap().write_all(&image).unwrap();
        assert_eq!(volume_label(&path).as_deref(), Some("ARCH_202512"));

        // A label with an escape sequence in it.
        image[at + 40..at + 72].copy_from_slice(b"WIN\x1b[2JDOWS                     ");
        std::fs::write(&path, &image).unwrap();
        assert_eq!(volume_label(&path).as_deref(), Some("WIN[2JDOWS"));

        // Not ISO 9660, and too short.
        image[at + 1] = b'X';
        std::fs::write(&path, &image).unwrap();
        assert_eq!(volume_label(&path), None);
        std::fs::write(&path, b"short").unwrap();
        assert_eq!(volume_label(&path), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
