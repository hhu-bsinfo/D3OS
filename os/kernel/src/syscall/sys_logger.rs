use core::slice::{from_raw_parts, from_raw_parts_mut};

use alloc::string::String;
use log::{Level, error, log};
use syscall::return_vals::Errno;

use crate::log_screen;

/// SystemCall implementation for SystemCall::Log.
/// Receives logging data from User-Space and forwards it to the kernel logger.
///
/// Author: Sebastian Keller
pub extern "sysv64" fn sys_log(address: *const u8, length: usize, level: Level) -> isize {
    if address.is_null() {
        error!("Unable to read userspace log");
        return Errno::EINVAL as isize;
    }

    let bytes = unsafe { from_raw_parts(address, length) };
    let message = String::from_utf8_lossy(bytes);

    log!(level, "{}", message);
    0
}

/// SystemCall implementation for SystemCall::ReadKernelLog.
/// Copies the kernel log (oldest to newest) into the user `buffer` of `length` bytes.
/// If the buffer is too small, the newest part is copied.
/// Returns the number of bytes copied.
pub extern "sysv64" fn sys_read_kernel_log(buffer: *mut u8, length: usize) -> isize {
    if buffer.is_null() || length == 0 {
        return Errno::EINVAL as isize;
    }

    let buf = unsafe { from_raw_parts_mut(buffer, length) };
    log_screen::read(buf) as isize
}
