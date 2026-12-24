// SPDX-License-Identifier: GPL-3.0-only

//! Shared folders in a Windows guest, all of it by programs the guest agent runs there. The guest
//! tools bring the driver and `virtiofs.exe`, which serves one folder as one drive once `WinFsp` is
//! installed; each folder gets a service of its own that starts with Windows.
//!
//! A service is named [`SERVICE_PREFIX`] and the folder's name in hexadecimal: Windows takes
//! `Docs` and `docs` for one service and prints other scripts in a code page of its own, and the
//! name says whose service it is. Only services of such names are touched.
//!
//! Every program gets its arguments apart, without `cmd` where there is another way: `cmd` reads
//! quotes in its own manner. What a program says in the language of the guest is not read.

use std::future::Future;
use std::time::Duration;

use qvirt_lib::folder::Folder;
use qvirt_lib::windows::{FolderDrive, GuestFoldersState};

use crate::winfsp;

const SERVICE_PREFIX: &str = "QVirtFolder-";
/// The service of the guest tools, which runs `virtiofs.exe` for one folder on demand. It stays as
/// it is and tells where the program lies.
const TOOLS_SERVICE: &str = "VirtioFsSvc";
const SERVICES: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";
/// Where `virtiofs.exe` itself looks for `WinFsp`: its installer writes the 32-bit half.
const WINFSP_KEY: &str = r"HKLM\SOFTWARE\WinFsp";

/// `virtiofs.exe` ends when Windows goes down with fast startup, which is what its "Shut down"
/// does, and starts with Windows only after a full shutdown: the restart brings the drive back.
const RESTART_ACTIONS: &str = "restart/5000/restart/5000/restart/5000";
/// After this many seconds without a failure Windows counts them anew.
const FAILURES_RESET: &str = "86400";

/// How long a program that only looks or sets something gets.
const SHORT: Duration = Duration::from_secs(60);
/// How long the installer gets.
const INSTALL: Duration = Duration::from_mins(15);
/// How long the drives get to appear once their services started, and a service to stop; how often
/// they are looked at.
const APPEAR: Duration = Duration::from_secs(40);
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// `msiexec`: done, but Windows has to restart; the same, and the restart has begun.
const RESTART_NEEDED: [i64; 2] = [3010, 1641];
/// `msiexec`: another installation is under way.
const INSTALLER_BUSY: i64 = 1618;
/// `sc start`: the service runs already.
const ALREADY_RUNNING: i64 = 1056;
/// `sc stop`: the service does not run.
const NOT_RUNNING: i64 = 1062;
/// `sc create`, `sc delete`: the service goes away once whatever holds it lets go.
const MARKED_FOR_DELETE: i64 = 1072;

/// The states of a service, as `sc query` numbers them.
const STOPPED: u32 = 1;
const RUNNING: u32 = 4;

/// A program that ran in the guest: how it ended and what it printed.
pub struct Ran {
    pub code: i64,
    pub output: String,
}

/// The guest, by its agent.
pub trait Guest: Sync {
    /// Runs a program to its end.
    fn run(&self, program: &str, args: &[&str], patience: Duration) -> impl Future<Output = Result<Ran, String>> + Send;
    /// Writes a file.
    fn put(&self, path: &str, data: &[u8]) -> impl Future<Output = Result<(), String>> + Send;
}

/// A service of QVirt's in the guest.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Service {
    name: String,
    /// The folder it is for; `None` when the name says nothing.
    tag: Option<String>,
    /// The drive it gives; `None` for one left half made.
    drive: Option<char>,
}

fn service_name(tag: &str) -> String {
    tag.bytes().fold(SERVICE_PREFIX.to_owned(), |name, byte| format!("{name}{byte:02x}"))
}

/// The folder a service of QVirt's is for.
fn tag_of(service: &str) -> Option<String> {
    let digits = service.get(SERVICE_PREFIX.len()..)?;
    if digits.is_empty() || digits.len() % 2 != 0 || !digits.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..digits.len()).step_by(2).map(|at| u8::from_str_radix(&digits[at..at + 2], 16).ok()).collect();
    String::from_utf8(bytes?).ok()
}

fn is_ours(service: &str) -> bool {
    service.get(..SERVICE_PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(SERVICE_PREFIX))
}

/// The last parts of the keys `reg query` listed: its lines that are paths of the registry.
fn keys(printed: &str) -> impl Iterator<Item = &str> {
    printed.lines().map(str::trim_end).filter(|line| line.starts_with("HKEY_")).filter_map(|line| line.rsplit('\\').next())
}

/// The value `name` as `reg query /v` prints it: the name, the type and the data, apart by spaces.
fn value<'a>(printed: &'a str, name: &str) -> Option<&'a str> {
    printed.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(name)?.trim_start();
        let (kind, data) = rest.split_once(char::is_whitespace)?;
        kind.starts_with("REG_").then(|| data.trim())
    })
}

/// The program of a service's command line.
fn program_of(command: &str) -> Option<&str> {
    let path = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?.0,
        None => command.get(..command.to_ascii_lowercase().find(".exe")? + ".exe".len())?,
    };
    // A path in letters the guest's code page lacks came as something else.
    (path.contains('\\') && !path.contains(['?', '\u{fffd}'])).then_some(path)
}

/// The drive a service of QVirt's gives, from its command line.
fn drive_of(command: &str) -> Option<char> {
    let mut point = command.rsplit_once(" -m ")?.1.split_whitespace().next()?.chars();
    let letter = point.next()?;
    (letter.is_ascii_alphabetic() && point.eq(":".chars())).then(|| letter.to_ascii_uppercase())
}

/// The command line of the service of the folder `tag`. The guest tools name the file system NTFS
/// for their own service too: under any other name Windows does not start a program from the drive
/// that asks for the administrator's rights, an installer say.
fn command_line(program: &str, tag: &str, drive: char) -> String {
    format!("\"{program}\" -t {tag} -F NTFS -m {drive}:")
}

/// The letters of `fsutil fsinfo drives`, which prints the drives as `C:\` after a word.
fn letters(printed: &str) -> Vec<char> {
    let bytes = printed.as_bytes();
    bytes.windows(3).filter(|at| at[0].is_ascii_alphabetic() && &at[1..] == b":\\").map(|at| char::from(at[0].to_ascii_uppercase())).collect()
}

/// The first letter from `Z` down that nobody has. `A` to `C` are Windows's own.
fn free_letter(taken: &[char]) -> Option<char> {
    ('D'..='Z').rev().find(|letter| !taken.contains(letter))
}

/// The state in what `sc query` prints, [`STOPPED`] and so on. The words are the guest's; the lines
/// are not: the type, the state, the codes, each a number after a colon.
fn state_of(printed: &str) -> Option<u32> {
    printed.lines().filter_map(|line| line.split_once(':')?.1.split_whitespace().next()?.parse().ok()).nth(1)
}

/// The program of the guest tools that serves a folder; `None` for a guest without it.
async fn tools(guest: &impl Guest) -> Result<Option<String>, String> {
    let ran = guest.run("reg.exe", &["query", &format!("{SERVICES}\\{TOOLS_SERVICE}"), "/v", "ImagePath"], SHORT).await?;
    if ran.code != 0 {
        return Ok(None);
    }
    match value(&ran.output, "ImagePath").and_then(program_of) {
        Some(program) => Ok(Some(program.to_owned())),
        None => Err(format!("cannot tell where the guest tools' {TOOLS_SERVICE} lies: {}", crate::qga::printable(&ran.output, 200))),
    }
}

/// The services of QVirt's in the guest.
async fn services(guest: &impl Guest) -> Result<Vec<Service>, String> {
    let ran = guest.run("reg.exe", &["query", SERVICES], SHORT).await?;
    if ran.code != 0 {
        return Err(format!("Windows did not list its services: reg ended with code {}", ran.code));
    }
    let mut services = Vec::new();
    for name in keys(&ran.output).filter(|name| is_ours(name)) {
        let ran = guest.run("reg.exe", &["query", &format!("{SERVICES}\\{name}"), "/v", "ImagePath"], SHORT).await?;
        let drive = value(&ran.output, "ImagePath").and_then(drive_of);
        services.push(Service { name: name.to_owned(), tag: tag_of(name), drive });
    }
    Ok(services)
}

/// The letters of the drives the guest has now.
async fn drives(guest: &impl Guest) -> Result<Vec<char>, String> {
    let ran = guest.run("fsutil.exe", &["fsinfo", "drives"], SHORT).await?;
    let letters = letters(&ran.output);
    if letters.is_empty() { Err(format!("Windows did not list its drives: fsutil ended with code {}", ran.code)) } else { Ok(letters) }
}

/// The letters the users who are logged in keep for drives of the network: such a drive hides a
/// folder of the same letter from its user, and only that user sees it.
async fn network_letters(guest: &impl Guest) -> Result<Vec<char>, String> {
    let users = guest.run("reg.exe", &["query", "HKU"], SHORT).await?;
    let mut letters = Vec::new();
    // People's accounts: local ones and of a domain, and of Microsoft's cloud.
    for user in keys(&users.output).filter(|user| (user.starts_with("S-1-5-21-") || user.starts_with("S-1-12-1-")) && !user.ends_with("_Classes")) {
        let ran = guest.run("reg.exe", &["query", &format!("HKU\\{user}\\Network")], SHORT).await?;
        letters.extend(keys(&ran.output).filter(|key| key.len() == 1).flat_map(str::chars).map(|letter| letter.to_ascii_uppercase()));
    }
    Ok(letters)
}

/// The state of a service; `None` for one that is not there.
async fn state(guest: &impl Guest, service: &str) -> Result<Option<u32>, String> {
    let ran = guest.run("sc.exe", &["query", service], SHORT).await?;
    Ok(if ran.code == 0 { state_of(&ran.output) } else { None })
}

/// How the folders stand in a Windows guest whose agent answers.
///
/// # Errors
///
/// The agent stopped answering, or Windows did not say.
pub async fn look(guest: &impl Guest, folders: &[Folder]) -> Result<(GuestFoldersState, Vec<FolderDrive>), String> {
    if tools(guest).await?.is_none() {
        return Ok((GuestFoldersState::NoTools, Vec::new()));
    }
    let services = services(guest).await?;
    let there = drives(guest).await?;
    let mut infos = Vec::new();
    for folder in folders {
        let service = services.iter().find(|service| service.tag.as_deref() == Some(folder.tag.as_str()));
        let drive = service.and_then(|service| service.drive);
        let connected = match (service, drive) {
            (Some(service), Some(drive)) if there.contains(&drive) => state(guest, &service.name).await? == Some(RUNNING),
            _ => false,
        };
        infos.push(FolderDrive { tag: folder.tag.clone(), drive: drive.map_or_else(String::new, |drive| format!("{drive}:")), connected });
    }
    let done = infos.iter().all(|info| info.connected) && !services.iter().any(|service| is_left(service, folders));
    Ok((if done { GuestFoldersState::Connected } else { GuestFoldersState::Unconnected }, infos))
}

/// Whether a service of QVirt's is for no folder of the machine.
fn is_left(service: &Service, folders: &[Folder]) -> bool {
    !folders.iter().any(|folder| service.tag.as_deref() == Some(folder.tag.as_str()))
}

/// Gives every folder of the machine a drive in a Windows guest whose agent answers: installs
/// `WinFsp`, which `installer` gives, unless the guest has it, takes away the services of folders
/// the machine no longer has and makes or mends those of the ones it has. A folder whose service
/// runs keeps its letter; another gets a free one if its own is taken meanwhile. Done over, it
/// goes on where it was broken off. Returns how the folders stand then.
///
/// # Errors
///
/// The guest has no guest tools, a step failed in it, or a drive did not appear.
pub async fn connect<I>(guest: &impl Guest, folders: &[Folder], installer: I) -> Result<(GuestFoldersState, Vec<FolderDrive>), String>
where
    I: Future<Output = Result<Vec<u8>, String>> + Send,
{
    let program = tools(guest).await?.ok_or("Windows has no guest tools with virtiofs: install them from the drivers drive")?;
    let restart = !folders.is_empty() && install(guest, &program, installer).await?;
    let services = services(guest).await?;
    for service in services.iter().filter(|service| is_left(service, folders)) {
        remove(guest, &service.name).await?;
    }
    let there = drives(guest).await?;
    // A letter of a service is its own though its drive is not there now; that of a folder taken
    // away just now is not given to another at once: its drive may still be going.
    let mut taken = [there.as_slice(), &network_letters(guest).await?].concat();
    taken.extend(services.iter().filter_map(|service| service.drive));
    for folder in folders {
        let service = services.iter().find(|service| service.tag.as_deref() == Some(folder.tag.as_str()));
        let name = service.map_or_else(|| service_name(&folder.tag), |service| service.name.clone());
        let own = service.and_then(|service| service.drive);
        let now = if service.is_some() { state(guest, &name).await? } else { None };
        let held = own.is_some_and(|drive| there.contains(&drive));
        // A service that gives its drive is only set right for its next start; one that runs without
        // it, for a folder that was not there or a letter that has changed since, begins anew.
        let serves = now == Some(RUNNING) && held;
        let drive = match own {
            Some(drive) if serves || !held => drive,
            _ => free_letter(&taken).ok_or("Windows has no free drive letter")?,
        };
        taken.push(drive);
        if !serves && now.is_some_and(|now| now != STOPPED) {
            stop(guest, &name, &folder.tag).await?;
        }
        set(guest, &name, service.is_some(), &program, &folder.tag, drive).await?;
        if !serves {
            start(guest, &name, &folder.tag).await?;
        }
    }
    let deadline = tokio::time::Instant::now() + APPEAR;
    loop {
        let (state, infos) = look(guest, folders).await?;
        if state == GuestFoldersState::Connected {
            return Ok((state, infos));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(match infos.iter().find(|info| !info.connected) {
                Some(_) if restart => "WinFsp is installed and wants a restart of Windows: restart it, and the folders appear".to_owned(),
                Some(missing) => format!(
                    "the folder {} did not become a drive in Windows: the Application log of Windows's Event Viewer says why, the service is {}",
                    missing.tag,
                    service_name(&missing.tag)
                ),
                None => "Windows is still deleting the service of a folder the machine no longer has: restart Windows".to_owned(),
            });
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// Installs `WinFsp` unless the guest has it, and whether Windows is to be restarted for it. The
/// installer goes beside the program of the guest tools, where only administrators write: `SYSTEM`
/// runs it, and in a directory open to everyone another user could change it first.
async fn install(guest: &impl Guest, program: &str, installer: impl Future<Output = Result<Vec<u8>, String>> + Send) -> Result<bool, String> {
    let there = guest.run("reg.exe", &["query", WINFSP_KEY, "/v", "InstallDir", "/reg:32"], SHORT).await?.code == 0;
    let directory = program.rsplit_once('\\').map_or(program, |(directory, _)| directory);
    let path = format!("{directory}\\{}", winfsp::FILE);
    if there {
        // One that was broken off left it there.
        discard(guest, &path).await;
        return Ok(false);
    }
    let data = installer.await?;
    let outcome = match guest.put(&path, &data).await {
        Ok(()) => guest.run("msiexec.exe", &["/i", &path, "/qn", "/norestart"], INSTALL).await,
        Err(error) => Err(error),
    };
    discard(guest, &path).await;
    match outcome?.code {
        0 => Ok(false),
        code if RESTART_NEEDED.contains(&code) => Ok(true),
        INSTALLER_BUSY => Err("Windows is installing another program: try again once it is done".to_owned()),
        code => Err(format!("WinFsp did not install in Windows: msiexec ended with code {code}")),
    }
}

/// Deletes the installer. Windows deletes by a command of `cmd` and has no program for it; `cmd`
/// takes one quoted path as it is. That there is no such file is no failure to it.
async fn discard(guest: &impl Guest, path: &str) {
    match guest.run("cmd.exe", &["/d", "/c", "del", "/f", "/q", path], SHORT).await {
        Ok(ran) if ran.code == 0 => {}
        Ok(ran) => tracing::warn!("{path} stays in the guest: del ended with code {}", ran.code),
        Err(error) => tracing::warn!("{path} stays in the guest: {error}"),
    }
}

/// Makes the service of a folder, or sets one that is there to what it is to be, half made or not.
async fn set(guest: &impl Guest, name: &str, exists: bool, program: &str, tag: &str, drive: char) -> Result<(), String> {
    let command = command_line(program, tag, drive);
    // The name people see must be another one for every service too, and the letter is.
    let shown = format!("QVirt shared folder {tag} ({drive}:)");
    let verb = if exists { "config" } else { "create" };
    let ran = guest.run("sc.exe", &[verb, name, "binPath=", &command, "start=", "auto", "DisplayName=", &shown], SHORT).await?;
    match ran.code {
        0 => {}
        MARKED_FOR_DELETE => return Err(format!("Windows is still deleting the service {name}: restart Windows and try again")),
        code => return Err(format!("Windows did not make the service of the folder {tag}: sc {verb} ended with code {code}")),
    }
    let ran = guest.run("sc.exe", &["failure", name, "reset=", FAILURES_RESET, "actions=", RESTART_ACTIONS], SHORT).await?;
    if ran.code == 0 { Ok(()) } else { Err(format!("Windows did not set what the service of the folder {tag} does after a failure: sc failure ended with code {}", ran.code)) }
}

async fn start(guest: &impl Guest, name: &str, tag: &str) -> Result<(), String> {
    match guest.run("sc.exe", &["start", name], SHORT).await?.code {
        0 | ALREADY_RUNNING => Ok(()),
        code => Err(format!("the service of the folder {tag} did not start in Windows: sc start ended with code {code}")),
    }
}

/// Stops a service and waits for it to end. One that is only starting takes no such order yet.
async fn stop(guest: &impl Guest, name: &str, tag: &str) -> Result<(), String> {
    let deadline = tokio::time::Instant::now() + APPEAR;
    loop {
        match state(guest, name).await? {
            None | Some(STOPPED) => return Ok(()),
            Some(RUNNING) => {
                guest.run("sc.exe", &["stop", name], SHORT).await?;
            }
            Some(_) => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the service of the folder {tag} does not stop in Windows"));
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// Stops and deletes the service of a folder the machine no longer has.
async fn remove(guest: &impl Guest, name: &str) -> Result<(), String> {
    match guest.run("sc.exe", &["stop", name], SHORT).await?.code {
        0 | NOT_RUNNING => {}
        code => tracing::warn!("{name} did not stop in the guest: sc stop ended with code {code}"),
    }
    match guest.run("sc.exe", &["delete", name], SHORT).await?.code {
        // Gone, or going once the program ends.
        0 | MARKED_FOR_DELETE => Ok(()),
        code => Err(format!("Windows did not delete the service {name}: sc delete ended with code {code}")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::future::{Future, ready};
    use std::sync::Mutex;
    use std::time::Duration;

    use qvirt_lib::folder::Folder;
    use qvirt_lib::windows::GuestFoldersState;

    use super::{Guest, Ran, connect, drive_of, free_letter, is_ours, keys, letters, look, program_of, service_name, state_of, tag_of, value};

    const PROGRAM: &str = r"C:\Program Files\Virtio-Win\VioFS\virtiofs.exe";

    #[test]
    fn a_service_s_name_holds_the_folder_s() {
        assert_eq!(service_name("docs"), "QVirtFolder-646f6373");
        for tag in ["docs", "Docs", "Документи", "памʼять", "2026_old.v1-b", &"x".repeat(36)] {
            let name = service_name(tag);
            assert!(name.is_ascii() && is_ours(&name) && is_ours(&name.to_ascii_lowercase()), "{name}");
            assert_eq!(tag_of(&name).as_deref(), Some(tag));
            assert_eq!(tag_of(&name.to_ascii_uppercase()).as_deref(), Some(tag));
        }
        // Windows takes names that differ in case for one.
        assert!(!service_name("Docs").eq_ignore_ascii_case(&service_name("docs")));
        assert!(!is_ours("VirtioFsSvc") && !is_ours("QVirt") && !is_ours("Служба-яка-довга"));
        for odd in ["QVirtFolder-", "QVirtFolder-6", "QVirtFolder-zz", "QVirtFolder-ff", "QVirtFolder-ж"] {
            assert!(is_ours(odd) && tag_of(odd).is_none(), "{odd}");
        }
    }

    #[test]
    fn the_registry_s_answers_are_read() {
        let printed = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\VirtioFsSvc\r\n    \
                       ImagePath    REG_EXPAND_SZ    \"C:\\Program Files\\Virtio-Win\\VioFS\\virtiofs.exe\"\r\n\r\n";
        assert_eq!(value(printed, "ImagePath").and_then(program_of), Some(PROGRAM));
        assert_eq!(value(printed, "Start"), None);
        assert_eq!(keys(printed).collect::<Vec<_>>(), ["VirtioFsSvc"]);
        assert_eq!(program_of(r"C:\tools\virtiofs.EXE -t a"), Some(r"C:\tools\virtiofs.EXE"));
        assert_eq!(program_of("\"C:\\????\\virtiofs.exe\""), None);
        assert_eq!(program_of("virtiofs"), None);
        assert_eq!(drive_of(&super::command_line(PROGRAM, "docs", 'Z')), Some('Z'));
        // What a folder is called does not pass for its drive.
        assert_eq!(drive_of(&super::command_line(PROGRAM, "-m", 'y')), Some('Y'));
        assert_eq!(drive_of("\"virtiofs.exe\" -t docs -m Z: -F NTFS"), Some('Z'));
        assert_eq!(drive_of("\"virtiofs.exe\" -t docs"), None);
        assert_eq!(drive_of("\"virtiofs.exe\" -t docs -m *"), None);
    }

    #[test]
    fn the_guest_s_language_does_not_matter() {
        assert_eq!(letters("\r\nDrives: C:\\ D:\\ Z:\\ \r\n"), ['C', 'D', 'Z']);
        assert_eq!(letters("\u{fffd}\u{fffd}: C:\\\0D:\\\0"), ['C', 'D']);
        let query = |state: &str| format!("\r\nSERVICE_NAME: QVirtFolder-646f6373 \r\n        TIPO               : 10  WIN32_OWN_PROCESS  \r\n        ESTADO             : {state} \r\n                                (STOPPABLE)\r\n        WIN32_EXIT_CODE    : 0  (0x0)\r\n");
        assert_eq!(state_of(&query("4  RUNNING")), Some(super::RUNNING));
        assert_eq!(state_of(&query("1  STOPPED")), Some(super::STOPPED));
        assert_eq!(state_of(""), None);
        assert_eq!(free_letter(&['Z', 'X']), Some('Y'));
        assert_eq!(free_letter(&('A'..='Z').collect::<Vec<_>>()), None);
    }

    fn lines(lines: impl Iterator<Item = String>) -> String {
        lines.collect::<Vec<_>>().join("\r\n")
    }

    /// A Windows guest of a few programs.
    #[derive(Default)]
    struct Windows {
        no_tools: bool,
        /// How `msiexec` ends.
        msiexec: i64,
        /// Services start and end at once.
        idle: bool,
        /// Drives of others.
        others: Vec<char>,
        /// The letters the user keeps for the network.
        network: Vec<char>,
        /// The step that breaks the connection to the agent, once.
        breaks: Mutex<Option<&'static str>>,
        held: Mutex<Held>,
    }

    /// A service: its command line, the one it runs with if it does, and whether it is restarted
    /// after a failure.
    #[derive(Clone, Default)]
    struct Kept {
        command: String,
        runs: Option<String>,
        restarts: bool,
    }

    #[derive(Default)]
    struct Held {
        winfsp: bool,
        files: Vec<String>,
        services: BTreeMap<String, Kept>,
        done: Vec<String>,
    }

    impl Windows {
        fn drives(&self) -> Vec<char> {
            let held = self.held.lock().unwrap();
            self.others.iter().copied().chain(held.services.values().filter_map(|service| drive_of(service.runs.as_ref()?))).collect()
        }

        fn service(&self, tag: &str) -> Kept {
            self.held.lock().unwrap().services[&service_name(tag)].clone()
        }

        fn did(&self, step: &str) -> usize {
            self.held.lock().unwrap().done.iter().filter(|done| done.starts_with(step)).count()
        }
    }

    impl Guest for Windows {
        fn run(&self, program: &str, args: &[&str], _patience: Duration) -> impl Future<Output = Result<Ran, String>> + Send {
            ready(self.answer(program, args))
        }

        fn put(&self, path: &str, _data: &[u8]) -> impl Future<Output = Result<(), String>> + Send {
            self.held.lock().unwrap().files.push(path.to_owned());
            ready(Ok(()))
        }
    }

    impl Windows {
        /// What the program prints and does.
        fn answer(&self, program: &str, args: &[&str]) -> Result<Ran, String> {
            let line = format!("{program} {}", args.join(" "));
            let broken = self.breaks.lock().unwrap().take_if(|step| line.starts_with(*step)).is_some();
            if broken {
                return Err("the guest agent does not answer".into());
            }
            let ran = |code: i64, output: &str| Ok(Ran { code, output: output.to_owned() });
            let drives = self.drives();
            let mut held = self.held.lock().unwrap();
            held.done.push(line);
            match (program, args) {
                ("reg.exe", ["query", key, "/v", "ImagePath"]) if key.ends_with("\\VirtioFsSvc") => {
                    if self.no_tools { ran(1, "") } else { ran(0, &format!("{key}\r\n    ImagePath    REG_EXPAND_SZ    \"{PROGRAM}\"\r\n")) }
                }
                ("reg.exe", ["query", key, "/v", "ImagePath"]) => {
                    let name = key.rsplit('\\').next().unwrap();
                    ran(0, &format!("{key}\r\n    ImagePath    REG_EXPAND_SZ    {}\r\n", held.services[name].command))
                }
                ("reg.exe", ["query", super::WINFSP_KEY, ..]) => ran(i64::from(!held.winfsp), ""),
                ("reg.exe", ["query", super::SERVICES]) => {
                    let list = held.services.keys().map(String::as_str).chain(["VirtioFsSvc", "WinFsp.Launcher"]);
                    ran(0, &lines(list.map(|name| format!("HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\{name}"))))
                }
                ("reg.exe", ["query", "HKU"]) => ran(0, "HKEY_USERS\\.DEFAULT\r\nHKEY_USERS\\S-1-5-21-1-2-3-1001\r\nHKEY_USERS\\S-1-5-21-1-2-3-1001_Classes\r\nHKEY_USERS\\S-1-5-18\r\n"),
                ("reg.exe", ["query", key]) => {
                    assert_eq!(*key, "HKU\\S-1-5-21-1-2-3-1001\\Network");
                    ran(i64::from(self.network.is_empty()), &lines(self.network.iter().map(|letter| format!("HKEY_USERS\\S-1-5-21-1-2-3-1001\\Network\\{letter}"))))
                }
                ("fsutil.exe", _) => ran(0, &format!("\r\nDrives: {}\r\n", drives.iter().map(|letter| format!("{letter}:\\")).collect::<Vec<_>>().join(" "))),
                ("msiexec.exe", ["/i", path, "/qn", "/norestart"]) => {
                    assert!(held.files.iter().any(|file| file == path));
                    held.winfsp = self.msiexec == 0 || super::RESTART_NEEDED.contains(&self.msiexec);
                    ran(self.msiexec, "")
                }
                ("cmd.exe", ["/d", "/c", "del", "/f", "/q", path]) => {
                    held.files.retain(|file| file != path);
                    ran(0, "")
                }
                ("sc.exe", ["query", name]) => match held.services.get(*name) {
                    Some(service) => ran(0, &format!("SERVICE_NAME: {name}\r\n TYPE : 10 X\r\n STATE : {} X\r\n", if service.runs.is_some() { 4 } else { 1 })),
                    None => ran(1060, ""),
                },
                ("sc.exe", ["create", name, "binPath=", command, "start=", "auto", "DisplayName=", _]) => {
                    assert!(!held.services.contains_key(*name));
                    held.services.insert((*name).to_owned(), Kept { command: (*command).to_owned(), ..Kept::default() });
                    ran(0, "")
                }
                ("sc.exe", ["config", name, "binPath=", command, "start=", "auto", "DisplayName=", _]) => {
                    held.services.get_mut(*name).unwrap().command = (*command).to_owned();
                    ran(0, "")
                }
                ("sc.exe", ["failure", name, ..]) => {
                    held.services.get_mut(*name).unwrap().restarts = true;
                    ran(0, "")
                }
                ("sc.exe", ["start", name]) => {
                    assert!(held.winfsp);
                    let service = held.services.get_mut(*name).unwrap();
                    service.runs = (!self.idle).then(|| service.command.clone());
                    ran(0, "")
                }
                ("sc.exe", ["stop", name]) => {
                    let ran_before = held.services.get_mut(*name).unwrap().runs.take();
                    ran(if ran_before.is_some() { 0 } else { super::NOT_RUNNING }, "")
                }
                ("sc.exe", ["delete", name]) => {
                    held.services.remove(*name).unwrap();
                    ran(0, "")
                }
                _ => panic!("no such program: {program} {args:?}"),
            }
        }
    }

    fn folders(tags: &[&str]) -> Vec<Folder> {
        tags.iter().map(|tag| Folder { path: format!("/srv/{tag}").into(), tag: (*tag).to_owned(), read_only: false }).collect()
    }

    fn installer() -> impl Future<Output = Result<Vec<u8>, String>> + Send {
        ready(Ok(b"msi".to_vec()))
    }

    fn pc() -> Windows {
        Windows { others: vec!['C', 'D'], ..Windows::default() }
    }

    #[tokio::test]
    async fn every_folder_becomes_a_drive() {
        let guest = Windows { network: vec!['Y'], ..pc() };
        let folders = folders(&["docs", "Docs", "Документи"]);
        assert_eq!(look(&guest, &folders).await.unwrap().0, GuestFoldersState::Unconnected);
        let (state, drives) = connect(&guest, &folders, installer()).await.unwrap();
        assert_eq!(state, GuestFoldersState::Connected);
        let drives: Vec<(&str, &str, bool)> = drives.iter().map(|info| (info.tag.as_str(), info.drive.as_str(), info.connected)).collect();
        // The user's own Y: is passed over.
        assert_eq!(drives, [("docs", "Z:", true), ("Docs", "X:", true), ("Документи", "W:", true)]);
        let service = guest.service("Документи");
        assert_eq!(service.command, format!("\"{PROGRAM}\" -t Документи -F NTFS -m W:"));
        assert!(service.runs.is_some() && service.restarts);
        // The installer lay where only administrators write, and is gone.
        assert_eq!(guest.did(r"msiexec.exe /i C:\Program Files\Virtio-Win\VioFS\winfsp-"), 1);
        assert_eq!(guest.held.lock().unwrap().files, Vec::<String>::new());
        // Once more changes nothing.
        let again = connect(&guest, &folders, async { Err("not asked for".to_owned()) }).await.unwrap();
        assert_eq!((again.0, again.1[2].drive.as_str()), (GuestFoldersState::Connected, "W:"));
        assert_eq!((guest.did("sc.exe create"), guest.did("sc.exe start"), guest.did("msiexec.exe")), (3, 3, 1));
    }

    #[tokio::test]
    async fn a_change_of_the_folders_leaves_the_others_their_letters() {
        let guest = pc();
        connect(&guest, &folders(&["docs", "music"]), installer()).await.unwrap();
        let now = folders(&["music", "photos"]);
        assert_eq!(look(&guest, &now).await.unwrap().0, GuestFoldersState::Unconnected);
        let (state, drives) = connect(&guest, &now, installer()).await.unwrap();
        assert_eq!((state, drives[0].drive.as_str()), (GuestFoldersState::Connected, "Y:"));
        assert!(drives[1].connected && !guest.held.lock().unwrap().services.contains_key(&service_name("docs")));
        // A service left behind is work to do, though every folder is there.
        assert_eq!(look(&guest, &now[..1]).await.unwrap().0, GuestFoldersState::Unconnected);
        // Of a machine without folders nothing stays.
        assert_eq!(connect(&guest, &[], installer()).await.unwrap().0, GuestFoldersState::Connected);
        assert!(guest.held.lock().unwrap().services.is_empty());
    }

    #[tokio::test]
    async fn a_folder_whose_letter_was_taken_gets_another() {
        let mut guest = pc();
        let docs = folders(&["docs"]);
        connect(&guest, &docs, installer()).await.unwrap();
        // Windows was off, and a stick took Z: before the service came.
        guest.held.lock().unwrap().services.values_mut().for_each(|service| service.runs = None);
        guest.others.push('Z');
        let (state, drives) = look(&guest, &docs).await.unwrap();
        assert_eq!((state, drives[0].connected), (GuestFoldersState::Unconnected, false));
        assert_eq!(connect(&guest, &docs, installer()).await.unwrap().1[0].drive, "Y:");
    }

    #[tokio::test]
    async fn a_service_that_runs_without_its_drive_begins_anew() {
        let guest = pc();
        let docs = folders(&["docs"]);
        connect(&guest, &docs, installer()).await.unwrap();
        // It gives no drive that can be told, or runs with another letter than it is set to.
        for (command, runs, drive) in [("\"virtiofs.exe\" -t docs", "\"virtiofs.exe\" -t docs", "Z:"), ("\"virtiofs.exe\" -t docs -m W:", "\"virtiofs.exe\" -t docs -m Q:", "W:")] {
            guest.held.lock().unwrap().services.values_mut().for_each(|service| *service = Kept { command: command.into(), runs: Some(runs.into()), restarts: true });
            assert_eq!(look(&guest, &docs).await.unwrap().0, GuestFoldersState::Unconnected);
            let (state, drives) = connect(&guest, &docs, installer()).await.unwrap();
            assert_eq!((state, drives[0].drive.as_str()), (GuestFoldersState::Connected, drive));
        }
        assert_eq!(guest.did("sc.exe stop"), 2);
    }

    #[tokio::test]
    async fn broken_off_anywhere_it_goes_on_when_done_over() {
        for step in ["msiexec.exe", "cmd.exe", "sc.exe create", "sc.exe failure", "sc.exe start", "sc.exe query"] {
            let guest = Windows { breaks: Mutex::new(Some(step)), ..pc() };
            let folders = folders(&["docs", "music"]);
            let first = connect(&guest, &folders, installer()).await;
            assert_eq!(first.is_err(), step != "cmd.exe", "{step}");
            let (state, drives) = connect(&guest, &folders, installer()).await.unwrap();
            assert_eq!(state, GuestFoldersState::Connected, "{step}");
            assert_eq!((drives[0].drive.as_str(), drives[1].drive.as_str()), ("Z:", "Y:"), "{step}");
            assert!(guest.service("docs").restarts && guest.service("music").restarts, "{step}");
            assert_eq!(guest.held.lock().unwrap().files, Vec::<String>::new(), "{step}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_windows_refuses_is_told() {
        let docs = folders(&["docs"]);
        let bare = Windows { no_tools: true, ..pc() };
        assert_eq!(look(&bare, &docs).await.unwrap().0, GuestFoldersState::NoTools);
        assert!(connect(&bare, &docs, installer()).await.unwrap_err().contains("guest tools"));
        let busy = Windows { msiexec: super::INSTALLER_BUSY, ..pc() };
        assert!(connect(&busy, &docs, installer()).await.unwrap_err().contains("another program"));
        let bad = Windows { msiexec: 1603, ..pc() };
        assert!(connect(&bad, &docs, installer()).await.unwrap_err().contains("1603"));
        assert!(bad.held.lock().unwrap().files.is_empty(), "the installer goes after a failure too");
        let restart = Windows { msiexec: 3010, ..pc() };
        assert_eq!(connect(&restart, &docs, installer()).await.unwrap().0, GuestFoldersState::Connected);
        // Nothing starts before the restart it asks for.
        let restart = Windows { msiexec: 3010, idle: true, ..pc() };
        assert!(connect(&restart, &docs, installer()).await.unwrap_err().contains("restart of Windows"));
    }
}
