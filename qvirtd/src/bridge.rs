// SPDX-License-Identifier: GPL-3.0-only

//! The host's side of bridged cards: QEMU's helper, the host's bridges and their ports, and the
//! ACL file read as the helper reads it (`qvirt_lib::bridge`).

use std::path::{Path, PathBuf};

use qvirt_lib::bridge::{ACL_FILE, BridgeInfo, Bridges, HELPERS, allowed, helper, parse_acl, valid_name};

/// Where the kernel shows network devices.
const SYS_NET: &str = "/sys/class/net";

/// The helper and its state, [`helper`].
#[must_use]
pub fn find_helper() -> (Option<PathBuf>, &'static str) {
    use std::os::unix::fs::MetadataExt;
    let Some(path) = HELPERS.iter().map(PathBuf::from).find(|path| path.is_file()) else {
        return (None, helper::MISSING);
    };
    let root = std::fs::metadata(&path).is_ok_and(|meta| meta.uid() == 0 && meta.mode() & 0o4000 != 0);
    // A distribution may give it the capability instead of set user id.
    let capability = rustix::fs::getxattr(&path, "security.capability", &mut [0u8; 64]).is_ok();
    let state = if root || capability { helper::OK } else { helper::NOT_ROOT };
    (Some(path), state)
}

/// The host's bridges, with what the ACL file says of each.
#[must_use]
pub fn host_bridges() -> Bridges {
    let (path, state) = find_helper();
    let rules = parse_acl(Path::new(ACL_FILE), &mut |path| std::fs::read_to_string(path));
    if let Err(error) = &rules {
        tracing::debug!("the bridge ACL: {error}");
    }
    let mut names: Vec<String> = std::fs::read_dir(SYS_NET)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("bridge").is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    let bridges = names
        .into_iter()
        .map(|name| {
            let ports: Vec<String> = std::fs::read_dir(Path::new(SYS_NET).join(&name).join("brif"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect();
            BridgeInfo {
                allowed: rules.as_ref().is_ok_and(|rules| allowed(rules, &name)),
                wireless: ports.iter().any(|port| wireless(port)),
                ports: !ports.is_empty(),
                name,
            }
        })
        .collect();
    Bridges {
        helper: state.to_owned(),
        helper_path: path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(),
        acl_read: rules.is_ok(),
        bridges,
    }
}

/// The device `name` is a Wi-Fi card.
fn wireless(name: &str) -> bool {
    let device = Path::new(SYS_NET).join(name);
    device.join("wireless").exists() || device.join("phy80211").exists()
}

/// The bridge a VirtualBox card bridged to the host's device `device` can join instead: the
/// device itself when it is a bridge, else the bridge it is a port of; none when it is neither.
#[must_use]
pub fn bridge_for(device: &str) -> Option<String> {
    if !valid_name(device) {
        return None;
    }
    let path = Path::new(SYS_NET).join(device);
    if path.join("bridge").is_dir() {
        return Some(device.to_owned());
    }
    let master = std::fs::read_link(path.join("master")).ok()?;
    let name = master.file_name()?.to_str()?.to_owned();
    Path::new(SYS_NET).join(&name).join("bridge").is_dir().then_some(name)
}


/// The helper a card can join the bridge `name` with, or why it cannot, in words that say what
/// to do. An ACL file this user cannot read is left to the helper, which reads it as root.
pub fn check(name: &str) -> Result<PathBuf, String> {
    let (path, state) = find_helper();
    let Some(path) = path else {
        return Err(format!("QEMU's qemu-bridge-helper is not installed (none of {})", HELPERS.join(", ")));
    };
    if state != helper::OK {
        return Err(format!(
            "{} does not run as root: it needs to be set user id root (chmod u+s) or to have cap_net_admin",
            path.display()
        ));
    }
    if !valid_name(name) || !Path::new(SYS_NET).join(name).join("bridge").is_dir() {
        return Err(format!("the host has no bridge {name}"));
    }
    match parse_acl(Path::new(ACL_FILE), &mut |path| std::fs::read_to_string(path)) {
        Ok(rules) if !allowed(&rules, name) => Err(format!("{ACL_FILE} does not allow the bridge {name}: add the line 'allow {name}'")),
        _ => Ok(path),
    }
}
