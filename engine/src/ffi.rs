//! `Screen` for C callers. A handle is what `dv_open` returns, until `dv_close`;
//! strings are UTF-8, as pointer and length. None of these waits for a disk, and
//! no panic leaves them.

use std::ffi::c_void;

use crate::screen::{Screen, catch};

/// Runs `work` on the screen behind `handle`; the default for a null one.
///
/// # Safety
/// `handle` is null or an open handle.
unsafe fn with<T: Default>(handle: *mut c_void, work: impl FnOnce(&Screen) -> T) -> T {
    let screen = unsafe { handle.cast::<Screen>().as_ref() };
    screen
        .and_then(|screen| catch(|| work(screen)))
        .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "C" fn dv_open() -> *mut c_void {
    let screen =
        catch(Screen::open).unwrap_or_else(|| Screen::failed("The disks couldn’t be read."));
    Box::into_raw(Box::new(screen)).cast()
}

/// # Safety
/// `handle` is null or an open handle, which no call uses any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dv_close(handle: *mut c_void) {
    if !handle.is_null() {
        catch(|| drop(unsafe { Box::from_raw(handle.cast::<Screen>()) }));
    }
}

/// # Safety
/// `handle` is null or an open handle; `json` is null or points to `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dv_go(handle: *mut c_void, json: *const u8, len: usize) {
    if json.is_null() {
        return;
    }
    unsafe { with(handle, |s| s.go(std::slice::from_raw_parts(json, len))) }
}

/// # Safety
/// `handle` is null or an open handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dv_scan(handle: *mut c_void) {
    unsafe { with(handle, Screen::scan) }
}

/// # Safety
/// `handle` is null or an open handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dv_explore(handle: *mut c_void) {
    unsafe { with(handle, Screen::explore) }
}

/// # Safety
/// `handle` is null or an open handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dv_poke(handle: *mut c_void) {
    unsafe { with(handle, Screen::poke) }
}

/// # Safety
/// `handle` is null or an open handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dv_version(handle: *mut c_void) -> u64 {
    unsafe { with(handle, Screen::version) }
}

/// Writes the newest state to `out` if it fits in `cap` bytes; returns its length
/// either way, 0 for a null handle.
///
/// # Safety
/// `handle` is null or an open handle; `out` is null or has room for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dv_state(handle: *mut c_void, out: *mut u8, cap: usize) -> usize {
    unsafe {
        with(handle, |screen| {
            let json = screen.state();
            if !out.is_null() && json.len() <= cap {
                std::ptr::copy_nonoverlapping(json.as_ptr(), out, json.len());
            }
            json.len()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::null_mut;

    use super::*;

    fn handle(screen: Screen) -> *mut c_void {
        Box::into_raw(Box::new(screen)).cast()
    }

    #[test]
    fn null_handle_does_nothing() {
        unsafe {
            dv_go(null_mut(), b"{}".as_ptr(), 2);
            dv_scan(null_mut());
            dv_explore(null_mut());
            dv_poke(null_mut());
            assert_eq!(dv_version(null_mut()), 0);
            assert_eq!(dv_state(null_mut(), null_mut(), 0), 0);
            dv_close(null_mut());
        }
    }

    #[test]
    fn state_is_written_only_when_it_fits() {
        let screen = handle(Screen::failed("broken"));
        unsafe {
            dv_go(screen, std::ptr::null(), 5);
            let length = dv_state(screen, null_mut(), 0);
            let mut out = vec![0; length];
            assert_eq!(dv_state(screen, out.as_mut_ptr(), length - 1), length);
            assert!(out.iter().all(|&byte| byte == 0));
            assert_eq!(dv_state(screen, out.as_mut_ptr(), length), length);
            let state: serde_json::Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(state["version"], dv_version(screen));
            assert_eq!(state["problem"], "broken");
            dv_close(screen);
        }
    }

    #[test]
    fn a_panic_does_not_cross() {
        let screen = handle(Screen::failed("broken"));
        unsafe {
            let got: u64 = with(screen, |_| panic!("expected by the test"));
            assert_eq!(got, 0);
            assert!(dv_version(screen) > 0);
            dv_close(screen);
        }
    }
}
