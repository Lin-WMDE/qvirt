// SPDX-License-Identifier: GPL-3.0-only

//! The New dialog, `qvirt_ui::create::Form`, by the names its fields have in the page: `name`,
//! `image`, `os`, and in the expert mode `memory`, `disk` and the hardware. In the page `new/`
//! stands before them.

use qvirt_lib::MachineInfo;
use qvirt_ui::create::{Form, Request};
use qvirt_ui::fields::HardwareField;

use crate::model::Model;
use crate::store::{Store, Stored};

impl Model {
    /// Opens the dialog in the mode of the last one; its group is the selected machine's.
    pub fn open_new(&mut self) {
        if self.new.is_none() && self.machines.is_some() {
            let group = self.selected().map(|machine: &MachineInfo| machine.group.clone()).unwrap_or_default();
            self.new = Some(Form::new(group, self.expert));
        }
    }

    pub fn turn_mode(&mut self) {
        if let Some(form) = self.new.as_mut().filter(|form| !form.busy) {
            form.expert = !form.expert;
            self.expert = form.expert;
        }
    }

    /// Puts what the browser sent into `field`; whether it was taken.
    pub fn edit_new(&mut self, field: &str, value: &str) -> bool {
        let Some(mut form) = self.new.take() else { return false };
        let taken = !form.busy && put(&mut form, field, value, self.stored(Store::Images)).is_some();
        self.new = Some(form);
        taken
    }

    /// The machine to be made; the fields wait for the daemon's answer.
    pub fn submit_new(&mut self) -> Option<Request> {
        let form = self.new.as_mut().filter(|form| !form.busy)?;
        let request = form.request()?;
        form.busy = true;
        form.error = None;
        Some(request)
    }

    /// The images are others now: one that is gone is no longer chosen.
    pub fn images_changed(&mut self) {
        let Some(mut form) = self.new.take() else { return };
        if !form.busy {
            for chosen in [&mut form.iso, &mut form.image] {
                chosen.take_if(|image| !self.stored(Store::Images).has(image));
            }
        }
        self.new = Some(form);
    }
}

/// `None` for a field or a value there is not.
fn put(form: &mut Form, field: &str, value: &str, stored: &Stored) -> Option<()> {
    let text = || value.to_owned();
    let on = value == "on";
    let place = || value.parse::<usize>().ok();
    let generic = !form.board();
    let mut hardware = |field: HardwareField| field.apply(&mut form.hardware);
    match field {
        "name" => form.name = text(),
        "group" => form.group = text(),
        "image" if value.is_empty() => (form.iso, form.image) = (None, None),
        "image" => form.set_image(stored.find(value)?.path.clone()),
        "arch" => form.set_platform(place()?),
        "os" => form.set_template_at(place()?),
        "disk" => form.disk_gib = text(),
        // The rest is a board's own.
        "memory" if generic => form.memory_mib = text(),
        "cpus" if generic => form.cpus = text(),
        "firmware" if generic => hardware(HardwareField::Firmware(place()?)),
        "disk-bus" if generic => hardware(HardwareField::DiskBus(place()?)),
        "nic" if generic => hardware(HardwareField::Nic(place()?)),
        "video" if generic => hardware(HardwareField::Video(place()?)),
        "usb" if generic => hardware(HardwareField::Usb(place()?)),
        "tpm" if generic => hardware(HardwareField::Tpm(on)),
        "drivers" if generic => hardware(HardwareField::Drivers(on)),
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use qvirt_lib::hardware::DiskBus;
    use qvirt_lib::{CreateOptions, State};

    use crate::form::tests::stored;
    use crate::model::Model;
    use crate::store::Store;
    use crate::model::tests::{machine, model};

    /// The dialog over a machine of the group "Work".
    fn opened() -> Model {
        let mut model = model("/");
        model.set_machines(vec![machine("a", State::Stopped, "Work")]);
        model.set_stored(Store::Images, stored(&["alpine.iso", "2026-raspios-trixie.img.xz"]));
        model.open_new();
        model
    }

    #[test]
    fn the_basic_mode_leaves_the_rest_to_the_template() {
        let mut model = opened();
        assert!(model.submit_new().is_none(), "without a name");
        assert!(model.edit_new("name", " box ") && model.edit_new("image", "alpine.iso") && !model.edit_new("image", "../secret"));
        let request = model.submit_new().expect("a request");
        assert_eq!(request.name, "box");
        // `stored` names no file there is: what has no label is a system image.
        let image = Some("/home/olha/.qvirt/iso/alpine.iso".to_owned());
        assert_eq!(request.options, CreateOptions { group: Some("Work".into()), image, ..CreateOptions::default() });
        // Until the daemon has answered nothing moves.
        assert!(!model.edit_new("name", "other") && model.submit_new().is_none());
        model.turn_mode();
        assert!(!model.expert);
    }

    #[test]
    fn the_expert_mode_sends_its_fields_and_is_remembered() {
        let mut model = opened();
        model.turn_mode();
        for (field, value) in [("name", "box"), ("memory", "3000"), ("cpus", "3"), ("disk", "7"), ("disk-bus", "1"), ("tpm", "off")] {
            assert!(model.edit_new(field, value), "{field}");
        }
        let options = model.submit_new().expect("a request").options;
        assert_eq!((options.memory_mib, options.cpus, options.disk_gib, options.tpm), (Some(3000), Some(3), Some(7), Some(false)));
        assert_eq!(options.disk_bus.as_deref(), Some(DiskBus::ALL[1].as_str()));
        model.new = None;
        model.open_new();
        assert!(model.new.as_ref().is_some_and(|form| form.expert && form.name.is_empty() && form.group == "Work"));
    }

    #[test]
    fn a_board_keeps_its_hardware_and_needs_its_image() {
        let mut model = opened();
        assert!(model.edit_new("image", "2026-raspios-trixie.img.xz") && model.edit_new("name", "pi"));
        assert!(model.new.as_ref().is_some_and(qvirt_ui::create::Form::board));
        assert!(!model.edit_new("memory", "1") && !model.edit_new("nic", "0") && model.edit_new("disk", "16"));
        assert!(model.new.as_ref().is_some_and(|form| form.request().is_some()));
        // Somebody deleted the image meanwhile.
        model.set_stored(Store::Images, stored(&["alpine.iso"]));
        assert!(model.submit_new().is_none() && model.new.as_ref().is_some_and(|form| form.obstacle().is_some()));
    }

    #[test]
    fn there_is_no_dialog_before_the_machines() {
        let mut model = model("/");
        model.machines = None;
        model.open_new();
        assert!(model.new.is_none() && !model.edit_new("name", "a"));
    }
}
