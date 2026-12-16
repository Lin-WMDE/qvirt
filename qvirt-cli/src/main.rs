// SPDX-License-Identifier: GPL-3.0-only

//! qvirt, the command line front end of QVirt. Like every front end it only talks to the
//! daemon over the session bus. Machines are named by their names here; the daemon knows them
//! by uuid.

use std::path::PathBuf;
use std::process::ExitCode;

use qvirt_lib::network::{self, Forward, Mode, NetworkInfo};
use qvirt_lib::template::{self, Family, TEMPLATES};
use qvirt_lib::{CreateOptions, DriversState, MachineChanges, ManagerProxy, describe};

const USAGE: &str = "\
Usage: qvirt COMMAND [ARGUMENTS]

Commands:
  list            the machines, their groups and whether they run
  create NAME [--os ID] [--group GROUP] [--iso PATH] [--disk GIB] [--memory MIB]
              [--cpus N] [--firmware uefi|uefi-secure-boot|bios]
              [--disk-bus virtio|sata|ide] [--nic virtio|e1000e|e1000|rtl8139|pcnet]
              [--video virtio|vga|cirrus] [--usb xhci|uhci] [--tpm|--no-tpm]
              [--drivers|--no-drivers]
                  a new machine from a template (see templates); without --os the
                  template the ISO's label names, or linux. The rest overrides the template
  templates       the templates of guest systems and what they give a machine
  set NAME [--name NEW] [--group GROUP] [--icon ICON] [--memory MIB] [--cpus N] [--disk GIB]
           [--iso PATH | --eject] [--firmware ..] [--disk-bus ..] [--nic ..]
           [--video ..] [--usb ..] [--tpm|--no-tpm] [--drivers|--no-drivers]
           [--clock utc|localtime] [--hyperv|--no-hyperv]
           [--add-card] [--remove-card N] [--card N]
           [--network nat|internal|tunnel|none] [--nat-net A.B.C.D/N|default]
           [--forward [tcp|udp:][ADDR:]HOST:GUEST].. [--no-forward [tcp|udp:]HOST]..
           [--no-forwards] [--internal NETWORK] [--tunnel PORT:HOST:PORT] [--mac MAC|auto]
           [--link|--no-link] [--capture|--no-capture]
                  change a machine; a running one takes --name, --group, --icon, the image,
                  the forwards, the cable and the capture only; a saved one the same but the
                  image. The network options change card N of --card, the first without it;
                  --add-card puts a NAT card after the others first, --remove-card takes one
                  away last, --network none takes the card away. A forward listens on
                  127.0.0.1 unless ADDR says otherwise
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
  network NAME    a machine's network cards: each one's mode, model, addresses, forwards and MAC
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
        /// Changes to the network cards, made to the ones the machine has when the command runs.
        network: CardEdits,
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
    Network(String),
    Drivers {
        download: bool,
    },
}

/// What `set` does to a machine's network cards: `UpdateMachine` takes all of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct CardEdits {
    /// `--card`: the card, from 1, the network options change; the first without it.
    card: Option<usize>,
    /// `--add-card`: a NAT card goes after the others, before the options apply.
    add: bool,
    /// `--remove-card`: this card, from 1, goes after the options applied.
    remove: Option<usize>,
    /// `--network`; `none` takes the card away.
    mode: Option<String>,
    nat_net: Option<String>,
    forwards: ForwardEdits,
    internal: Option<String>,
    tunnel: Option<(u16, String)>,
    mac: Option<String>,
    link: Option<bool>,
    capture: Option<bool>,
}

impl CardEdits {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Some option changes the card of `--card`.
    fn changes_a_card(&self) -> bool {
        Self { card: None, add: false, remove: None, ..self.clone() } != Self::default()
    }

    /// The machine's cards after the edits: a card added, the options on card `--card`, a card
    /// removed, in that order. An added card gets a MAC address no other card of machine `uuid`
    /// has.
    fn apply(&self, mut cards: Vec<NetworkInfo>, uuid: &str) -> Result<Vec<NetworkInfo>, String> {
        if self.add {
            let taken: Vec<String> = cards.iter().map(|card| card.mac.clone()).collect();
            cards.push(NetworkInfo {
                mode: Mode::Nat.as_str().to_owned(),
                link: true,
                mac: network::free_mac(uuid, cards.len(), &taken),
                ..NetworkInfo::default()
            });
        }
        let number = self.card.unwrap_or(1);
        let mut gone = self.remove;
        if self.changes_a_card() {
            let card = number
                .checked_sub(1)
                .and_then(|index| cards.get_mut(index))
                .ok_or_else(|| format!("the machine has no network card {number}"))?;
            match self.mode.as_deref() {
                Some("none") => gone = Some(number),
                Some(mode) => mode.clone_into(&mut card.mode),
                None => {}
            }
            if let Some(net) = &self.nat_net {
                net.clone_into(&mut card.nat_net);
            }
            card.forwards = self.forwards.apply(std::mem::take(&mut card.forwards));
            if let Some(name) = &self.internal {
                name.clone_into(&mut card.internal);
            }
            if let Some((port, remote)) = &self.tunnel {
                card.tunnel_port = *port;
                remote.clone_into(&mut card.tunnel_remote);
            }
            if let Some(mac) = &self.mac {
                mac.clone_into(&mut card.mac);
            }
            if let Some(link) = self.link {
                card.link = link;
            }
            if let Some(capture) = self.capture {
                card.capture = capture;
            }
        }
        if let Some(number) = gone {
            if number == 0 || number > cards.len() {
                return Err(format!("the machine has no network card {number}"));
            }
            cards.remove(number - 1);
        }
        Ok(cards)
    }
}

/// What `set` does to a card's port forwards: `UpdateMachine` takes the whole list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ForwardEdits {
    /// `--no-forwards`: none of the old ones stay.
    clear: bool,
    /// `--no-forward`: protocol and host port.
    remove: Vec<(String, u16)>,
    add: Vec<Forward>,
}

impl ForwardEdits {
    /// The machine's forwards after the edits; a new rule on a host port that has one replaces
    /// it.
    fn apply(&self, mut forwards: Vec<Forward>) -> Vec<Forward> {
        if self.clear {
            forwards.clear();
        }
        forwards.retain(|forward| {
            !self.remove.iter().any(|(protocol, port)| forward.protocol == *protocol && forward.host_port == *port)
                && !self.add.iter().any(|new| new.clashes(forward))
        });
        forwards.extend(self.add.iter().cloned());
        forwards
    }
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
    // `--help` after a command is a question, not a machine's name or an option's value.
    if args.iter().skip(1).any(|arg| arg == "-h" || arg == "--help") {
        return Ok(Command::Help);
    }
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
            if name.starts_with('-') {
                return Err(format!("create needs a name before its options, not '{name}'"));
            }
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
        "delete" | "start" | "stop" | "kill" | "pause" | "resume" | "save" | "discard" | "stats" | "guest"
        | "network" => {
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
                "network" => Command::Network(name),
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
    let (mut iso, mut changes, mut network) = (None, MachineChanges::default(), CardEdits::default());
    while let Some(option) = args.next() {
        match option.as_str() {
            "--link" | "--no-link" => {
                network.link = Some(option == "--link");
                continue;
            }
            "--add-card" => {
                network.add = true;
                continue;
            }
            "--hyperv" | "--no-hyperv" => {
                changes.hyperv = Some(option == "--hyperv");
                continue;
            }
            "--capture" | "--no-capture" => {
                network.capture = Some(option == "--capture");
                continue;
            }
            "--no-forwards" => {
                network.forwards.clear = true;
                continue;
            }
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
            "--clock" => changes.clock = Some(value),
            "--card" | "--remove-card" => {
                let number = value
                    .parse::<usize>()
                    .ok()
                    .filter(|number| *number > 0)
                    .ok_or_else(|| format!("{option} takes a card's number from 1, not '{value}'"))?;
                if option == "--card" {
                    network.card = Some(number);
                } else {
                    network.remove = Some(number);
                }
            }
            "--network" => {
                Mode::parse(&value).ok_or_else(|| format!("--network takes nat, internal, tunnel or none, not '{value}'"))?;
                network.mode = Some(value);
            }
            "--nat-net" => network.nat_net = Some(if value == "default" { String::new() } else { value }),
            "--forward" => network
                .forwards
                .add
                .push(Forward::parse(&value).ok_or_else(|| format!("'{value}' is not a forward: give [tcp|udp:][ADDR:]HOST:GUEST"))?),
            "--no-forward" => {
                let (protocol, port) = match value.split_once(':') {
                    Some((protocol @ ("tcp" | "udp"), port)) => (protocol, port),
                    _ => ("tcp", value.as_str()),
                };
                let port = port.parse().map_err(|_| format!("'{value}' is not a forwarded port: give [tcp|udp:]HOST"))?;
                network.forwards.remove.push((protocol.to_owned(), port));
            }
            "--internal" => network.internal = Some(value),
            "--tunnel" => {
                let (port, remote) = value
                    .split_once(':')
                    .and_then(|(port, remote)| Some((port.parse::<u16>().ok()?, network::parse_remote(remote)?)))
                    .ok_or_else(|| format!("'{value}' is not a tunnel: give PORT:HOST:PORT"))?;
                network.tunnel = Some((port, format!("{}:{}", remote.0, remote.1)));
            }
            "--mac" => network.mac = Some(if value == "auto" { String::new() } else { value }),
            other => return Err(format!("unknown option '{other}'")),
        }
    }
    if iso.is_some() && changes.iso.is_some() {
        return Err("--iso and --eject together".into());
    }
    if iso.is_none() && changes == MachineChanges::default() && network.is_empty() {
        return Err("set needs something to change".into());
    }
    Ok(Command::Set { name, iso, changes: Box::new(changes), network })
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
        Command::Set { name, iso, mut changes, network } => {
            if let Some(iso) = iso {
                // The daemon has a working directory of its own: it gets an absolute path.
                let iso = std::fs::canonicalize(&iso).map_err(|error| format!("{}: {error}", iso.display()))?;
                changes.iso = Some(iso.to_string_lossy().into_owned());
            }
            let uuid = uuid(&manager, &name).await?;
            if !network.is_empty() {
                let now = manager.machine_networks(&uuid).await.map_err(call)?;
                changes.networks = Some(network.apply(now, &uuid)?);
            }
            manager.update_machine(&uuid, *changes).await.map_err(call)?;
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
        Command::Network(name) => {
            let uuid = uuid(&manager, &name).await?;
            let cards = manager.machine_networks(&uuid).await.map_err(call)?;
            if cards.is_empty() {
                println!("no network");
            }
            for (index, info) in cards.iter().enumerate() {
                if index > 0 {
                    println!();
                }
                println!("card       {}", index + 1);
                println!("mode       {}", info.mode);
                println!("nic        {}", info.nic);
                match Mode::parse(&info.mode) {
                    Some(Mode::Nat) => {
                        println!("nat-net    {}", info.nat_net);
                        if let Some(guest) = network::guest_address(&info.nat_net) {
                            println!("guest      {guest}");
                        }
                        for forward in &info.forwards {
                            println!(
                                "forward    {} {}:{} -> {}",
                                forward.protocol, forward.host_addr, forward.host_port, forward.guest_port
                            );
                        }
                    }
                    Some(Mode::Internal) => println!("internal   {}", info.internal),
                    Some(Mode::Tunnel) => println!("tunnel     {} -> {}", info.tunnel_port, info.tunnel_remote),
                    Some(Mode::None) | None => {}
                }
                println!("mac        {}", info.mac);
                println!("link       {}", if info.link { "on" } else { "off" });
                if info.capture {
                    println!("capture    {}", info.capture_file);
                } else {
                    println!("capture    off");
                }
            }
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
    use super::{CardEdits, Command, ForwardEdits, parse};
    use qvirt_lib::network::NetworkInfo;
    use qvirt_lib::network::Forward;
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
                network: CardEdits::default(),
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
                network: CardEdits::default(),
            })
        );
        assert!(parse(words("set alpine")).is_err());
        assert!(parse(words("set alpine --iso a.iso --eject")).is_err());
    }

    #[test]
    fn set_takes_the_network() {
        let Ok(Command::Set { network, .. }) = parse(words(
            "set alpine --network nat --nat-net default --forward 2222:22 --forward udp:0.0.0.0:5353:53 \
             --no-forward 8080 --no-forward udp:69 --mac auto --no-link --capture",
        )) else {
            panic!("set did not parse");
        };
        assert_eq!(network.mode.as_deref(), Some("nat"));
        assert_eq!(network.nat_net.as_deref(), Some(""));
        assert_eq!(network.mac.as_deref(), Some(""));
        assert_eq!((network.link, network.capture), (Some(false), Some(true)));
        assert_eq!(network.forwards.remove, [("tcp".to_owned(), 8080), ("udp".to_owned(), 69)]);
        assert_eq!(network.forwards.add.len(), 2);

        let Ok(Command::Set { network, .. }) = parse(words("set lab --card 2 --network tunnel --tunnel 5000:peer.lan:5001")) else {
            panic!("set did not parse");
        };
        assert_eq!((network.card, network.tunnel), (Some(2), Some((5000, "peer.lan:5001".to_owned()))));
        assert!(parse(words("set lab --card 0 --no-link")).is_err());
        let Ok(Command::Set { network, .. }) = parse(words("set lab --add-card --remove-card 1")) else {
            panic!("set did not parse");
        };
        assert!(network.add && network.remove == Some(1));
        assert!(parse(words("set lab --network bridge")).is_err());
        assert!(parse(words("set lab --forward 2222")).is_err());
        assert!(parse(words("set lab --tunnel 5000")).is_err());
        assert_eq!(parse(words("network lab")), Ok(Command::Network("lab".into())));
        let Ok(Command::Set { changes, .. }) = parse(words("set w10 --clock localtime --no-hyperv")) else {
            panic!("set did not parse");
        };
        assert_eq!((changes.clock.as_deref(), changes.hyperv), (Some("localtime"), Some(false)));
    }

    #[test]
    fn card_edits_go_onto_the_cards_the_machine_has() {
        let uuid = "u";
        // The card left after the first went keeps the address of place 1.
        let nat = NetworkInfo { mode: "nat".into(), link: true, mac: qvirt_lib::network::default_mac_for(uuid, 1), ..NetworkInfo::default() };
        let now = vec![nat.clone()];
        // A card added is NAT with an address of its own; --card 2 then changes it; the first stays.
        let edits = CardEdits { add: true, card: Some(2), link: Some(false), ..CardEdits::default() };
        let after = edits.apply(now.clone(), uuid).unwrap();
        assert_eq!(after.len(), 2);
        assert_eq!((after[0].link, after[1].link, after[1].mode.as_str()), (true, false, "nat"));
        assert_eq!(after[1].mac, qvirt_lib::network::default_mac_for(uuid, 2));
        // --network none takes the card away; --remove-card a numbered one.
        let none = CardEdits { mode: Some("none".into()), ..CardEdits::default() };
        assert_eq!(none.apply(now.clone(), uuid).unwrap(), Vec::new());
        let removed = CardEdits { remove: Some(2), ..CardEdits::default() };
        assert!(removed.apply(now.clone(), uuid).is_err());
        let missing = CardEdits { card: Some(3), capture: Some(true), ..CardEdits::default() };
        assert!(missing.apply(now, uuid).is_err());
    }

    #[test]
    fn forward_edits_go_onto_the_list_the_machine_has() {
        let forward = |text| Forward::parse(text).unwrap();
        let now = vec![forward("2222:22"), forward("8080:80"), forward("udp:5353:53")];
        let edits = ForwardEdits {
            remove: vec![("tcp".to_owned(), 8080)],
            add: vec![forward("0.0.0.0:2222:2200"), forward("3389:3389")],
            ..ForwardEdits::default()
        };
        // The new rule on 2222 replaces the old one; 8080 goes; UDP 5353 stays.
        assert_eq!(
            edits.apply(now.clone()),
            [forward("udp:5353:53"), forward("0.0.0.0:2222:2200"), forward("3389:3389")]
        );
        let cleared = ForwardEdits { clear: true, ..ForwardEdits::default() };
        assert_eq!(cleared.apply(now), Vec::new());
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
        assert_eq!(parse(words("create --help")), Ok(Command::Help));
        assert_eq!(parse(words("set alpine --card 2 -h")), Ok(Command::Help));
        assert!(parse(words("create --os linux")).is_err());
        assert!(parse(words("create a --disk lots")).is_err());
        assert!(parse(words("create a --colour red")).is_err());
        assert!(parse(words("frobnicate")).is_err());
    }
}
