//! The engine, shared by the app (through `ffi`) and the command line.

pub mod disks;
pub mod engine;
pub mod ffi;
pub mod headless;
mod listing;
mod scan;
pub mod screen;
mod snapshot;
pub mod tree;

#[cfg(test)]
mod real_run;
#[cfg(test)]
mod test_dir;

use std::path::PathBuf;

/// Where the saved scans are: the only place anything is written. `None` without a
/// full path in LOCALAPPDATA.
pub fn data_dir() -> Option<PathBuf> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    local.is_absolute().then(|| local.join("DiskViewer"))
}
