// SPDX-License-Identifier: GPL-3.0-only

//! qvirt-gtk, the QVirt window on GTK 4 for desktops other than WMDE, under X11 and Wayland.
//! A client of the daemon like the WMDE window and the command line: the machines by group on
//! the left, the sections of the chosen machine on the right, the actions on it at the top.

mod columns;
mod daemon;
mod fit;
mod graph;
mod icons;
mod load;
mod screen;
mod sheet;
mod window;

use gtk::glib;
use gtk::prelude::*;
use qvirt_ui::fl;

fn main() -> glib::ExitCode {
    // Warnings by default, so that what goes to the journal alone is there.
    qvirt_ui::log::init("warn");
    qvirt_ui::localize::localize();

    // Under X11 the window's class comes from the program's name: the application id ties
    // the window to its desktop entry there as the app id does under Wayland.
    glib::set_prgname(Some(window::APP_ID));
    glib::set_application_name(&fl!("app-title"));

    icons::register();
    let application = gtk::Application::builder().application_id(window::APP_ID).build();
    application.connect_activate(window::activate);
    application.run()
}
