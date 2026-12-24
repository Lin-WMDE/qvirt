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
/// `_IO('U', 23)`, which goes inside [`ForInterface`].
const CONNECT: c_int = 0x5517;

/// `struct usbdevfs_disconnect_claim`: takes a driver off an interface and claims it in one go.
#[repr(C)]
struct DisconnectClaim {
    interface: c_uint,
    flags: c_uint,
    /// Whose interface is left alone, ended by a zero.
    driver: [u8; 256],
}

const DISCONNECT_CLAIM: Opcode = opcode::read::<DisconnectClaim>(b'U', 27);
/// `USBDEVFS_DISCONNECT_CLAIM_EXCEPT_DRIVER`
const EXCEPT_DRIVER: c_uint = 2;

/// Takes the host's driver off the interface and leaves the interface free.
///
/// It is not left claimed: `usbfs` cannot stand a reset of the device, so the kernel would let go
/// of the claim then and give the interface to the host's driver, with the device in a guest. A free
/// interface stays free. QEMU claims its own again after a reset, but knows nothing of this one.
///
/// # Errors
///
/// `EBUSY` when a program holds the interface, which it keeps; `ENODEV` once the device is
/// unplugged. An interface without a driver is no error.
pub fn detach_driver(device: impl AsFd, interface: u8) -> Result<(), Errno> {
    let mut driver = [0; 256];
    driver[..5].copy_from_slice(b"usbfs");
    let call = DisconnectClaim { interface: c_uint::from(interface), flags: EXCEPT_DRIVER, driver };
    // SAFETY: the number and the structure are those of linux/usbdevice_fs.h, and the kernel only
    // reads it.
    unsafe { ioctl(&device, Setter::<DISCONNECT_CLAIM, DisconnectClaim>::new(call)) }?;
    release_interface(device, interface)
}

/// Lets the host look for a driver for the interface again.
///
/// # Errors
///
/// `ENODEV` once the device is unplugged. An interface that has a driver is no error.
pub fn attach_driver(device: impl AsFd, interface: u8) -> Result<(), Errno> {
    let mut call = ForInterface { interface: c_int::from(interface), code: CONNECT, data: std::ptr::null_mut() };
    // SAFETY: the number and the structure are those of linux/usbdevice_fs.h; CONNECT does not
    // read `data`.
    match unsafe { ioctl(device, Updater::<FOR_INTERFACE, ForInterface>::new(&mut call)) } {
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
    use super::{DISCONNECT_CLAIM, FOR_INTERFACE, RELEASE};

    #[test]
    fn the_calls_have_the_kernel_s_numbers() {
        // As linux/usbdevice_fs.h gives them on a 64-bit machine.
        assert_eq!((FOR_INTERFACE, RELEASE, DISCONNECT_CLAIM), (0xc010_5512, 0x8004_5510, 0x8108_551b));
    }
}
