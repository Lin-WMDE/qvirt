// SPDX-License-Identifier: GPL-3.0-only

//! The daemon on the session bus. zbus and the display client need a Tokio runtime; GTK owns
//! the main thread, so the calls run on a runtime of their own threads and the window awaits
//! their results on its own loop.

use std::future::Future;
use std::sync::LazyLock;

use futures_util::StreamExt;
use futures_util::{future, stream};
use qvirt_lib::{ManagerProxy, describe};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("qvirt-bus")
        .enable_all()
        .build()
        .expect("a Tokio runtime for the bus")
});

/// Runs `future` on the bus runtime; the result can be awaited on the GTK loop.
pub async fn run<T, F>(future: F) -> T
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    match RUNTIME.spawn(future).await {
        Ok(value) => value,
        // reason: the runtime never cancels its tasks, and a panic aborts the process.
        Err(error) => panic!("a bus task ended: {error}"),
    }
}

/// A call to the daemon, its refusal in words for a person.
pub async fn call<T, F, Fut>(manager: &ManagerProxy<'static>, call: F) -> Result<T, String>
where
    F: FnOnce(ManagerProxy<'static>) -> Fut + Send + 'static,
    Fut: Future<Output = zbus::Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let manager = manager.clone();
    run(async move { call(manager).await.map_err(|error| describe(&error)) }).await
}

/// The daemon's proxy on a session bus connection; the bus starts the daemon on the first call.
pub async fn connect() -> Result<ManagerProxy<'static>, String> {
    run(async {
        let connection = zbus::Connection::session().await?;
        ManagerProxy::new(&connection).await
    })
    .await
    .map_err(|error| describe(&error))
}

/// What the daemon said changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `StateChanged` or `MachinesChanged`: the list is to be read again.
    Machines,
    /// `DriversChanged`: the virtio-win image's download moved on.
    Drivers,
    /// `FoldersChanged`: this machine lost a shared folder.
    Folders(String),
    /// `GuestFoldersChanged`: this machine's folders began or ended to be connected in its guest.
    GuestFolders(String),
    /// `SnapshotsChanged`: a snapshot of this machine came or went.
    Snapshots(String),
    /// `UsbChanged`: a USB device came or went, or stands differently with a machine.
    Usb,
    /// `ImportProgress`: the bytes an import of the settings file `path` has copied of `total`.
    Import { path: String, done: u64, total: u64 },
}

/// One message per `StateChanged`, `MachinesChanged`, `DriversChanged`, `FoldersChanged`,
/// `GuestFoldersChanged`, `SnapshotsChanged`, `UsbChanged` and `ImportProgress` of the daemon, on a
/// connection of its own. Nothing comes when the subscription failed; the failure goes to the log.
pub fn changes() -> mpsc::UnboundedReceiver<Change> {
    let (sender, receiver) = mpsc::unbounded_channel();
    RUNTIME.spawn(async move {
        let subscribed = async {
            let connection = zbus::Connection::session().await?;
            let manager = ManagerProxy::new(&connection).await?;
            let states = manager.receive_state_changed().await?;
            let sets = manager.receive_machines_changed().await?;
            let drivers = manager.receive_drivers_changed().await?;
            let folders = manager.receive_folders_changed().await?.filter_map(|signal| {
                let change = signal.args().ok().map(|args| Change::Folders((*args.uuid()).to_owned()));
                future::ready(change)
            });
            let guest_folders = manager.receive_guest_folders_changed().await?.filter_map(|signal| {
                let change = signal.args().ok().map(|args| Change::GuestFolders((*args.uuid()).to_owned()));
                future::ready(change)
            });
            let snapshots = manager.receive_snapshots_changed().await?.filter_map(|signal| {
                let change = signal.args().ok().map(|args| Change::Snapshots((*args.uuid()).to_owned()));
                future::ready(change)
            });
            let usb = manager.receive_usb_changed().await?.map(|_| Change::Usb);
            let imports = manager.receive_import_progress().await?.filter_map(|signal| {
                let change = signal.args().ok().map(|args| Change::Import { path: (*args.path()).to_owned(), done: *args.done(), total: *args.total() });
                future::ready(change)
            });
            let machines = stream::select(states.map(|_| Change::Machines), sets.map(|_| Change::Machines));
            let folders = stream::select(folders, guest_folders);
            let others = stream::select(drivers.map(|_| Change::Drivers), stream::select(folders, stream::select(stream::select(snapshots, usb), imports)));
            Ok::<_, zbus::Error>((connection, stream::select(machines, others)))
        };
        let (_connection, mut changes) = match subscribed.await {
            Ok(subscribed) => subscribed,
            Err(error) => {
                tracing::error!("no signals from the daemon: {error}");
                return;
            }
        };
        while let Some(change) = changes.next().await {
            if sender.send(change).is_err() {
                break;
            }
        }
    });
    receiver
}
