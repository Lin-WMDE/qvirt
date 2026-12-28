// SPDX-License-Identifier: GPL-3.0-only

//! The daemon on the user's session bus: one connection for every page of the session, and what
//! the daemon says changed, for each page that listens.

use futures_util::{Stream, StreamExt, stream};
use qvirt_lib::ManagerProxy;
use tokio::sync::broadcast;

/// What the daemon said changed. A page reads anew what of it it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `StateChanged` or `MachinesChanged`: the list is to be read again.
    Machines,
    /// `DriversChanged`: the virtio-win image's download moved on.
    Drivers,
    /// `FoldersChanged`: this machine lost a shared folder.
    Folders(String),
    /// `GuestFoldersChanged`: the folders of this machine began to be connected in Windows, or ended.
    GuestFolders(String),
    /// `SnapshotsChanged`: a snapshot of this machine came or went.
    Snapshots(String),
    /// `ImportProgress`: so many bytes of the machine of this file, of so many.
    Import(String, u64, u64),
    /// `UsbChanged`: a USB device came or went, or how one stands with a machine changed.
    Usb,
    /// Another daemon took the name: it may be of another build.
    Daemon,
}

pub struct Daemon {
    pub manager: ManagerProxy<'static>,
    changes: broadcast::Sender<Change>,
}

impl Daemon {
    /// Connects to the session bus; the bus starts the daemon on the first call.
    pub async fn connect() -> zbus::Result<Self> {
        let connection = zbus::Connection::session().await?;
        let manager = ManagerProxy::new(&connection).await?;
        let mut signals = Box::pin(signals(&manager).await?);
        let (changes, _) = broadcast::channel(256);
        let sender = changes.clone();
        tokio::spawn(async move {
            while let Some(change) = signals.next().await {
                // Nobody listens while no page is open.
                let _ = sender.send(change);
            }
        });
        Ok(Self { manager, changes })
    }

    pub fn changes(&self) -> broadcast::Receiver<Change> {
        self.changes.subscribe()
    }
}

async fn signals(manager: &ManagerProxy<'static>) -> zbus::Result<impl Stream<Item = Change> + Send + 'static> {
    let states = manager.receive_state_changed().await?.map(|_| Change::Machines);
    let sets = manager.receive_machines_changed().await?.map(|_| Change::Machines);
    let drivers = manager.receive_drivers_changed().await?.map(|_| Change::Drivers);
    let folders = manager
        .receive_folders_changed()
        .await?
        .filter_map(|signal| std::future::ready(signal.args().ok().map(|args| Change::Folders((*args.uuid()).to_owned()))));
    let guests = manager
        .receive_guest_folders_changed()
        .await?
        .filter_map(|signal| std::future::ready(signal.args().ok().map(|args| Change::GuestFolders((*args.uuid()).to_owned()))));
    let snapshots = manager
        .receive_snapshots_changed()
        .await?
        .filter_map(|signal| std::future::ready(signal.args().ok().map(|args| Change::Snapshots((*args.uuid()).to_owned()))));
    let imports = manager
        .receive_import_progress()
        .await?
        .filter_map(|signal| std::future::ready(signal.args().ok().map(|args| Change::Import((*args.path()).to_owned(), *args.done(), *args.total()))));
    let usb = manager.receive_usb_changed().await?.map(|_| Change::Usb);
    // The daemon ends when it has nothing to do; only the next one is news.
    let owners = manager.inner().receive_owner_changed().await?.filter_map(|owner| std::future::ready(owner.map(|_| Change::Daemon)));
    let machines = stream::select(stream::select(states, sets), stream::select(stream::select(folders, guests), stream::select(snapshots, usb)));
    Ok(stream::select(machines, stream::select(stream::select(drivers, imports), owners)))
}
