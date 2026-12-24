// SPDX-License-Identifier: GPL-3.0-only

//! A message over the main window as the WMDE window draws one (libcosmic's `widget::dialog` in a
//! window of its own): a title, the text under it, the buttons at the right with the chosen action
//! last, on WMDE's theme in a band of their own. In place of `gtk::AlertDialog`, which lays its
//! buttons out across the bottom and takes no class for them.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

use super::{App, ICON, MESSAGE_CLASS, SPACE_L, SPACE_M, SPACE_S, SPACE_XXS, margins, rows};

/// What a message calls once it goes away: whether its chosen action was pressed.
type Answer = Rc<RefCell<Option<Box<dyn FnOnce(bool)>>>>;

/// The message's width, as libcosmic's dialog has it.
const MESSAGE_WIDTH: i32 = 570;
/// The most of its text's height, as in libcosmic's dialog: a longer text scrolls, and the buttons
/// stay on the desktop.
const TEXT_HEIGHT: i32 = 300;

/// How the chosen action's button looks.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Standard,
    Suggested,
    Destructive,
}

/// A message that is open, by what of it may change meanwhile.
pub(super) struct Open {
    pub(super) window: gtk::Window,
    body: gtk::Label,
    /// The scroll `body` is in.
    scroll: gtk::ScrolledWindow,
    /// The chosen action.
    pub(super) primary: gtk::Button,
}

impl Open {
    /// The text under the title; without one the message has no line for it.
    pub(super) fn set_body(&self, body: &str) {
        self.body.set_text(body);
        self.scroll.set_visible(!body.is_empty());
    }
}

/// The scroll of a message's `text`, which follows what the text becomes.
fn text_scroll(text: &gtk::Label) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(TEXT_HEIGHT)
        // The focus is the buttons' and the control's. Not `focusable`: a scroll without it still
        // takes a Tab, and the focus is nowhere.
        .can_focus(false)
        .child(text)
        .build();
    let around = scroll.downgrade();
    text.connect_label_notify(move |text| {
        if let Some(scroll) = around.upgrade() {
            fit_text(text, &scroll);
        }
    });
    scroll
}

/// Lets `text` scroll once it is higher than `TEXT_HEIGHT`. A shorter one has no scrollbar, for
/// whose least height the message would be higher than the text needs.
fn fit_text(text: &gtk::Label, scroll: &gtk::ScrolledWindow) {
    let (_, height, _, _) = text.measure(gtk::Orientation::Vertical, MESSAGE_WIDTH - SPACE_M);
    scroll.set_vscrollbar_policy(if height > TEXT_HEIGHT { gtk::PolicyType::Automatic } else { gtk::PolicyType::Never });
}

impl App {
    /// A modal message over the main window: `title`, `body`, the button `primary` and, at its
    /// left, a button `secondary` that closes the message, as Escape and the window's close do.
    /// `done` gets whether `primary` was pressed, once, however the message goes away. Gives the
    /// label of the body, for a later text.
    pub(super) fn message(
        &self,
        title: &str,
        body: &str,
        primary: (&str, Kind),
        secondary: Option<&str>,
        done: impl FnOnce(bool) + 'static,
    ) -> gtk::Label {
        self.message_with(title, body, None, primary, secondary, done).body
    }

    /// The same with a `control` under the text, 16 from it, as libcosmic's dialog has one.
    pub(super) fn message_with(
        &self,
        title: &str,
        body: &str,
        control: Option<&gtk::Widget>,
        primary: (&str, Kind),
        secondary: Option<&str>,
        done: impl FnOnce(bool) + 'static,
    ) -> Open {
        // A wrapped label asks for its whole line's width, and the window would grow to it: one
        // character asked, it wraps at the message's width.
        let heading = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(1).build();
        // WMDE's title4, as libcosmic's dialog has its title: 167% of the body's size, bold.
        heading.set_markup(&format!("<span size=\"167%\" weight=\"bold\">{}</span>", glib::markup_escape_text(title)));
        // A name in it may be one word longer than the line.
        rows::break_anywhere(&heading);
        let text = gtk::Label::builder().label(body).xalign(0.0).wrap(true).max_width_chars(1).selectable(true).build();
        // Selectable for copying an error, yet not where the focus starts: it would select it all.
        text.set_focusable(false);
        // A path in it may be longer than the line.
        rows::break_anywhere(&text);
        let scroll = text_scroll(&text);

        let (label, kind) = primary;
        let primary = gtk::Button::with_label(label);
        match kind {
            Kind::Standard => {}
            Kind::Suggested => primary.add_css_class("suggested-action"),
            Kind::Destructive => primary.add_css_class("destructive-action"),
        }
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XXS);
        buttons.set_halign(gtk::Align::End);
        let secondary = secondary.map(gtk::Button::with_label);
        if let Some(secondary) = &secondary {
            buttons.append(secondary);
        }
        buttons.append(&primary);

        let content = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
        margins(&content, SPACE_M, SPACE_M);
        // The room at the right is each part's own: the scrollbar runs in it, not over the text.
        content.set_margin_end(0);
        content.set_size_request(MESSAGE_WIDTH - SPACE_M, -1);
        heading.set_margin_end(SPACE_M);
        text.set_margin_end(SPACE_M);
        content.append(&heading);
        content.append(&scroll);
        if let Some(control) = control {
            control.set_margin_top(SPACE_S - SPACE_XXS);
            control.set_margin_end(SPACE_M);
            content.append(control);
        }
        // A box around the content's margins, for its colour to run from edge to edge.
        let upper = gtk::Box::new(gtk::Orientation::Vertical, 0);
        upper.append(&content);
        if self.layered {
            // The buttons stand in a band on the window's own colour, 16 above and below them.
            upper.add_css_class(MESSAGE_CLASS);
            margins(&buttons, SPACE_S, SPACE_M);
        } else {
            // One colour for both: the buttons are a part of the content, 32 under it.
            margins(&buttons, SPACE_M, SPACE_M);
            buttons.set_margin_top(SPACE_L - SPACE_M);
        }
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&upper);
        page.append(&buttons);

        let window = gtk::Window::builder()
            .icon_name(ICON)
            .modal(true)
            .transient_for(&self.window)
            .destroy_with_parent(true)
            .resizable(false)
            .child(&page)
            .build();
        // In the window the text has its font.
        fit_text(&text, &scroll);
        // The main window's title, the machine and its state in it, also as they change.
        self.window.bind_property("title", &window, "title").sync_create().build();
        if let Some(application) = self.window.application() {
            window.set_application(Some(&application));
        }

        let done: Answer = Rc::new(RefCell::new(Some(Box::new(done))));
        let answer = move |chosen: bool| {
            if let Some(done) = done.borrow_mut().take() {
                done(chosen);
            }
        };
        let open = Open { window: window.clone(), body: text, scroll, primary: primary.clone() };
        open.set_body(body);
        let (chosen, shut) = (answer.clone(), window.clone());
        primary.connect_clicked(move |_| {
            chosen(true);
            shut.close();
        });
        if let Some(secondary) = &secondary {
            let shut = window.clone();
            secondary.connect_clicked(move |_| shut.close());
        }
        window.connect_close_request(move |_| {
            answer(false);
            glib::Propagation::Proceed
        });
        // Escape closes it, as it did the alert.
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

        // The focus, and Enter, on the chosen action; before a destructive one, on the button
        // that closes.
        let first = match (kind, secondary) {
            (Kind::Destructive, Some(secondary)) => secondary,
            _ => primary,
        };
        window.set_default_widget(Some(&first));
        window.present();
        first.grab_focus();
        open
    }
}
