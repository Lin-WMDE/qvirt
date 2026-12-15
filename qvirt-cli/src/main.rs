// SPDX-License-Identifier: GPL-3.0-only

//! qvirt, the command line front end of QVirt. Like every front end it only talks to the
//! daemon over the session bus. Machines are named by their names here; the daemon knows them
//! by uuid.

use std::path::PathBuf;
use std::process::ExitCode;

use qvirt_lib::{DEFAULT_CPUS, DEFAULT_DISK_GIB, DEFAULT_MEMORY_MIB, ManagerProxy, describe};

const USAGE: &str = "\
Usage: qvirt COMMAND [ARGUMENTS]

Commands:
  list            the machines, their groups and whether they run
  create NAME [--group GROUP] [--iso PATH] [--disk GIB] [--memory MIB] [--cpus N]
                  a new machine; 20 GiB of disk, 2048 MiB of memory and 2 processors
                  unless given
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
    Create {
        name: String,
        group: String,
        iso: Option<PathBuf>,
        disk_gib: u32,
        memory_mib: u32,
        cpus: u32,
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
        "create" => {
            let name = args.next().ok_or("create needs a name")?;
            let (mut group, mut iso, mut disk_gib, mut memory_mib, mut cpus) =
                (String::new(), None, DEFAULT_DISK_GIB, DEFAULT_MEMORY_MIB, DEFAULT_CPUS);
            while let Some(option) = args.next() {
                let value = args.next().ok_or_else(|| format!("{option} needs a value"))?;
                match option.as_str() {
                    "--group" => group = value,
                    "--iso" => iso = Some(PathBuf::from(value)),
                    "--disk" => disk_gib = number(&option, &value)?,
                    "--memory" => memory_mib = number(&option, &value)?,
                    "--cpus" => cpus = number(&option, &value)?,
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            return Ok(Command::Create {
                name,
                group,
                iso,
                disk_gib,
                memory_mib,
                cpus,
            });
        }
        "move" => {
            let name = args.next().ok_or("move needs a machine name")?;
            let group = args.next().ok_or("move needs a group")?;
            Command::Move(name, group)
        }
        "delete" | "start" | "stop" | "kill" | "pause" | "resume" | "save" | "discard" | "stats" => {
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

fn number(option: &str, value: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| format!("{option} takes a whole number, not '{value}'"))
}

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
        Command::Create {
            name,
            group,
            iso,
            disk_gib,
            memory_mib,
            cpus,
        } => {
            // The daemon has a working directory of its own: it gets an absolute path.
            let iso = match iso {
                Some(iso) => std::fs::canonicalize(&iso)
                    .map_err(|error| format!("{}: {error}", iso.display()))?
                    .to_string_lossy()
                    .into_owned(),
                None => String::new(),
            };
            let uuid = manager
                .create_machine(&name, &group, &iso, disk_gib, memory_mib, cpus)
                .await
                .map_err(call)?;
            println!("created {name} ({uuid})");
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

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn create_takes_its_options_in_any_order() {
        assert_eq!(
            parse(words("create alpine --memory 512 --iso a.iso --group Servers --disk 2")),
            Ok(Command::Create {
                name: "alpine".into(),
                group: "Servers".into(),
                iso: Some("a.iso".into()),
                disk_gib: 2,
                memory_mib: 512,
                cpus: 2,
            })
        );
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
