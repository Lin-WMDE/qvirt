// SPDX-License-Identifier: GPL-3.0-only

//! The calls of the kernel's usbfs on a device's descriptor (`linux/usbdevice_fs.h`): take a
//! driver off an interface, put it back. All of the crate's unsafe code is here.

use std::ffi::{c_int, c_uint, c_void};
use std::os::fd::AsFd;

use rustix::io::Errno;
use rustix::ioctl::{Opcode, Setter, Updater, ioctl, opcode};

/// `struct usbdevfs_ioctl`: a call meant for one interface.
#[repr(C)]
struct ForInterface {
    interface: c_int,
    code: c_int,
    data: *mut c_void,
}

const FOR_INTERFACE: Opcode = opcode::read_write::<ForInterface>(b'U', 18);
const RELEASE: Opcode = opcode::read::<c_uint>(b'U', 16);
/// `_IO('U', 22)` and `_IO('U', 23)`, which go inside [`ForInterface`].
const DISCONNECT: c_int = 0x5516;
const CONNECT: c_int = 0x5517;

fn for_interface(device: impl AsFd, interface: u8, code: c_int) -> Result<(), Errno> {
    let mut call = ForInterface { interface: c_int::from(interface), code, data: std::ptr::null_mut() };
    // SAFETY: the number and the structure are those of linux/usbdevice_fs.h; neither DISCONNECT
    // nor CONNECT reads `data`.
    unsafe { ioctl(device, Updater::<FOR_INTERFACE, ForInterface>::new(&mut call)) }
}

/// Takes the host's driver off the interface.
///
/// # Errors
///
/// `ENODEV` once the device is unplugged. An interface without a driver is no error.
pub fn detach_driver(device: impl AsFd, interface: u8) -> Result<(), Errno> {
    match for_interface(device, interface, DISCONNECT) {
        Err(Errno::NODATA) => Ok(()),
        done => done,
    }
}

/// Lets the host look for a driver for the interface again.
///
/// # Errors
///
/// `ENODEV` once the device is unplugged. An interface that has a driver is no error.
pub fn attach_driver(device: impl AsFd, interface: u8) -> Result<(), Errno> {
    match for_interface(device, interface, CONNECT) {
        Err(Errno::BUSY) => Ok(()),
        done => done,
    }
}

/// Lets go of an interface claimed through this descriptor or a copy of it, a QEMU's that was
/// killed among them: [`attach_driver`] finds the interface free then.
///
/// # Errors
///
/// `ENODEV` once the device is unplugged. An interface nobody claimed is no error.
pub fn release_interface(device: impl AsFd, interface: u8) -> Result<(), Errno> {
    // SAFETY: the kernel reads one unsigned int, the interface's number.
    match unsafe { ioctl(device, Setter::<RELEASE, c_uint>::new(c_uint::from(interface))) } {
        Err(Errno::INVAL) => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    use super::{FOR_INTERFACE, RELEASE};

    #[test]
    fn the_calls_have_the_kernel_s_numbers() {
        // As linux/usbdevice_fs.h gives them on a 64-bit machine.
        assert_eq!((FOR_INTERFACE, RELEASE), (0xc010_5512, 0x8004_5510));
    }
}
