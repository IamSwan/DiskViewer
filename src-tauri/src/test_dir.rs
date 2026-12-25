//! A temp folder of its own for each test, removed afterwards.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct TestDir(PathBuf);

/// Denies listing a folder until dropped, so that cleanup can remove it.
pub struct Denied(PathBuf);

impl TestDir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("disk-viewer-test-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        // `\\?\`, as the engine's volume paths are.
        TestDir(fs::canonicalize(path).unwrap())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn folder(&self, name: &str) {
        fs::create_dir_all(self.0.join(name)).unwrap();
    }

    pub fn file(&self, name: &str, size: u64) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![1; size as usize]).unwrap();
    }

    /// The path as `cmd` and `icacls` take it.
    fn plain(&self, name: &str) -> PathBuf {
        let full = self.0.join(name);
        let text = full.to_str().unwrap();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
    }

    pub fn junction(&self, name: &str, target: &str) {
        run(Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(self.plain(name))
            .arg(self.plain(target)));
    }

    pub fn deny_listing(&self, name: &str) -> Denied {
        let path = self.plain(name);
        // Everyone, by SID so that the system's language doesn't matter.
        run(Command::new("icacls")
            .arg(&path)
            .args(["/deny", "*S-1-1-0:(RD)"]));
        Denied(path)
    }
}

fn run(command: &mut Command) {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{command:?}: {output:?}");
}

impl Drop for Denied {
    fn drop(&mut self) {
        let _ = Command::new("icacls")
            .arg(&self.0)
            .args(["/remove:d", "*S-1-1-0"])
            .output();
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
