// SPDX-License-Identifier: GPL-3.0-only

//! A message over the main window as the WMDE window draws one (libcosmic's `widget::dialog`): a
//! title, the text under it, the buttons at the right with the chosen action last. In place of
//! `gtk::AlertDialog`, which lays its buttons out across the bottom and takes no class for them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

use qvirt_ui::fl;

use super::{App, ICON, SPACE_L, SPACE_M, SPACE_XXS};

/// What a message calls once it goes away: whether its chosen action was pressed.
type Answer = Rc<RefCell<Option<Box<dyn FnOnce(bool)>>>>;

/// The message's width, as libcosmic's dialog has it.
const MESSAGE_WIDTH: i32 = 570;

/// How the chosen action's button looks.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Standard,
    Suggested,
    Destructive,
}

impl App {
    /// A modal message over the main window: `title`, `body`, the button `primary` and, at its
    /// left, a button `secondary` that only closes. `done` gets whether `primary` was pressed,
    /// once, however the message goes away. A message not `closable` goes only by `primary`:
    /// Escape and the window's close leave it. Gives the label of the body, for a later text.
    pub(super) fn message(
        &self,
        title: &str,
        body: &str,
        primary: (&str, Kind),
        secondary: Option<&str>,
        closable: bool,
        done: impl FnOnce(bool) + 'static,
    ) -> gtk::Label {
        // A wrapped label asks for its whole line's width, and the window would grow to it: one
        // character asked, it wraps at the message's width.
        let heading = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(1).build();
        // WMDE's title4, as libcosmic's dialog has its title: 167% of the body's size, bold.
        heading.set_markup(&format!("<span size=\"167%\" weight=\"bold\">{}</span>", glib::markup_escape_text(title)));
        let text = gtk::Label::builder().label(body).xalign(0.0).wrap(true).max_width_chars(1).selectable(true).build();
        // Selectable for copying an error, yet not where the focus starts: it would select it all.
        text.set_focusable(false);

        let (label, kind) = primary;
        let primary = gtk::Button::with_label(label);
        match kind {
            Kind::Standard => {}
            Kind::Suggested => primary.add_css_class("suggested-action"),
            Kind::Destructive => primary.add_css_class("destructive-action"),
        }
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XXS);
        buttons.set_halign(gtk::Align::End);
        buttons.set_margin_top(SPACE_L - SPACE_XXS);
        let secondary = secondary.map(gtk::Button::with_label);
        if let Some(secondary) = &secondary {
            buttons.append(secondary);
        }
        buttons.append(&primary);

        let content = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
        content.set_margin_top(SPACE_M);
        content.set_margin_bottom(SPACE_M);
        content.set_margin_start(SPACE_M);
        content.set_margin_end(SPACE_M);
        content.set_size_request(MESSAGE_WIDTH - 2 * SPACE_M, -1);
        content.append(&heading);
        content.append(&text);
        content.append(&buttons);

        let window = gtk::Window::builder()
            .title(fl!("app-title"))
            .icon_name(ICON)
            .modal(true)
            .transient_for(&self.window)
            .destroy_with_parent(true)
            .resizable(false)
            .deletable(closable)
            .child(&content)
            .build();
        if let Some(application) = self.window.application() {
            window.set_application(Some(&application));
        }

        let done: Answer = Rc::new(RefCell::new(Some(Box::new(done))));
        let answer = move |chosen: bool| {
            if let Some(done) = done.borrow_mut().take() {
                done(chosen);
            }
        };
        let pressed = Rc::new(Cell::new(false));
        let (chosen, shut, by_primary) = (answer.clone(), window.clone(), Rc::clone(&pressed));
        primary.connect_clicked(move |_| {
            by_primary.set(true);
            chosen(true);
            shut.close();
        });
        if let Some(secondary) = &secondary {
            let shut = window.clone();
            secondary.connect_clicked(move |_| shut.close());
        }
        window.connect_close_request(move |_| {
            if !closable && !pressed.get() {
                return glib::Propagation::Stop;
            }
            answer(false);
            glib::Propagation::Proceed
        });
        // Escape closes it, as it did the alert.
        if closable {
            let keys = gtk::EventControllerKey::new();
            let shut = window.clone();
            keys.connect_key_pressed(move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    shut.close();
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            });
            window.add_controller(keys);
        }

        // The focus, and Enter, on the button that only closes where there is one.
        let first = secondary.unwrap_or(primary);
        window.set_default_widget(Some(&first));
        window.present();
        first.grab_focus();
        text
    }
}
