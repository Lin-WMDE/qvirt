// SPDX-License-Identifier: GPL-3.0-only

//! A bridged card's bridge, as the card's editor offers it: the host's bridges QEMU may join
//! (`HostBridges`), why there are none, and where the help on making one is.

use qvirt_lib::bridge::{Bridges, helper};

use crate::fl;
use crate::localize::LANGUAGE_LOADER;

/// The help page on making a bridge, by the interface's language: Ukrainian's, else English's,
/// which is the site's own at its root.
#[must_use]
pub fn help_url() -> &'static str {
    let ukrainian = LANGUAGE_LOADER.current_languages().first().is_some_and(|language| language.language.as_str() == "uk");
    if ukrainian { "https://wmde.fun/uk/help/qvirt/bridge/" } else { "https://wmde.fun/help/qvirt/bridge/" }
}

/// The bridge choice of a card's editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BridgeChoice {
    /// The bridges to choose from: those QEMU may join, and the card's own if it is not among
    /// them, so a card whose bridge went away still shows it.
    pub names: Vec<String>,
    /// The card's bridge among `names`.
    pub selected: Option<usize>,
    /// Why no bridge can be joined, or what is wrong with the one chosen; none when all is well.
    pub problem: Option<String>,
    /// Point to the help on making a bridge: there is none to join.
    pub help: bool,
}

/// What the editor offers a card whose bridge is `current`; `bridges` none while the daemon has
/// not answered.
#[must_use]
pub fn choice(bridges: Option<&Bridges>, current: &str) -> BridgeChoice {
    let Some(bridges) = bridges else {
        return BridgeChoice { names: own(current), selected: (!current.is_empty()).then_some(0), ..BridgeChoice::default() };
    };
    let mut names: Vec<String> = bridges.usable().map(|bridge| bridge.name.clone()).collect();
    if !current.is_empty() && !names.iter().any(|name| name == current) {
        names.push(current.to_owned());
    }
    let selected = names.iter().position(|name| name == current);
    let chosen = bridges.bridges.iter().find(|bridge| bridge.name == current);
    let problem = match bridges.helper.as_str() {
        helper::MISSING => Some(fl!("bridge-helper-missing")),
        helper::NOT_ROOT => Some(fl!("bridge-helper-not-root")),
        _ if bridges.usable().next().is_none() => Some(fl!("bridge-none")),
        _ if !current.is_empty() && chosen.is_none() => Some(fl!("bridge-gone", name = current.to_owned())),
        _ if chosen.is_some_and(|bridge| !bridge.allowed) && bridges.acl_read => {
            Some(fl!("bridge-not-allowed", name = current.to_owned()))
        }
        _ if chosen.is_some_and(|bridge| bridge.wireless) => Some(fl!("bridge-wireless")),
        _ => None,
    };
    let help = bridges.helper != helper::OK || bridges.usable().next().is_none();
    BridgeChoice { names, selected, problem, help }
}

/// A card just made bridged, with no bridge yet, takes the first the host lets it join.
pub fn settle(fields: &mut crate::settings::NetworkFields, bridges: Option<&Bridges>) {
    if fields.mode == qvirt_lib::network::Mode::Bridge && fields.bridge.is_empty()
        && let Some(first) = bridges.and_then(|bridges| bridges.usable().next())
    {
        fields.bridge.clone_from(&first.name);
    }
}

fn own(current: &str) -> Vec<String> {
    if current.is_empty() { Vec::new() } else { vec![current.to_owned()] }
}

#[cfg(test)]
mod tests {
    use qvirt_lib::bridge::{BridgeInfo, Bridges, helper};

    use super::choice;

    fn bridge(name: &str, allowed: bool, wireless: bool) -> BridgeInfo {
        BridgeInfo { name: name.into(), allowed, wireless, ports: true }
    }

    #[test]
    fn a_card_is_offered_the_bridges_qemu_may_join() {
        let host = Bridges {
            helper: helper::OK.into(),
            helper_path: "/usr/lib/qemu/qemu-bridge-helper".into(),
            acl_read: true,
            bridges: vec![bridge("br0", true, false), bridge("virbr0", false, false), bridge("wbr0", true, true)],
        };
        let fine = choice(Some(&host), "br0");
        assert_eq!((fine.names.as_slice(), fine.selected, fine.problem.is_none(), fine.help), (&["br0".to_owned(), "wbr0".to_owned()][..], Some(0), true, false));
        // A bridge not allowed is offered only as the card's own, and said so.
        let denied = choice(Some(&host), "virbr0");
        assert_eq!((denied.names.len(), denied.selected), (3, Some(2)));
        assert!(denied.problem.is_some_and(|problem| problem.contains("virbr0")));
        assert!(choice(Some(&host), "wbr0").problem.is_some());
        assert!(choice(Some(&host), "br9").problem.is_some_and(|problem| problem.contains("br9")));
        // Nothing to join, or no helper: the help.
        let none = choice(Some(&Bridges { bridges: Vec::new(), ..host.clone() }), "");
        assert!(none.problem.is_some() && none.help && none.names.is_empty());
        let no_helper = choice(Some(&Bridges { helper: helper::MISSING.into(), ..host.clone() }), "br0");
        assert!(no_helper.problem.is_some() && no_helper.help);
        // An ACL file this user cannot read is left to the helper: every bridge is offered, the
        // first taken by a card made bridged, and none is said to be denied.
        let unread = Bridges { acl_read: false, bridges: vec![bridge("br0", false, false), bridge("virbr0", false, false)], ..host.clone() };
        let offered = choice(Some(&unread), "");
        assert_eq!((offered.names.as_slice(), offered.problem, offered.help), (&["br0".to_owned(), "virbr0".to_owned()][..], None, false));
        assert_eq!(choice(Some(&unread), "virbr0").problem, None);
        let mut fields = crate::settings::NetworkFields::of(&qvirt_lib::network::NetworkInfo { mode: "bridge".into(), ..qvirt_lib::network::NetworkInfo::default() });
        super::settle(&mut fields, Some(&unread));
        assert_eq!(fields.bridge, "br0");
        // Before the daemon answers: the card's own bridge alone.
        assert_eq!(choice(None, "br0").names, ["br0"]);
        assert_eq!(choice(None, "").names, [] as [String; 0]);
    }
}
