// SPDX-License-Identifier: GPL-3.0-only

//! The menu bar of a screen in a window of its own, as a VirtualBox machine's window has one:
//! the machine, the view, the input and the devices. The items are the actions the main window
//! has for the machine, under the same rules; a frontend draws the menus with its toolkit and
//! carries out the [`Action`]s on the window's machine, whichever is selected in the list.

use qvirt_lib::State;
use qvirt_lib::storage::CdInfo;

use crate::fl;
use crate::screen_size::GuestSize;
use crate::usb::Devices;

/// What an item of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Pause,
    Resume,
    /// The machine's reset button.
    Reset,
    SaveState,
    Shutdown,
    PowerOff,
    /// The window to full screen and back.
    Fullscreen,
    /// The guest's screen follows the window's size, or no longer.
    FitGuest,
    /// The screen back into the main window.
    Attach,
    Keys(Keys),
    /// An image chosen into the CD drive of this index, of the machine's drives.
    ChooseIso(usize),
    EjectIso(usize),
    /// The cable of the network card of this index plugged in or pulled out.
    Cable(usize),
    /// A USB device of the host given to the machine or taken away: [`Devices::request`] of the
    /// window's machine says which call it is.
    Usb(u64),
}

/// The chords the host would take for itself, sent to the guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Keys {
    CtrlAltDel,
    CtrlAltBackspace,
    /// Ctrl+Alt with F1 to F12: a Linux guest's consoles.
    CtrlAltF(u8),
    PrintScreen,
    AltPrintScreen,
}

impl Keys {
    /// The chord as its keys are named on keyboards.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::CtrlAltDel => "Ctrl+Alt+Del".into(),
            Self::CtrlAltBackspace => "Ctrl+Alt+Backspace".into(),
            Self::CtrlAltF(number) => format!("Ctrl+Alt+F{number}"),
            Self::PrintScreen => "Print Screen".into(),
            Self::AltPrintScreen => "Alt+Print Screen".into(),
        }
    }

    /// The chord's keys by their W3C codes ([`qvirt_lib::keymap::qnum`]), pressed in this order
    /// and let go in the reverse.
    #[must_use]
    pub fn codes(self) -> Vec<&'static str> {
        const F: [&str; 12] = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];
        match self {
            Self::CtrlAltDel => vec!["ControlLeft", "AltLeft", "Delete"],
            Self::CtrlAltBackspace => vec!["ControlLeft", "AltLeft", "Backspace"],
            Self::CtrlAltF(number) => {
                let key = F.get(usize::from(number).wrapping_sub(1)).copied().unwrap_or("F1");
                vec!["ControlLeft", "AltLeft", key]
            }
            Self::PrintScreen => vec!["PrintScreen"],
            Self::AltPrintScreen => vec!["AltLeft", "PrintScreen"],
        }
    }
}

/// Whether the guest's screen can follow the window, as the menu offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// The machine's video adapter cannot be told a size: the item is gray; Settings says why,
    /// under the video adapter (`video-fit-hint`).
    Unsupported,
    Off,
    On,
}

/// An item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Button { label: String, action: Action, enabled: bool },
    Check { label: String, action: Action, checked: bool, enabled: bool },
    Divider,
    Folder { label: String, items: Vec<Item> },
}

/// A menu of the bar: its title and items.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub title: String,
    pub items: Vec<Item>,
}

/// What the menus depend on.
pub struct ScreenMenu<'a> {
    /// The window's machine's state; none for one the window does not know.
    pub state: Option<State>,
    /// A call of the window is under way: the machine's actions wait, as in the main window.
    pub busy: bool,
    pub fullscreen: bool,
    pub fit: Fit,
    /// The machine's CD drives; none read yet is an empty list.
    pub cds: &'a [CdInfo],
    /// Whether the cable of each network card is in, in order; none read yet is an empty list.
    pub cables: &'a [bool],
    /// The USB devices of the host for the machine; none before they are read.
    pub usb: Option<&'a Devices>,
}

impl ScreenMenu<'_> {
    /// The bar: "Машина", "Вигляд", "Введення", "Пристрої".
    #[must_use]
    pub fn menus(&self) -> Vec<Menu> {
        vec![
            Menu { title: fl!("menu-machine"), items: self.machine() },
            Menu { title: fl!("menu-view"), items: self.view() },
            Menu { title: fl!("menu-input"), items: input() },
            Menu { title: fl!("menu-devices"), items: self.devices() },
        ]
    }

    /// The state when the machine's actions may go: known and no call under way.
    fn idle(&self) -> Option<State> {
        self.state.filter(|_| !self.busy)
    }

    fn machine(&self) -> Vec<Item> {
        let when = |states: &[State]| self.idle().is_some_and(|state| states.contains(&state));
        let button = |label, action, enabled| Item::Button { label, action, enabled };
        let pause = if self.state == Some(State::Paused) {
            button(fl!("resume"), Action::Resume, when(&[State::Paused]))
        } else {
            button(fl!("pause"), Action::Pause, when(&[State::Running]))
        };
        vec![
            pause,
            button(fl!("menu-reset"), Action::Reset, when(&[State::Running, State::Paused])),
            button(fl!("save-state"), Action::SaveState, when(&[State::Running, State::Paused])),
            Item::Divider,
            button(fl!("shutdown"), Action::Shutdown, when(&[State::Running])),
            button(fl!("power-off"), Action::PowerOff, when(&[State::Running, State::Paused])),
        ]
    }

    fn view(&self) -> Vec<Item> {
        let fit = Item::Check {
            label: fl!("menu-fit-guest"),
            action: Action::FitGuest,
            checked: self.fit == Fit::On,
            enabled: self.fit != Fit::Unsupported,
        };
        vec![
            Item::Check { label: fl!("menu-fullscreen"), action: Action::Fullscreen, checked: self.fullscreen, enabled: true },
            fit,
            Item::Divider,
            Item::Button { label: fl!("menu-attach"), action: Action::Attach, enabled: true },
        ]
    }

    fn devices(&self) -> Vec<Item> {
        // An image goes in or out as in the Overview: of a running, paused or stopped machine.
        // The drive's name alone, its image's would make the line long.
        let free = self.idle().is_some_and(|state| matches!(state, State::Stopped | State::Running | State::Paused));
        let several = self.cds.len() > 1;
        let items: Vec<Item> = self
            .cds
            .iter()
            .enumerate()
            .filter(|(_, cd)| !cd.drivers)
            .map(|(index, cd)| {
                let label = if several { fl!("device-cd-n", number = (index + 1).to_string()) } else { fl!("drive-cd") };
                Item::Folder {
                    label,
                    items: vec![
                        Item::Button { label: fl!("iso-choose"), action: Action::ChooseIso(index), enabled: free },
                        Item::Button { label: fl!("iso-eject"), action: Action::EjectIso(index), enabled: free && !cd.iso.is_empty() },
                    ],
                }
            })
            .collect();
        let mut items = if items.is_empty() {
            // reason: the action of a gray item is never taken.
            vec![Item::Button { label: fl!("menu-no-drives"), action: Action::Attach, enabled: false }]
        } else {
            items
        };
        let idle = self.idle().is_some();
        if !self.cables.is_empty() {
            items.push(Item::Divider);
        }
        items.extend(cables(self.cables, idle));
        if let Some(usb) = self.usb.and_then(|usb| usb.menu(idle)) {
            items.extend([Item::Divider, usb]);
        }
        items
    }
}

/// The cable of each network card, in "Пристрої" and in the menu of the network's light under the
/// screen ([`crate::lights::Light::cables`]). `idle` is that the machine is known and no call of the
/// window is under way: `UpdateMachine` takes a cable in any state.
#[must_use]
pub fn cables(plugged: &[bool], idle: bool) -> Vec<Item> {
    let cable = |index: usize| {
        if plugged.len() > 1 { fl!("menu-cable-n", number = (index + 1).to_string()) } else { fl!("menu-cable") }
    };
    plugged
        .iter()
        .enumerate()
        .map(|(index, checked)| Item::Check { label: cable(index), action: Action::Cable(index), checked: *checked, enabled: idle })
        .collect()
}

fn input() -> Vec<Item> {
    let keys = |keys: Keys| Item::Button { label: keys.label(), action: Action::Keys(keys), enabled: true };
    vec![
        keys(Keys::CtrlAltDel),
        keys(Keys::CtrlAltBackspace),
        Item::Folder { label: "Ctrl+Alt+F1...F12".into(), items: (1..=12).map(|number| keys(Keys::CtrlAltF(number))).collect() },
        Item::Divider,
        keys(Keys::PrintScreen),
        keys(Keys::AltPrintScreen),
    ]
}

/// The guest's screen can follow the window: QEMU tells a size only to a virtio video adapter
/// (`virtio-vga`, `virtio-gpu-pci`), not to the standard VGA or a board's framebuffer. The guest
/// then needs its driver, Linux's `virtio_gpu` or Windows' `viogpudo` of virtio-win, and Windows
/// the service `vgpusrv` besides, which the guest tools do not install.
#[must_use]
pub fn fit_supported(details: &qvirt_lib::MachineDetails) -> bool {
    details.video == qvirt_lib::hardware::Video::Virtio.as_str()
        && qvirt_lib::hardware::Board::of_machine_type(&details.machine_type) == qvirt_lib::hardware::Board::Generic
}

/// The size to ask of the guest's screen for an area of `width` x `height` units of the toolkit
/// times `scale`, the application's own zoom where the toolkit has one: the desktop's logical
/// pixels, not the output's physical ones, as a guest runs at 100 % and on a high-density
/// output would get a screen too fine to read. The width goes down to a multiple of 8 as some
/// drivers want, at least 640x480; the millimetres are of 96 logical pixels to the inch. None
/// for an area not laid out yet.
#[must_use]
pub fn guest_size(width: f32, height: f32, scale: f32) -> Option<GuestSize> {
    if !(width > 0.0 && height > 0.0 && scale > 0.0) {
        return None;
    }
    // reason: window sizes of a few thousand pixels, positive.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (pixels, millimetres) = (
        |logical: f32| (logical * scale).floor().max(0.0) as u32,
        |logical: f32| (logical * 25.4 / 96.0).round().clamp(1.0, f32::from(u16::MAX)) as u16,
    );
    let w = (pixels(width) / 8 * 8).max(640);
    let h = (pixels(height) / 2 * 2).max(480);
    Some((w, h, millimetres(width), millimetres(height)))
}

#[cfg(test)]
mod tests {
    use qvirt_lib::State;
    use qvirt_lib::storage::CdInfo;

    use super::{Action, Fit, Item, Keys, ScreenMenu};

    fn enabled(items: &[Item], wanted: Action) -> Option<bool> {
        items.iter().find_map(|item| match item {
            Item::Button { action, enabled, .. } | Item::Check { action, enabled, .. } if *action == wanted => Some(*enabled),
            Item::Folder { items, .. } => enabled(items, wanted),
            _ => None,
        })
    }

    #[test]
    fn the_screen_window_s_menus_follow_the_machine() {
        let cds = [
            CdInfo { iso: "/isos/alpine.iso".into(), drivers: false, boot: 1 },
            CdInfo { iso: String::new(), drivers: true, boot: 0 },
        ];
        let cables = [true, false];
        let mut menu = ScreenMenu { state: Some(State::Running), busy: false, fullscreen: false, fit: Fit::Off, cds: &cds, cables: &cables, usb: None };
        let menus = menu.menus();
        assert_eq!(menus.len(), 4);
        let machine = &menus[0].items;
        assert_eq!(enabled(machine, Action::Pause), Some(true));
        assert_eq!(enabled(machine, Action::Resume), None);
        assert_eq!(enabled(machine, Action::Shutdown), Some(true));
        assert_eq!(enabled(machine, Action::Reset), Some(true));
        // The drivers drive is not among the devices; the other keeps its index. Each card's
        // cable after them, checked as it is.
        let devices = &menus[3].items;
        assert_eq!(devices.len(), 4);
        assert!(matches!(&devices[2], Item::Check { action: Action::Cable(0), checked: true, .. }));
        assert!(matches!(&devices[3], Item::Check { action: Action::Cable(1), checked: false, enabled: true, .. }));
        assert!(matches!(&devices[0], Item::Folder { label, .. } if !label.contains("alpine")), "{devices:?}");
        assert_eq!(enabled(devices, Action::EjectIso(0)), Some(true));

        // Paused: resume, no shutdown; busy: nothing of the machine's, the view and keys still.
        menu.state = Some(State::Paused);
        let machine = &menu.menus()[0].items;
        assert_eq!((enabled(machine, Action::Resume), enabled(machine, Action::Shutdown)), (Some(true), Some(false)));
        menu.busy = true;
        let menus = menu.menus();
        assert_eq!(enabled(&menus[0].items, Action::PowerOff), Some(false));
        assert_eq!(enabled(&menus[1].items, Action::Attach), Some(true));
        assert_eq!(enabled(&menus[2].items, Action::Keys(Keys::CtrlAltF(3))), Some(true));

        // No fitting for the adapter: the same short line, gray.
        menu.fit = Fit::Unsupported;
        let view = &menu.menus()[1].items;
        assert!(view.iter().any(|item| matches!(item, Item::Check { action: Action::FitGuest, enabled: false, .. })));
        // Every line short: no more than a few words.
        for menu in menu.menus() {
            for item in &menu.items {
                if let Item::Button { label, .. } | Item::Check { label, .. } | Item::Folder { label, .. } = item {
                    assert!(label.chars().count() <= 26, "{label}");
                }
            }
        }

        assert_eq!(super::guest_size(1000.5, 701.0, 1.0), Some((1000, 700, 265, 185)));
        assert_eq!(super::guest_size(1003.0, 700.0, 1.5), Some((1504, 1050, 265, 185)));
        assert_eq!(super::guest_size(200.0, 100.0, 1.0), Some((640, 480, 53, 26)));
        assert_eq!(super::guest_size(0.0, 700.0, 1.0), None);

        assert_eq!(Keys::CtrlAltF(12).codes(), ["ControlLeft", "AltLeft", "F12"]);
        assert_eq!(Keys::AltPrintScreen.codes(), ["AltLeft", "PrintScreen"]);
        for keys in [Keys::CtrlAltDel, Keys::CtrlAltBackspace, Keys::CtrlAltF(1), Keys::PrintScreen] {
            assert!(keys.codes().into_iter().all(|code| qvirt_lib::keymap::qnum(code).is_some()), "{keys:?}");
        }
    }
}
