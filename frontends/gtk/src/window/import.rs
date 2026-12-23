// SPDX-License-Identifier: GPL-3.0-only

//! Import of a machine, as in the WMDE window: Import on the strip chooses a VirtualBox
//! machine's settings file (`.vbox`) or an appliance (`.ova`, `.ovf`), the daemon says what
//! importing it makes (`InspectImport`), and a dialog of its own shows that with the name, the
//! group and, for a `.vbox`, whether the disks are used as they are, then imports
//! (`ImportMachine`). One dialog at a time: a second file takes the open one's place. The fields
//! and the words are qvirt-ui's `import::ImportForm`.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib, pango};

use qvirt_lib::vbox::ImportPlan;
use qvirt_ui::import::ImportForm;
use qvirt_ui::{fl, units};

use super::rows::{self, Card};
use super::{App, ICON, SPACE_M, SPACE_S, SPACE_XS, SPACE_XXS, margins};
use crate::daemon;
use crate::sheet::Sheet;

/// The dialog's size; lower where the desktop is.
const IMPORT_SIZE: (i32, i32) = (620, 680);
/// The width of the name and group fields.
const TEXT_WIDTH: i32 = 260;
/// How often the bar runs while the daemon has not said how far the import is.
const PULSE: Duration = Duration::from_millis(100);

/// The open dialog: its window, its fields, and the widgets that follow them.
pub(super) struct ImportWindow {
    window: gtk::Window,
    form: ImportForm,
    /// What the scroll holds, built anew when what it shows changes.
    content: gtk::Box,
    /// The refusal, over the buttons and out of the scroll, so that it is seen.
    error: gtk::Label,
    /// In the refusal's place while the daemon imports: the bar and the line under it.
    progress: gtk::Box,
    /// The copy's share once the daemon says it; running before, and with `link`.
    bar: gtk::ProgressBar,
    progress_text: gtk::Label,
    confirm: gtk::Button,
}

impl ImportWindow {
    /// The refusal, or the bar while the import goes, from the fields.
    fn show_progress(&self) {
        let form = &self.form;
        self.error.set_text(form.error.as_deref().unwrap_or_default());
        self.error.set_visible(!form.busy && form.error.is_some());
        self.progress.set_visible(form.busy);
        if let Some(fraction) = form.fraction() {
            self.bar.set_fraction(f64::from(fraction));
        }
        self.progress_text.set_text(&form.progress_text());
    }
}

impl App {
    /// Import: the file chooser for a VirtualBox machine's settings file or an appliance, then
    /// what importing it makes; a refusal is the main window's error dialog.
    pub(super) fn choose_import(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        for pattern in qvirt_ui::import::PATTERNS {
            filter.add_pattern(pattern);
        }
        filter.set_name(Some(&fl!("import-filter")));
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title(fl!("choose-import-title"))
            .modal(true)
            .filters(&filters)
            .default_filter(&filter)
            .build();
        let app = Rc::clone(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            if let Some(path) = chosen.ok().and_then(|file| file.path()) {
                app.inspect_import(path);
            }
        });
    }

    fn inspect_import(self: &Rc<Self>, path: PathBuf) {
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let asked = path.to_string_lossy().into_owned();
            let plan = daemon::call(&manager, move |manager| async move { manager.inspect_import(&asked).await }).await;
            match plan {
                Ok(plan) => app.open_import(path, plan),
                Err(error) => app.show_error(error),
            }
        });
    }

    /// The dialog for `plan`, in the place of one already open.
    fn open_import(self: &Rc<Self>, path: PathBuf, plan: ImportPlan) {
        let open = self.import.borrow_mut().take();
        if let Some(open) = open {
            open.window.close();
        }
        let content = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        // The scrollbar runs in this room, not over the words.
        content.set_margin_end(SPACE_S);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&content)
            .build();
        let cancel = gtk::Button::with_label(&fl!("cancel"));
        let confirm = gtk::Button::with_label(&fl!("import-confirm"));
        // Added, not set in the builder, where it would replace the button's `text-button` class.
        confirm.add_css_class("suggested-action");
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        buttons.append(&spacer);
        buttons.append(&cancel);
        buttons.append(&confirm);
        let body = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        margins(&body, SPACE_M, SPACE_M);
        // A wrapped label asks for its whole line's width, and the window would grow to it: one
        // character asked, it wraps at the dialog's width.
        let error = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(1).selectable(true).visible(false).build();
        let bar = gtk::ProgressBar::new();
        let progress_text = gtk::Label::builder().xalign(0.0).build();
        let progress = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
        progress.set_visible(false);
        progress.append(&bar);
        progress.append(&progress_text);
        body.append(&scroll);
        body.append(&error);
        body.append(&progress);
        body.append(&buttons);
        let window = gtk::Window::builder()
            .title(fl!("import-title"))
            .icon_name(ICON)
            .transient_for(&self.window)
            .destroy_with_parent(true)
            .resizable(false)
            // The WMDE window's size is the dialog's own: the body inside its margins takes the rest.
            .child(&Sheet::new(&body, IMPORT_SIZE))
            .build();
        if let Some(application) = self.window.application() {
            window.set_application(Some(&application));
        }
        let weak = Rc::downgrade(self);
        let closing = window.clone();
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                let mut slot = app.import.borrow_mut();
                if slot.as_ref().is_some_and(|open| open.window == closing) {
                    slot.take();
                }
            }
            glib::Propagation::Proceed
        });
        let shut = window.clone();
        cancel.connect_clicked(move |_| shut.close());
        self.on_click(&confirm, Self::submit_import);
        *self.import.borrow_mut() = Some(ImportWindow {
            window: window.clone(),
            form: ImportForm::new(path, plan),
            content,
            error,
            progress,
            bar,
            progress_text,
            confirm,
        });
        self.rebuild_import();
        window.present();
    }

    /// An edit of the fields; Import follows it.
    fn import_edit(&self, edit: impl FnOnce(&mut ImportForm)) {
        if let Some(open) = self.import.borrow_mut().as_mut() {
            edit(&mut open.form);
            open.confirm.set_sensitive(!open.form.busy && open.form.options().is_some());
        }
    }

    /// The dialog's content anew from the fields: the choices under the file's name, what the
    /// copy takes, what the machine will be, what does not come along, the refusal.
    fn rebuild_import(self: &Rc<Self>) {
        let slot = self.import.borrow();
        let Some(open) = slot.as_ref() else { return };
        let form = &open.form;
        let content = &open.content;
        while let Some(child) = content.first_child() {
            content.remove(&child);
        }
        let free = !form.busy;
        open.confirm.set_sensitive(free && form.options().is_some());

        let choices = Card::new(Some(&form.file_name()));
        let name = rows::entry(&form.name, None, TEXT_WIDTH, self.handler(|app, name| app.import_edit(|form| form.name = name)));
        name.set_editable(free);
        choices.add(&fl!("field-name"), &name);
        let group = rows::entry(&form.group, None, TEXT_WIDTH, self.handler(|app, group| app.import_edit(|form| form.group = group)));
        group.set_editable(free);
        choices.add(&fl!("field-group"), &group);
        // An appliance's disks are always copied: no switch, and the line under the choices is
        // only what the copy takes.
        if form.can_link() {
            let link = rows::switch(
                form.link,
                self.handler(|app, on| {
                    app.import_edit(|form| form.link = on);
                    // The line under the choices follows the switch, once it is done with it.
                    let weak = Rc::downgrade(app);
                    glib::idle_add_local_once(move || {
                        if let Some(app) = weak.upgrade() {
                            app.rebuild_import();
                        }
                    });
                }),
            );
            link.set_sensitive(free);
            choices.add(&fl!("import-link"), &link);
        }
        content.append(&choices.root);

        let copy_total = fl!("import-copy-total", size = units::size(form.copy_size()));
        let hint = if !form.can_link() {
            copy_total
        } else if form.link {
            fl!("import-link-hint")
        } else {
            format!("{copy_total} {}", fl!("import-link-hint"))
        };
        content.append(&gtk::Label::builder().label(hint).xalign(0.0).wrap(true).build());

        let summary = Card::new(None);
        for (label, value) in form.lines() {
            let value = rows::text(&value);
            // A file's or a shared directory's name may be longer than the line.
            value.set_wrap_mode(pango::WrapMode::WordChar);
            summary.add(&label, &value);
        }
        content.append(&summary.root);

        let notes = form.notes();
        if !notes.is_empty() {
            let list = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXS);
            let heading = gtk::Label::builder().xalign(0.0).build();
            heading.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(&fl!("import-notes"))));
            list.append(&heading);
            for note in notes {
                let note = gtk::Label::builder()
                    .label(format!("- {note}"))
                    .xalign(0.0)
                    .wrap(true)
                    .wrap_mode(pango::WrapMode::WordChar)
                    .build();
                list.append(&note);
            }
            content.append(&list);
        }
        open.show_progress();
    }

    /// An `ImportProgress` of the daemon: the open dialog's bar follows it when it is its file's.
    pub(super) fn import_progress(&self, path: &str, done: u64, total: u64) {
        if let Some(open) = self.import.borrow_mut().as_mut() {
            open.form.take_progress(path, done, total);
            open.show_progress();
        }
    }

    /// Runs the bar of the dialog `window` while its import goes and the daemon has not said how
    /// far it is; ends with the import or the dialog.
    fn pulse_import(self: &Rc<Self>, window: gtk::Window) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(PULSE, move || {
            let Some(app) = weak.upgrade() else { return glib::ControlFlow::Break };
            let slot = app.import.borrow();
            let Some(open) = slot.as_ref().filter(|open| open.window == window && open.form.busy) else {
                return glib::ControlFlow::Break;
            };
            if open.form.fraction().is_none() {
                open.bar.pulse();
            }
            glib::ControlFlow::Continue
        });
    }

    /// `ImportMachine` with the fields: made, the dialog closes and the new machine is selected;
    /// refused, the refusal stands in the dialog itself. The answer is for the dialog that asked:
    /// closed meanwhile, or replaced by another file's, it is left alone.
    fn submit_import(self: &Rc<Self>) {
        let (window, path, options) = {
            let mut slot = self.import.borrow_mut();
            let Some(open) = slot.as_mut() else { return };
            let Some(options) = open.form.options() else { return };
            if open.form.busy {
                return;
            }
            (open.window.clone(), open.form.path.to_string_lossy().into_owned(), options)
        };
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        if let Some(open) = self.import.borrow_mut().as_mut() {
            open.form.start();
            open.bar.set_fraction(0.0);
        }
        self.rebuild_import();
        self.pulse_import(window.clone());
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let imported = daemon::call(&manager, move |manager| async move { manager.import_machine(&path, options).await }).await;
            let asking = app.import.borrow().as_ref().is_some_and(|open| open.window == window);
            match imported {
                Ok(uuid) => {
                    // The machine is made whether its dialog is still open or not; it is chosen
                    // only for the dialog that asked, as in the WMDE window.
                    if asking {
                        app.import.borrow_mut().take();
                        window.close();
                        *app.select_after_list.borrow_mut() = Some(uuid);
                    }
                    app.list();
                }
                Err(error) => {
                    if !asking {
                        // The dialog was closed while the import went on: the refusal is told
                        // all the same (an outdated daemon as the restart's message).
                        app.show_error(error);
                        return;
                    }
                    if error == qvirt_lib::OUTDATED {
                        app.show_outdated(qvirt_ui::sections::Outdated::side());
                    }
                    if let Some(open) = app.import.borrow_mut().as_mut() {
                        open.form.stop((error != qvirt_lib::OUTDATED).then_some(error));
                    }
                    app.rebuild_import();
                }
            }
        });
    }
}
