// SPDX-License-Identifier: GPL-3.0-only

//! qvirt, the command line front end of QVirt. Like every front end it only talks to the
//! daemon over the session bus. Machines are named by their names here; the daemon knows them
//! by uuid.

use std::path::PathBuf;
use std::process::ExitCode;

use qvirt_lib::template::{self, Family, TEMPLATES};
use qvirt_lib::{CreateOptions, DriversState, MachineChanges, ManagerProxy, describe};

const USAGE: &str = "\
Usage: qvirt COMMAND [ARGUMENTS]

Commands:
  list            the machines, their groups and whether they run
  create NAME [--os ID] [--group GROUP] [--iso PATH] [--disk GIB] [--memory MIB]
              [--cpus N] [--firmware uefi|uefi-secure-boot|bios]
              [--disk-bus virtio|sata|ide] [--nic virtio|e1000e|e1000|rtl8139]
              [--video virtio|vga|cirrus] [--usb xhci|uhci] [--tpm|--no-tpm]
              [--drivers|--no-drivers]
                  a new machine from a template (see templates); without --os the
                  template the ISO's label names, or linux. The rest overrides the template
  templates       the templates of guest systems and what they give a machine
  set NAME [--name NEW] [--group GROUP] [--icon ICON] [--memory MIB] [--cpus N] [--disk GIB]
           [--iso PATH | --eject] [--firmware ..] [--disk-bus ..] [--nic ..]
           [--video ..] [--usb ..] [--tpm|--no-tpm] [--drivers|--no-drivers]
                  change a machine; a running one takes --name, --group, --icon and the image
                  only
  icons           the icons a machine may wear (see set --icon)
  move NAME GROUP put a machine in a group; \"\" takes it out of any
  delete NAME     delete a stopped or saved machine with its disk
  start NAME      start a machine, or bring a saved one back where it was
  stop NAME       ask the guest to power off, as the power button does
  kill NAME       stop a machine at once
  pause NAME      freeze a running machine
  resume NAME     let a paused machine go on
  save NAME       save a machine's state to disk and end it
  discard NAME    throw away a saved state; the next start boots afresh
  stats NAME      one reading of a running machine's load: processor time, memory, disk
  guest NAME      what the guest agent of a running machine says: its host name and addresses
  drivers [--download]
                  where the virtio-win image (drivers and agent for Windows) stands;
                  --download fetches it if it is not there
  ping            ask the daemon for its version; starts it if it is not running

Options:
  -h, --help      show this help
  -V, --version   show the version of this program";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Ping,
    List,
    Templates,
    Icons,
    Create {
        name: String,
        /// The template; `None` lets the ISO's label decide.
        os: Option<String>,
        iso: Option<PathBuf>,
        /// Everything else; the ISO goes in once it is an absolute path. Boxed: the dictionary
        /// is ten times the size of any other command.
        options: Box<CreateOptions>,
    },
    Set {
        name: String,
        /// An image to put in; the path becomes absolute when the command runs.
        iso: Option<PathBuf>,
        /// Boxed for the size, as `Create`'s options.
        changes: Box<MachineChanges>,
    },
    Move(String, String),
    Delete(String),
    Start(String),
    Stop(String),
    Kill(String),
    Pause(String),
    Resume(String),
    Save(String),
    Discard(String),
    Stats(String),
    Guest(String),
    Drivers {
        download: bool,
    },
}

fn main() -> ExitCode {
    let command = match parse(std::env::args().skip(1).collect()) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("qvirt: {error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match command {
        Command::Help => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("qvirt {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("qvirt: cannot start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(execute(command)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("qvirt: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse(args: Vec<String>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let Some(word) = args.next() else {
        return Err("no command".into());
    };
    let command = match word.as_str() {
        "-h" | "--help" => Command::Help,
        "-V" | "--version" => Command::Version,
        "ping" => Command::Ping,
        "list" => Command::List,
        "templates" => Command::Templates,
        "icons" => Command::Icons,
        "create" => {
            let name = args.next().ok_or("create needs a name")?;
            let (mut os, mut iso, mut options) = (None, None, CreateOptions::default());
            while let Some(option) = args.next() {
                match option.as_str() {
                    "--tpm" => {
                        options.tpm = Some(true);
                        continue;
                    }
                    "--no-tpm" => {
                        options.tpm = Some(false);
                        continue;
                    }
                    "--drivers" | "--no-drivers" => {
                        options.drivers = Some(option == "--drivers");
                        continue;
                    }
                    _ => {}
                }
                let value = args.next().ok_or_else(|| format!("{option} needs a value"))?;
                match option.as_str() {
                    "--os" => os = Some(value),
                    "--group" => options.group = Some(value),
                    "--iso" => iso = Some(PathBuf::from(value)),
                    "--disk" => options.disk_gib = Some(number(&option, &value)?),
                    "--memory" => options.memory_mib = Some(number(&option, &value)?),
                    "--cpus" => options.cpus = Some(number(&option, &value)?),
                    "--firmware" => options.firmware = Some(value),
                    "--disk-bus" => options.disk_bus = Some(value),
                    "--nic" => options.nic = Some(value),
                    "--video" => options.video = Some(value),
                    "--usb" => options.usb = Some(value),
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            return Ok(Command::Create { name, os, iso, options: Box::new(options) });
        }
        "set" => {
            let name = args.next().ok_or("set needs a machine name")?;
            return parse_set(name, args);
        }
        "drivers" => match args.next().as_deref() {
            None => Command::Drivers { download: false },
            Some("--download") => Command::Drivers { download: true },
            Some(other) => return Err(format!("unknown option '{other}'")),
        },
        "move" => {
            let name = args.next().ok_or("move needs a machine name")?;
            let group = args.next().ok_or("move needs a group")?;
            Command::Move(name, group)
        }
        "delete" | "start" | "stop" | "kill" | "pause" | "resume" | "save" | "discard" | "stats" | "guest" => {
            let name = args.next().ok_or_else(|| format!("{word} needs a machine name"))?;
            match word.as_str() {
                "delete" => Command::Delete(name),
                "start" => Command::Start(name),
                "stop" => Command::Stop(name),
                "pause" => Command::Pause(name),
                "resume" => Command::Resume(name),
                "save" => Command::Save(name),
                "discard" => Command::Discard(name),
                "stats" => Command::Stats(name),
                "guest" => Command::Guest(name),
                _ => Command::Kill(name),
            }
        }
        other => return Err(format!("unknown command '{other}'")),
    };
    match args.next() {
        Some(extra) => Err(format!("unexpected '{extra}'")),
        None => Ok(command),
    }
}

/// `set NAME` and what follows it.
fn parse_set(name: String, mut args: std::vec::IntoIter<String>) -> Result<Command, String> {
    let (mut iso, mut changes) = (None, MachineChanges::default());
    while let Some(option) = args.next() {
        match option.as_str() {
            "--tpm" | "--no-tpm" => {
                changes.tpm = Some(option == "--tpm");
                continue;
            }
            "--drivers" | "--no-drivers" => {
                changes.drivers = Some(option == "--drivers");
                continue;
            }
            "--eject" => {
                changes.iso = Some(String::new());
                continue;
            }
            _ => {}
        }
        let value = args.next().ok_or_else(|| format!("{option} needs a value"))?;
        match option.as_str() {
            "--name" => changes.name = Some(value),
            "--icon" => changes.icon = Some(value),
        "--group" => changes.group = Some(value),
            "--iso" => iso = Some(PathBuf::from(value)),
            "--disk" => changes.disk_gib = Some(number(&option, &value)?),
            "--memory" => changes.memory_mib = Some(number(&option, &value)?),
            "--cpus" => changes.cpus = Some(number(&option, &value)?),
            "--firmware" => changes.firmware = Some(value),
            "--disk-bus" => changes.disk_bus = Some(value),
            "--nic" => changes.nic = Some(value),
            "--video" => changes.video = Some(value),
            "--usb" => changes.usb = Some(value),
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    if iso.is_some() && changes.iso.is_some() {
        return Err("--iso and --eject together".into());
    }
    if iso.is_none() && changes == MachineChanges::default() {
        return Err("set needs something to change".into());
    }
    Ok(Command::Set { name, iso, changes: Box::new(changes) })
}

/// A template's name in English: its own, or what the generic ones stand for.
fn template_name(template: &template::Template) -> String {
    let name = template.name.unwrap_or(match template.family {
        Family::Linux => "Other Linux",
        Family::Windows | Family::Other => "Other system",
    });
    if template.bits32 {
        format!("{name} (32-bit)")
    } else {
        name.to_owned()
    }
}

fn number(option: &str, value: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| format!("{option} takes a whole number, not '{value}'"))
}

#[allow(clippy::too_many_lines)] // one arm per command
async fn execute(command: Command) -> Result<(), String> {
    let connection = zbus::Connection::session()
        .await
        .map_err(|error| format!("cannot reach the session bus: {error}"))?;
    let manager = ManagerProxy::new(&connection)
        .await
        .map_err(|error| describe(&error))?;
    let call = |error: zbus::Error| describe(&error);
    match command {
        Command::Help | Command::Version => {}
        Command::Ping => println!("qvirtd {}", manager.version().await.map_err(call)?),
        Command::List => {
            let machines = manager.list_machines().await.map_err(call)?;
            let column = |name: &str, get: fn(&qvirt_lib::MachineInfo) -> &str| {
                machines
                    .iter()
                    .map(|machine| get(machine).chars().count())
                    .max()
                    .unwrap_or(0)
                    .max(name.len())
            };
            let width = column("NAME", |machine| &machine.name);
            let group_width = column("GROUP", |machine| &machine.group);
            println!("{:width$}  {:group_width$}  {:7}  UUID", "NAME", "GROUP", "STATE");
            for machine in machines {
                println!(
                    "{:width$}  {:group_width$}  {:7}  {}",
                    machine.name, machine.group, machine.state, machine.uuid
                );
            }
        }
        Command::Templates => {
            println!("{:15}  {:28}  HARDWARE", "ID", "NAME");
            for template in TEMPLATES {
                let hardware = template.hardware;
                println!(
                    "{:15}  {:28}  {} {} {} {} {}{}{}",
                    template.id,
                    template_name(template),
                    hardware.firmware.as_str(),
                    hardware.disk_bus.as_str(),
                    hardware.nic.as_str(),
                    hardware.video.as_str(),
                    hardware.usb.as_str(),
                    if hardware.tpm { " tpm" } else { "" },
                    if hardware.drivers { " drivers" } else { "" },
                );
            }
        }
        Command::Icons => {
            for icon in qvirt_lib::icons::ICONS {
                println!("{:30}  {:9}  {}", icon.name, format!("{:?}", icon.group).to_lowercase(), icon.title.unwrap_or(""));
            }
        }
        Command::Create { name, os, iso, mut options } => {
            // The daemon has a working directory of its own: it gets an absolute path.
            let iso = iso
                .map(|iso| std::fs::canonicalize(&iso).map_err(|error| format!("{}: {error}", iso.display())))
                .transpose()?;
            let os = os
                .or_else(|| {
                    let label = qvirt_lib::iso::volume_label(iso.as_deref()?)?;
                    Some(template::detect(&label)?.id.to_owned())
                })
                .unwrap_or_else(|| template::FALLBACK.to_owned());
            options.iso = iso.map(|iso| iso.to_string_lossy().into_owned());
            let uuid = manager.create_machine(&name, &os, *options).await.map_err(call)?;
            println!("created {name} ({uuid}) from template {os}");
        }
        Command::Set { name, iso, mut changes } => {
            if let Some(iso) = iso {
                // The daemon has a working directory of its own: it gets an absolute path.
                let iso = std::fs::canonicalize(&iso).map_err(|error| format!("{}: {error}", iso.display()))?;
                changes.iso = Some(iso.to_string_lossy().into_owned());
            }
            manager
                .update_machine(&uuid(&manager, &name).await?, *changes)
                .await
                .map_err(call)?;
        }
        Command::Move(name, group) => manager
            .set_group(&uuid(&manager, &name).await?, &group)
            .await
            .map_err(call)?,
        Command::Delete(name) => manager.delete_machine(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Start(name) => manager.start(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Stop(name) => manager.shutdown(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Kill(name) => manager.power_off(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Pause(name) => manager.pause(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Resume(name) => manager.resume(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Save(name) => manager.save_state(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Discard(name) => manager.discard_state(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Stats(name) => {
            let stats = manager
                .machine_stats(&uuid(&manager, &name).await?)
                .await
                .map_err(call)?;
            println!("time_usec           {}", stats.time_usec);
            println!("cpu_usec            {}", stats.cpu_usec);
            println!("memory_bytes        {}", stats.memory_bytes);
            println!("disk_read_bytes     {}", stats.disk_read_bytes);
            println!("disk_written_bytes  {}", stats.disk_written_bytes);
        }
        Command::Guest(name) => {
            let guest = manager.guest_info(&uuid(&manager, &name).await?).await.map_err(call)?;
            if !guest.agent {
                println!("agent      no answer");
                return Ok(());
            }
            println!("agent      answers");
            println!("hostname   {}", guest.hostname);
            println!("addresses  {}", guest.addresses.join(" "));
        }
        Command::Drivers { download } => {
            if download {
                manager.download_drivers().await.map_err(call)?;
            }
            let status = manager.drivers_status().await.map_err(call)?;
            match status.state() {
                Some(DriversState::Ready) => println!("ready        {}", status.label),
                Some(DriversState::Downloading) => {
                    println!("downloading  {} of {} bytes", status.done, status.total);
                }
                Some(DriversState::Failed) => println!("failed       {}", status.error),
                Some(DriversState::Absent) | None => println!("{}", status.state),
            }
        }
    }
    Ok(())
}

async fn uuid(manager: &ManagerProxy<'_>, name: &str) -> Result<String, String> {
    manager
        .list_machines()
        .await
        .map_err(|error| describe(&error))?
        .into_iter()
        .find(|machine| machine.name == name)
        .map(|machine| machine.uuid)
        .ok_or_else(|| format!("no machine named '{name}'"))
}

#[cfg(test)]
mod tests {
    use super::{Command, parse};
    use qvirt_lib::{CreateOptions, MachineChanges};

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn create_takes_its_options_in_any_order() {
        assert_eq!(
            parse(words("create alpine --memory 512 --iso a.iso --group Servers --disk 2")),
            Ok(Command::Create {
                name: "alpine".into(),
                os: None,
                iso: Some("a.iso".into()),
                options: Box::new(CreateOptions {
                    group: Some("Servers".into()),
                    disk_gib: Some(2),
                    memory_mib: Some(512),
                    ..CreateOptions::default()
                }),
            })
        );
    }

    #[test]
    fn the_guest_agent_and_the_drivers_image() {
        assert_eq!(parse(words("guest alpine")), Ok(Command::Guest("alpine".into())));
        assert_eq!(parse(words("drivers")), Ok(Command::Drivers { download: false }));
        assert_eq!(parse(words("drivers --download")), Ok(Command::Drivers { download: true }));
        assert!(parse(words("drivers --now")).is_err());
        assert_eq!(
            parse(words("set win --drivers")),
            Ok(Command::Set {
                name: "win".into(),
                iso: None,
                changes: Box::new(MachineChanges { drivers: Some(true), ..MachineChanges::default() }),
            })
        );
        let Ok(Command::Create { options, .. }) = parse(words("create win --os windows10 --no-drivers")) else {
            panic!("create did not parse");
        };
        assert_eq!(options.drivers, Some(false));
    }

    #[test]
    fn create_takes_a_template_and_hardware() {
        assert_eq!(
            parse(words("create xp --os windowsxp --tpm --nic e1000 --disk-bus sata --no-tpm")),
            Ok(Command::Create {
                name: "xp".into(),
                os: Some("windowsxp".into()),
                iso: None,
                options: Box::new(CreateOptions {
                    nic: Some("e1000".into()),
                    disk_bus: Some("sata".into()),
                    tpm: Some(false),
                    ..CreateOptions::default()
                }),
            })
        );
        assert_eq!(parse(words("templates")), Ok(Command::Templates));
    }

    #[test]
    fn set_takes_what_changes() {
        assert_eq!(
            parse(words("set alpine --memory 1024 --eject --name beta --no-tpm --icon windows")),
            Ok(Command::Set {
                name: "alpine".into(),
                iso: None,
                changes: Box::new(MachineChanges {
                    name: Some("beta".into()),
                    icon: Some("windows".into()),
                    memory_mib: Some(1024),
                    iso: Some(String::new()),
                    tpm: Some(false),
                    ..MachineChanges::default()
                }),
            })
        );
        assert!(parse(words("set alpine")).is_err());
        assert!(parse(words("set alpine --iso a.iso --eject")).is_err());
    }

    #[test]
    fn commands_on_a_machine_need_its_name() {
        assert_eq!(parse(words("start alpine")), Ok(Command::Start("alpine".into())));
        assert_eq!(parse(words("stats alpine")), Ok(Command::Stats("alpine".into())));
        assert_eq!(parse(words("pause alpine")), Ok(Command::Pause("alpine".into())));
        assert_eq!(parse(words("resume alpine")), Ok(Command::Resume("alpine".into())));
        assert_eq!(parse(words("save alpine")), Ok(Command::Save("alpine".into())));
        assert_eq!(parse(words("discard alpine")), Ok(Command::Discard("alpine".into())));
        assert!(parse(words("start")).is_err());
        assert!(parse(words("start a b")).is_err());
    }

    #[test]
    fn move_takes_a_name_and_a_group() {
        assert_eq!(
            parse(words("move alpine Test")),
            Ok(Command::Move("alpine".into(), "Test".into()))
        );
        assert!(parse(words("move alpine")).is_err());
    }

    #[test]
    fn bad_input_is_a_usage_error() {
        assert!(parse(words("")).is_err());
        assert!(parse(words("create a --disk lots")).is_err());
        assert!(parse(words("create a --colour red")).is_err());
        assert!(parse(words("frobnicate")).is_err());
    }
}
