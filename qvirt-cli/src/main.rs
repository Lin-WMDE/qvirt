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
  list            the machines and whether they run
  create NAME [--iso PATH] [--disk GIB] [--memory MIB] [--cpus N]
                  a new machine; 20 GiB of disk, 2048 MiB of memory and 2 processors
                  unless given
  delete NAME     delete a stopped machine with its disk
  start NAME      start a machine
  stop NAME       ask the guest to power off, as the power button does
  kill NAME       stop a machine at once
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
        iso: Option<PathBuf>,
        disk_gib: u32,
        memory_mib: u32,
        cpus: u32,
    },
    Delete(String),
    Start(String),
    Stop(String),
    Kill(String),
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
            let (mut iso, mut disk_gib, mut memory_mib, mut cpus) =
                (None, DEFAULT_DISK_GIB, DEFAULT_MEMORY_MIB, DEFAULT_CPUS);
            while let Some(option) = args.next() {
                let value = args.next().ok_or_else(|| format!("{option} needs a value"))?;
                match option.as_str() {
                    "--iso" => iso = Some(PathBuf::from(value)),
                    "--disk" => disk_gib = number(&option, &value)?,
                    "--memory" => memory_mib = number(&option, &value)?,
                    "--cpus" => cpus = number(&option, &value)?,
                    other => return Err(format!("unknown option '{other}'")),
                }
            }
            return Ok(Command::Create {
                name,
                iso,
                disk_gib,
                memory_mib,
                cpus,
            });
        }
        "delete" | "start" | "stop" | "kill" => {
            let name = args.next().ok_or_else(|| format!("{word} needs a machine name"))?;
            match word.as_str() {
                "delete" => Command::Delete(name),
                "start" => Command::Start(name),
                "stop" => Command::Stop(name),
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
            let width = machines
                .iter()
                .map(|machine| machine.name.chars().count())
                .max()
                .unwrap_or(0)
                .max("NAME".len());
            println!("{:width$}  {:7}  UUID", "NAME", "STATE");
            for machine in machines {
                println!("{:width$}  {:7}  {}", machine.name, machine.state, machine.uuid);
            }
        }
        Command::Create {
            name,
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
                .create_machine(&name, &iso, disk_gib, memory_mib, cpus)
                .await
                .map_err(call)?;
            println!("created {name} ({uuid})");
        }
        Command::Delete(name) => manager.delete_machine(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Start(name) => manager.start(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Stop(name) => manager.shutdown(&uuid(&manager, &name).await?).await.map_err(call)?,
        Command::Kill(name) => manager.power_off(&uuid(&manager, &name).await?).await.map_err(call)?,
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
            parse(words("create alpine --memory 512 --iso a.iso --disk 2")),
            Ok(Command::Create {
                name: "alpine".into(),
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
        assert!(parse(words("start")).is_err());
        assert!(parse(words("start a b")).is_err());
    }

    #[test]
    fn bad_input_is_a_usage_error() {
        assert!(parse(words("")).is_err());
        assert!(parse(words("create a --disk lots")).is_err());
        assert!(parse(words("create a --colour red")).is_err());
        assert!(parse(words("frobnicate")).is_err());
    }
}
