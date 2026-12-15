// SPDX-License-Identifier: GPL-3.0-only

//! Finding UEFI firmware through QEMU's firmware descriptors (`docs/interop/firmware.json`):
//! JSON files in `/usr/share/qemu/firmware`, `/etc/qemu/firmware` and
//! `$XDG_CONFIG_HOME/qemu/firmware`. A file in a later directory replaces the one of the same
//! name in an earlier one, an empty file hides it; the rest go by file name, and the first that
//! fits wins.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Features that demand something of the machine or the host; a plain machine cannot take
/// firmware with any of them. `amd-sev` and the like only say what the firmware can do.
/// A Secure Boot machine takes those of [`SECURE_BOOT`] and none of the rest.
const REQUIREMENTS: &[&str] = &[
    "secure-boot",
    "enrolled-keys",
    "requires-smm",
    "host-uefi-vars",
    "intel-tdx",
];

/// What a Secure Boot machine takes: the feature itself, SMM (QEMU turns it on), and Microsoft's
/// keys where a distribution ships them.
const SECURE_BOOT: &[&str] = &["secure-boot", "requires-smm", "enrolled-keys"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uefi {
    pub code: PathBuf,
    pub code_format: String,
    pub vars_template: PathBuf,
    pub vars_format: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Descriptor {
    interface_types: Vec<String>,
    mapping: Mapping,
    targets: Vec<Target>,
    #[serde(default)]
    features: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Mapping {
    device: String,
    #[serde(default)]
    mode: Option<String>,
    executable: Option<File>,
    nvram_template: Option<File>,
}

#[derive(Deserialize)]
struct File {
    filename: PathBuf,
    format: String,
}

#[derive(Deserialize)]
struct Target {
    architecture: String,
    machines: Vec<String>,
}

/// The descriptor directories, from the least to the most specific.
pub fn search_dirs() -> Vec<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config")));
    let mut dirs = vec![
        PathBuf::from("/usr/share/qemu/firmware"),
        PathBuf::from("/etc/qemu/firmware"),
    ];
    dirs.extend(config.map(|config| config.join("qemu/firmware")));
    dirs
}

/// UEFI firmware with a separate variables template for `machine` (a versioned type such as
/// `pc-q35-11.1`) of `arch`; with `secure_boot`, firmware that does Secure Boot.
pub fn find_uefi(dirs: &[PathBuf], arch: &str, machine: &str, secure_boot: bool) -> Option<Uefi> {
    let mut files: BTreeMap<OsString, PathBuf> = BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            if Path::new(&name).extension().is_some_and(|ext| ext == "json") {
                files.insert(name, entry.path());
            }
        }
    }
    files.values().find_map(|path| {
        let text = std::fs::read_to_string(path).ok()?;
        choose(&text, arch, machine, secure_boot)
    })
}

/// The firmware of one descriptor, if it fits. An empty or broken descriptor fits nothing.
pub fn choose(descriptor: &str, arch: &str, machine: &str, secure_boot: bool) -> Option<Uefi> {
    let descriptor: Descriptor = serde_json::from_str(descriptor).ok()?;
    let fits_target = descriptor.targets.iter().any(|target| {
        target.architecture == arch && target.machines.iter().any(|glob| matches(glob, machine))
    });
    let mapping = &descriptor.mapping;
    let has = |feature: &str| descriptor.features.iter().any(|own| own == feature);
    let demands = || {
        descriptor
            .features
            .iter()
            .filter(|feature| REQUIREMENTS.contains(&feature.as_str()))
    };
    let fits_features = if secure_boot {
        has("secure-boot") && demands().all(|feature| SECURE_BOOT.contains(&feature.as_str()))
    } else {
        demands().next().is_none()
    };
    if !descriptor.interface_types.iter().any(|kind| kind == "uefi")
        || mapping.device != "flash"
        || mapping.mode.as_deref().is_some_and(|mode| mode != "split")
        || !fits_target
        || !fits_features
    {
        return None;
    }
    let (code, vars) = (mapping.executable.as_ref()?, mapping.nvram_template.as_ref()?);
    Some(Uefi {
        code: code.filename.clone(),
        code_format: code.format.clone(),
        vars_template: vars.filename.clone(),
        vars_format: vars.format.clone(),
    })
}

/// A glob with `*` and `?`, as descriptors write machine types.
fn matches(glob: &str, text: &str) -> bool {
    fn go(glob: &[char], text: &[char]) -> bool {
        match glob.split_first() {
            None => text.is_empty(),
            Some(('*', rest)) => (0..=text.len()).any(|skip| go(rest, &text[skip..])),
            Some(('?', rest)) => !text.is_empty() && go(rest, &text[1..]),
            Some((c, rest)) => text.first() == Some(c) && go(rest, &text[1..]),
        }
    }
    let glob: Vec<char> = glob.chars().collect();
    let text: Vec<char> = text.chars().collect();
    go(&glob, &text)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{choose, find_uefi, matches};

    // As edk2-ovmf ships them on Arch, trimmed to the fields that matter.
    const SECURE: &str = r#"{
        "interface-types": ["uefi"],
        "mapping": {
            "device": "flash",
            "executable": {"filename": "/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd", "format": "raw"},
            "nvram-template": {"filename": "/usr/share/edk2/x64/OVMF_VARS.4m.fd", "format": "raw"}
        },
        "targets": [{"architecture": "x86_64", "machines": ["pc-q35-*"]}],
        "features": ["acpi-s3", "acpi-s4", "amd-sev", "requires-smm", "secure-boot", "verbose-dynamic"]
    }"#;
    const PLAIN: &str = r#"{
        "interface-types": ["uefi"],
        "mapping": {
            "device": "flash",
            "executable": {"filename": "/usr/share/edk2/x64/OVMF_CODE.4m.fd", "format": "raw"},
            "nvram-template": {"filename": "/usr/share/edk2/x64/OVMF_VARS.4m.fd", "format": "raw"}
        },
        "targets": [{"architecture": "x86_64", "machines": ["pc-i440fx-*", "pc-q35-*"]}],
        "features": ["acpi-s3", "acpi-s4", "amd-sev", "verbose-dynamic"]
    }"#;
    const MICROVM: &str = r#"{
        "interface-types": ["uefi"],
        "mapping": {"device": "memory", "filename": "/usr/share/edk2/x64/MICROVM.4m.fd"},
        "targets": [{"architecture": "x86_64", "machines": ["microvm"]}],
        "features": []
    }"#;

    #[test]
    fn plain_firmware_fits_q35() {
        let uefi = choose(PLAIN, "x86_64", "pc-q35-11.1", false).unwrap();
        assert_eq!(uefi.code, PathBuf::from("/usr/share/edk2/x64/OVMF_CODE.4m.fd"));
        assert_eq!(uefi.vars_template, PathBuf::from("/usr/share/edk2/x64/OVMF_VARS.4m.fd"));
        assert_eq!((uefi.code_format.as_str(), uefi.vars_format.as_str()), ("raw", "raw"));
    }

    #[test]
    fn firmware_that_demands_secure_boot_or_smm_does_not_fit() {
        assert_eq!(choose(SECURE, "x86_64", "pc-q35-11.1", false), None);
    }

    #[test]
    fn a_secure_boot_machine_takes_the_secure_build_on_q35_only() {
        let uefi = choose(SECURE, "x86_64", "pc-q35-11.1", true).unwrap();
        assert_eq!(uefi.code, PathBuf::from("/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd"));
        assert_eq!(choose(SECURE, "x86_64", "pc-i440fx-11.1", true), None);
        assert_eq!(choose(PLAIN, "x86_64", "pc-q35-11.1", true), None);
    }

    #[test]
    fn other_machines_and_mappings_do_not_fit() {
        assert_eq!(choose(MICROVM, "x86_64", "pc-q35-11.1", false), None);
        assert_eq!(choose(PLAIN, "aarch64", "virt-11.1", false), None);
        assert_eq!(choose("", "x86_64", "pc-q35-11.1", false), None);
    }

    #[test]
    fn descriptors_go_by_file_name_and_later_dirs_replace() {
        let root = std::env::temp_dir().join(format!("qvirt-firmware-{}", std::process::id()));
        let (system, user) = (root.join("system"), root.join("user"));
        std::fs::create_dir_all(&system).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(system.join("50-secure.json"), SECURE).unwrap();
        std::fs::write(system.join("60-microvm.json"), MICROVM).unwrap();
        std::fs::write(system.join("60-x86_64.json"), PLAIN).unwrap();
        let dirs = [system.clone(), user.clone()];
        let found = find_uefi(&dirs, "x86_64", "pc-q35-11.1", false).unwrap();
        assert_eq!(found.code, PathBuf::from("/usr/share/edk2/x64/OVMF_CODE.4m.fd"));
        let secure = find_uefi(&dirs, "x86_64", "pc-q35-11.1", true).unwrap();
        assert_eq!(secure.code, PathBuf::from("/usr/share/edk2/x64/OVMF_CODE.secboot.4m.fd"));
        // An empty file of the same name in the user's directory hides the system one.
        std::fs::write(user.join("60-x86_64.json"), "").unwrap();
        assert_eq!(find_uefi(&dirs, "x86_64", "pc-q35-11.1", false), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn globs() {
        assert!(matches("pc-q35-*", "pc-q35-11.1"));
        assert!(!matches("pc-q35-*", "pc-i440fx-11.1"));
        assert!(matches("virt-?.?", "virt-9.2"));
        assert!(matches("microvm", "microvm"));
        assert!(!matches("microvm", "microvm-x"));
    }
}
