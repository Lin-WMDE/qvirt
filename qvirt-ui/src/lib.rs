// SPDX-License-Identifier: GPL-3.0-only

//! What QVirt's graphical frontends share and no toolkit draws: the interface text in Ukrainian
//! and English, the names of templates, hardware, devices and states, sizes, the fields of the
//! New dialog and of a machine's Settings and Hardware and what of them changed, the lights
//! under a screen and the log. A frontend draws them with its own toolkit and lays them out as
//! the WMDE window does; so the frontends read and behave alike by their making.

// The macro reaches the crate through this path in whatever crate it is expanded in.
pub use i18n_embed_fl;

pub mod bridges;
pub mod create;
pub mod desktop;
pub mod fields;
pub mod guest_folders;
pub mod import;
pub mod keys;
pub mod lights;
pub mod localize;
pub mod log;
pub mod names;
pub mod screen_menu;
pub mod screen_size;
pub mod sections;
pub mod settings;
pub mod snapshots;
pub mod text;
pub mod units;
pub mod usb;
