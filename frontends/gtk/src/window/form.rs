// SPDX-License-Identifier: GPL-3.0-only

//! The "New virtual machine" dialog, as in the WMDE window: a window of its own, one at a time,
//! in two modes. The basic mode takes a name, an image, a system and a group and leaves the rest
//! to the system's template; the expert mode shows the template's numbers and hardware and lets
//! them be changed. The fields and their checks are qvirt-ui's `create::Form`.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use qvirt_ui::create::Form;
use qvirt_ui::fields::HardwareField;
use qvirt_ui::{fl, names, units};

use super::rows::{self, Card};
use super::settings::IntoFn;
use super::{App, ICON, SPACE_M, SPACE_S, SPACE_XS, SPACE_XXS, SPACE_XXXS, machine_image, margins};
use crate::daemon;
use crate::sheet::Sheet;

/// The dialog's size in the basic mode and in the expert one, which has ten fields more; lower
/// where the desktop is.
const BASIC_SIZE: (i32, i32) = (520, 500);
const EXPERT_SIZE: (i32, i32) = (560, 760);
/// The widths of the name and group fields and of the number fields.
const TEXT_WIDTH: i32 = 240;
const NUMBER_WIDTH: i32 = 120;
const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

fn form_size(expert: bool) -> (i32, i32) {
    if expert { EXPERT_SIZE } else { BASIC_SIZE }
}

/// The open dialog: its window, its fields, and the widgets that follow them.
pub(super) struct FormWindow {
    window: gtk::Window,
    /// The window's body, of its mode's size.
    sheet: Sheet,
    form: Form,
    /// What the scroll holds, built anew when the system, the image or the mode changes.
    content: gtk::Box,
    /// Between the scroll and the buttons, in sight wherever the fields are scrolled to: why
    /// Create is gray (`Form::obstacle`), and under it the daemon's refusal. Shown while there is
    /// one.
    obstacle: gtk::Label,
    error: gtk::Label,
    mode: gtk::Button,
    create: gtk::Button,
}

impl App {
    /// The dialog, or the one already open brought forward; its group is the selected machine's.
    pub(super) fn open_form(self: &Rc<Self>) {
        if let Some(open) = self.form.borrow().as_ref() {
            open.window.present();
            return;
        }
        let group = self.model.borrow().selected_machine().map(|machine| machine.group.clone()).unwrap_or_default();
        let form = Form::new(group, self.expert_mode.get());

        let content = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&content)
            .build();
        let mode = gtk::Button::builder().css_classes(["flat"]).build();
        let cancel = gtk::Button::with_label(&fl!("cancel"));
        let create = gtk::Button::with_label(&fl!("create"));
        // Added, not set in the builder, where it would replace the button's `text-button` class.
        create.add_css_class("suggested-action");
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        buttons.append(&mode);
        buttons.append(&spacer);
        buttons.append(&cancel);
        buttons.append(&create);
        let body = gtk::Box::new(gtk::Orientation::Vertical, SPACE_S);
        margins(&body, SPACE_M, SPACE_M);
        // One character asked, or the window would grow to the whole line; the fields' scroll gives
        // the lines their height.
        let words = || {
            let label = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(1).visible(false).build();
            rows::break_anywhere(&label);
            label
        };
        let (obstacle, error) = (words(), words());
        error.set_selectable(true);
        body.append(&scroll);
        body.append(&obstacle);
        body.append(&error);
        body.append(&buttons);
        // The dialog keeps the size of its mode: it is not resizable, and takes its content's. The
        // WMDE window's size is the dialog's own: the body inside its margins takes the rest.
        let sheet = Sheet::new(&body, form_size(form.expert));
        let window = gtk::Window::builder()
            .title(fl!("create-title"))
            .icon_name(ICON)
            .transient_for(&self.window)
            .destroy_with_parent(true)
            .resizable(false)
            .child(&sheet)
            .build();
        if let Some(application) = self.window.application() {
            window.set_application(Some(&application));
        }
        let weak = Rc::downgrade(self);
        window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.form.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        let shut = window.clone();
        cancel.connect_clicked(move |_| shut.close());
        self.on_click(&mode, Self::toggle_form_mode);
        self.on_click(&create, Self::submit_form);

        *self.form.borrow_mut() = Some(FormWindow {
            window: window.clone(),
            sheet,
            form,
            content,
            obstacle,
            error,
            mode,
            create,
        });
        self.rebuild_form();
        window.present();
    }

    /// An edit of the fields; Create follows it.
    fn form_edit(&self, edit: impl FnOnce(&mut Form)) {
        if let Some(open) = self.form.borrow_mut().as_mut() {
            edit(&mut open.form);
            open.create.set_sensitive(!open.form.busy && open.form.request().is_some());
        }
    }

    /// An edit that changes what the dialog shows: built anew once its control is done with it.
    fn form_relayout(self: &Rc<Self>, edit: impl FnOnce(&mut Form)) {
        self.form_edit(edit);
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.rebuild_form();
            }
        });
    }

    fn toggle_form_mode(self: &Rc<Self>) {
        let expert = {
            let mut slot = self.form.borrow_mut();
            let Some(open) = slot.as_mut() else { return };
            open.form.expert = !open.form.expert;
            open.form.expert
        };
        // The mode is remembered while the window runs: the next dialog opens in it.
        self.expert_mode.set(expert);
        self.rebuild_form();
    }

    /// The dialog's content anew from the fields.
    #[allow(clippy::too_many_lines)] // one dialog, field after field
    fn rebuild_form(self: &Rc<Self>) {
        let slot = self.form.borrow();
        let Some(open) = slot.as_ref() else { return };
        let form = &open.form;
        let content = &open.content;
        while let Some(child) = content.first_child() {
            content.remove(&child);
        }
        open.sheet.set_size(form_size(form.expert));
        open.mode.set_label(&if form.expert { fl!("basic-mode") } else { fl!("expert-mode") });
        open.mode.set_sensitive(!form.busy);
        open.create.set_sensitive(!form.busy && form.request().is_some());
        for (label, words) in [(&open.obstacle, form.obstacle()), (&open.error, form.error.clone())] {
            label.set_visible(words.is_some());
            label.set_text(&words.unwrap_or_default());
        }

        let system = Card::new(None);
        system.add(
            &fl!("field-name"),
            &rows::entry(&form.name, None, TEXT_WIDTH, self.handler(|app, name| app.form_edit(|form| form.name = name))),
        );
        let image = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XS);
        let file = form.iso.as_ref().or(form.image.as_ref()).map_or_else(
            || fl!("no-iso"),
            |path| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
        );
        image.append(&gtk::Label::builder().label(file).wrap(true).build());
        let choose = gtk::Button::with_label(&fl!("choose-iso"));
        choose.set_sensitive(!form.busy);
        let weak = Rc::downgrade(self);
        choose.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let target = Rc::clone(&app);
            app.choose_form_file(move |path| target.form_relayout(|form| form.set_image(path)));
        });
        image.append(&choose);
        system.add(&fl!("field-image"), &image);
        // The architecture first, then a system of it: one list of every template is too long.
        system.add(
            &fl!("field-arch"),
            &rows::dropdown(
                &form.platform_labels,
                form.platform_index(),
                self.handler(|app, index| app.form_relayout(|form| form.set_platform(index))),
            ),
        );
        let icons: Vec<&'static str> = form.os_templates.iter().map(|template| template.icon).collect();
        system.add(&fl!("field-os"), &self.os_dropdown(form.template_index(), &form.os_labels, icons));
        system.add(
            &fl!("field-group"),
            &rows::entry(&form.group, Some(&fl!("no-group")), TEXT_WIDTH, self.handler(|app, group| app.form_edit(|form| form.group = group))),
        );
        content.append(&system.root);
        if form.expert {
            let numbers = Card::new(None);
            let number = |label: String, value: &str, set: fn(&mut Form, String)| {
                numbers.add(&label, &rows::entry(value, None, NUMBER_WIDTH, self.handler(move |app, value| app.form_edit(|form| set(form, value)))));
            };
            // A board's memory and processors are the board's.
            if form.board() {
                numbers.add(&fl!("field-memory"), &rows::text(&form.memory_mib));
                numbers.add(&fl!("field-cpus"), &rows::text(&form.cpus));
            } else {
                number(fl!("field-memory"), &form.memory_mib, |form, value| form.memory_mib = value);
                number(fl!("field-cpus"), &form.cpus, |form, value| form.cpus = value);
            }
            number(fl!("field-disk"), &form.disk_gib, |form, value| form.disk_gib = value);
            content.append(&numbers.root);
            let hardware = Card::new(None);
            let changed: Rc<dyn Fn(HardwareField)> =
                Rc::new(self.handler(|app, field: HardwareField| app.form_relayout(|form| field.apply(&mut form.hardware))));
            rows::hardware_rows(&hardware, form.hardware, Some(&changed));
            content.append(&hardware.root);
        } else {
            // What the template gives, so the basic mode hides nothing it decides.
            let template = form.template;
            let summary = fl!(
                "template-summary",
                memory = units::size(u64::from(template.memory_mib) * MIB),
                cpus = template.cpus,
                disk = units::size(u64::from(template.disk_gib) * GIB)
            );
            let lines = gtk::Box::new(gtk::Orientation::Vertical, SPACE_XXXS);
            for line in [summary, names::hardware(template.hardware)] {
                lines.append(&gtk::Label::builder().label(line).xalign(0.0).wrap(true).build());
            }
            content.append(&lines);
        }
    }

    /// The systems of the chosen architecture, every one with its template's icon.
    fn os_dropdown(self: &Rc<Self>, selected: Option<usize>, labels: &[String], icons: Vec<&'static str>) -> gtk::DropDown {
        let strings: Vec<&str> = labels.iter().map(String::as_str).collect();
        let model = gtk::StringList::new(&strings);
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            // The name 24 after the icon's start, where libcosmic's dropdown puts it.
            let line = gtk::Box::new(gtk::Orientation::Horizontal, SPACE_XXS);
            line.append(&gtk::Box::new(gtk::Orientation::Horizontal, 0));
            line.append(&gtk::Label::builder().xalign(0.0).build());
            item.set_child(Some(&line));
        });
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let (Some(line), Some(text)) = (
                item.child().and_downcast::<gtk::Box>(),
                item.item().and_downcast::<gtk::StringObject>(),
            ) else {
                return;
            };
            let (Some(icon_place), Some(label)) = (
                line.first_child().and_downcast::<gtk::Box>(),
                line.last_child().and_downcast::<gtk::Label>(),
            ) else {
                return;
            };
            while let Some(child) = icon_place.first_child() {
                icon_place.remove(&child);
            }
            if let Some(icon) = usize::try_from(item.position()).ok().and_then(|position| icons.get(position)) {
                icon_place.append(&machine_image(icon, 16));
            }
            label.set_text(&text.string());
        });
        let dropdown = gtk::DropDown::builder().model(&model).factory(&factory).build();
        if let Some(selected) = selected.and_then(|selected| u32::try_from(selected).ok()) {
            dropdown.set_selected(selected);
        }
        dropdown.connect_selected_notify(self.handler(|app, dropdown: gtk::DropDown| {
            if let Ok(position) = usize::try_from(dropdown.selected())
                && dropdown.selected() != gtk::INVALID_LIST_POSITION
            {
                app.form_relayout(|form| form.set_template_at(position));
            }
        }).into_fn());
        dropdown
    }

    /// The modal file chooser of the dialog: an installation ISO or a system image.
    fn choose_form_file(&self, done: impl FnOnce(std::path::PathBuf) + 'static) {
        let Some(window) = self.form.borrow().as_ref().map(|open| open.window.clone()) else { return };
        let dialog = gtk::FileDialog::builder().title(fl!("choose-system-image-title")).modal(true).build();
        dialog.open(Some(&window), gio::Cancellable::NONE, move |chosen| {
            if let Some(path) = chosen.ok().and_then(|file| file.path()) {
                done(path);
            }
        });
    }

    /// `CreateMachine` with the fields: made, the dialog closes and the new machine is selected;
    /// refused, the refusal stands in the dialog itself.
    fn submit_form(self: &Rc<Self>) {
        let request = {
            let mut slot = self.form.borrow_mut();
            let Some(open) = slot.as_mut() else { return };
            let Some(request) = open.form.request() else { return };
            if open.form.busy {
                return;
            }
            open.form.busy = true;
            open.form.error = None;
            request
        };
        let Some(manager) = self.model.borrow().manager.clone() else { return };
        let Some(window) = self.form.borrow().as_ref().map(|open| open.window.clone()) else { return };
        self.rebuild_form();
        let app = Rc::clone(self);
        glib::spawn_future_local(async move {
            let created = daemon::call(&manager, move |manager| async move {
                manager.create_machine(&request.name, &request.os, request.options).await
            })
            .await;
            // The answer is the dialog's that asked: one opened after a Cancel is another's.
            let asking = app.form.borrow().as_ref().is_some_and(|open| open.window == window);
            match created {
                Ok(uuid) => {
                    if asking {
                        app.form.borrow_mut().take();
                        window.close();
                        *app.select_after_list.borrow_mut() = Some(uuid);
                    }
                    app.list();
                }
                Err(error) => {
                    if !asking {
                        // Its dialog is gone: the refusal is told all the same (an outdated
                        // daemon as the restart's message).
                        app.show_error(error);
                        return;
                    }
                    if let Some(open) = app.form.borrow_mut().as_mut() {
                        open.form.busy = false;
                        if error != qvirt_lib::OUTDATED {
                            open.form.error = Some(error.clone());
                        }
                    }
                    if error == qvirt_lib::OUTDATED {
                        app.show_outdated(qvirt_ui::sections::Outdated::side());
                    }
                    app.rebuild_form();
                }
            }
        });
    }
}

/// The dialog's slot in the window.
pub(super) type FormSlot = RefCell<Option<FormWindow>>;
