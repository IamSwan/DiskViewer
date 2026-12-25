//! The disks the screen knows about, and their scans.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::disks::{self, Volume};
use crate::scan::Scan;
use crate::snapshot::{self, Meta};
use crate::tree::{Folder, View};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub scanning: bool,
    pub total: u64,
    pub free: u64,
    pub last_seen: Option<u64>,
    // The rest is for the command line; the screen isn't sent it.
    #[serde(skip)]
    pub letter: char,
    #[serde(skip)]
    pub scanned_at: Option<u64>,
}

struct Known {
    volume: Volume,
    connected: bool,
    last_seen: u64,
    /// The last completed scan.
    result: Option<Arc<Folder>>,
    /// When `result` was scanned.
    scanned: u64,
    /// The write time of the snapshot file as last read or written here.
    read: Option<SystemTime>,
    scan: Option<Arc<Scan>>,
}

impl Known {
    fn new(volume: Volume) -> Self {
        Known {
            volume,
            connected: false,
            last_seen: 0,
            result: None,
            scanned: 0,
            read: None,
            scan: None,
        }
    }
}

pub struct Engine {
    /// Where snapshots are kept: the only place the app writes.
    dir: PathBuf,
    volumes: Box<dyn Fn() -> Vec<Volume> + Send + Sync>,
    /// The app scans every disk as it appears; the command line only when asked.
    scan_on_connect: bool,
    known: Mutex<Vec<Known>>,
    /// Signalled when a scan has ended.
    ended: Condvar,
}

/// The letter in a saved name such as `OS (C:)`.
fn letter_in(name: &str) -> char {
    name.strip_suffix(":)")
        .and_then(|name| name.chars().next_back())
        .unwrap_or(' ')
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

impl Engine {
    /// The app's engine: connected disks are scanned as they appear.
    pub fn new(dir: PathBuf) -> Self {
        Engine {
            dir,
            volumes: Box::new(disks::list),
            scan_on_connect: true,
            known: Mutex::default(),
            ended: Condvar::new(),
        }
    }

    /// An engine that only scans on `start_scan`, on the disks `volumes` finds.
    pub fn on_demand(
        dir: PathBuf,
        volumes: impl Fn() -> Vec<Volume> + Send + Sync + 'static,
    ) -> Self {
        Engine {
            volumes: Box::new(volumes),
            scan_on_connect: false,
            ..Engine::new(dir)
        }
    }

    pub fn list_disks(self: &Arc<Self>) -> Vec<Disk> {
        // Asked before locking: open_folder must not wait for a slow disk.
        self.update((self.volumes)());
        let system = std::env::var("SystemDrive")
            .ok()
            .and_then(|drive| drive.chars().next());
        let known = self.known.lock().unwrap();
        let mut listed: Vec<&Known> = known
            .iter()
            .filter(|k| k.connected || k.result.is_some())
            .collect();
        listed.sort_by_key(|k| {
            let letter = k.connected.then_some(k.volume.letter);
            (
                !k.connected,
                letter != system,
                letter,
                k.volume.name.clone(),
            )
        });
        listed
            .into_iter()
            .map(|k| Disk {
                id: k.volume.id.clone(),
                name: k.volume.name.clone(),
                connected: k.connected,
                scanning: k.scan.is_some(),
                total: k.volume.total,
                free: k.volume.free,
                last_seen: (!k.connected).then_some(k.last_seen),
                letter: k.volume.letter,
                scanned_at: k.result.is_some().then_some(k.scanned),
            })
            .collect()
    }

    /// Takes in the volumes present now; the app's engine scans those that have just
    /// appeared.
    pub(crate) fn update(self: &Arc<Self>, volumes: Vec<Volume>) {
        let mut known = self.known.lock().unwrap();
        for k in known.iter_mut() {
            k.connected &= volumes.iter().any(|v| v.id == k.volume.id);
        }
        for volume in volumes {
            let i = match known.iter().position(|k| k.volume.id == volume.id) {
                Some(i) => i,
                None => {
                    known.push(Known::new(Volume {
                        id: volume.id.clone(),
                        name: String::new(),
                        ..volume
                    }));
                    known.len() - 1
                }
            };
            let k = &mut known[i];
            let appeared = !k.connected;
            k.volume = volume;
            k.connected = true;
            k.last_seen = now();
            if appeared && self.scan_on_connect {
                self.scan(k);
            }
        }
    }

    pub fn start_scan(self: &Arc<Self>, id: &str) {
        let mut known = self.known.lock().unwrap();
        if let Some(k) = known.iter_mut().find(|k| k.volume.id == id && k.connected) {
            self.scan(k);
        }
    }

    fn scan(self: &Arc<Self>, k: &mut Known) {
        if k.scan.is_some() {
            return;
        }
        let scan = Arc::new(Scan::new(PathBuf::from(&k.volume.id), k.volume.unique_ids));
        k.scan = Some(scan.clone());
        let engine = self.clone();
        let id = k.volume.id.clone();
        thread::spawn(move || engine.finish(&id, &scan));
    }

    /// Runs a scan to its end, then publishes and saves it.
    fn finish(&self, id: &str, scan: &Scan) {
        let root = scan.run();
        // A volume that no longer answers was unplugged: what was found is partial.
        let space = disks::space(id);
        let complete = !scan.lost() && space.is_some();
        // What was found is partial: the saved scan is better, if there is one.
        if !complete {
            self.load(&snapshot::file(&self.dir, id));
        }

        let meta = self.with(id, |k| {
            if let Some((total, free)) = space {
                (k.volume.total, k.volume.free) = (total, free);
            }
            let saved = now();
            // Without an older scan the partial one is shown, unsaved, as long as the
            // disk is still there to be looked at.
            if complete || (k.result.is_none() && space.is_some()) {
                k.result = Some(root.clone());
                k.scanned = saved;
            }
            Meta {
                id: k.volume.id.clone(),
                name: k.volume.name.clone(),
                total: k.volume.total,
                free: k.volume.free,
                saved,
            }
        });
        if complete && let Some(meta) = meta {
            match snapshot::save(&self.dir, meta, &root) {
                Ok(written) => {
                    self.with(id, |k| k.read = Some(written));
                }
                // The scan is still shown; it just won't be there once the disk is gone.
                Err(error) => eprintln!("could not save the scan of {id}: {error}"),
            }
        }
        self.with(id, |k| k.scan = None);
        self.ended.notify_all();
    }

    /// Blocks while a scan of `id` runs, at most until `deadline`. True if it still
    /// runs.
    pub fn wait(&self, id: &str, deadline: Option<Instant>) -> bool {
        let running =
            |known: &mut Vec<Known>| known.iter().any(|k| k.volume.id == id && k.scan.is_some());
        let known = self.known.lock().unwrap();
        match deadline {
            None => {
                drop(self.ended.wait_while(known, running).unwrap());
                false
            }
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                let ended = self.ended.wait_timeout_while(known, left, running);
                running(&mut ended.unwrap().0)
            }
        }
    }

    /// When the scan that `open_folder` answers from was made.
    pub fn scanned_at(&self, id: &str) -> Option<u64> {
        self.with(id, |k| k.result.is_some().then_some(k.scanned))
            .flatten()
    }

    /// Makes `id` look as if a scan were running that never ends.
    #[cfg(test)]
    pub(crate) fn stall(&self, id: &str) {
        let scan = Arc::new(Scan::new(PathBuf::from(id), true));
        self.with(id, |k| k.scan = Some(scan));
    }

    #[cfg(test)]
    pub fn scanning(&self, id: &str) -> bool {
        self.with(id, |k| k.scan.is_some()) == Some(true)
    }

    fn with<T>(&self, id: &str, change: impl FnOnce(&mut Known) -> T) -> Option<T> {
        let mut known = self.known.lock().unwrap();
        known.iter_mut().find(|k| k.volume.id == id).map(change)
    }

    /// Takes in the saved scans: those of connected disks, so that they show at once,
    /// and those of disks that aren't there.
    pub fn load_snapshots(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().is_some_and(|e| e == "json") {
                self.load(&path);
            }
        }
    }

    /// Takes in one saved scan, unless it was read before or memory has a newer one.
    fn load(&self, path: &Path) {
        let Ok(read) = path.metadata().and_then(|file| file.modified()) else {
            return;
        };
        let seen = self
            .known
            .lock()
            .unwrap()
            .iter()
            .any(|k| k.read == Some(read) && snapshot::file(&self.dir, &k.volume.id) == path);
        if seen {
            return;
        }
        // Read without the lock: list_disks must not wait for a large file.
        let Some((meta, root)) = snapshot::load(path) else {
            return;
        };
        let mut known = self.known.lock().unwrap();
        let i = match known.iter().position(|k| k.volume.id == meta.id) {
            Some(i) => i,
            None => {
                known.push(Known::new(Volume {
                    id: meta.id,
                    name: String::new(),
                    letter: ' ',
                    total: 0,
                    free: 0,
                    unique_ids: false,
                }));
                known.len() - 1
            }
        };
        let k = &mut known[i];
        k.read = Some(read);
        if k.result.is_some() && meta.saved <= k.scanned {
            return;
        }
        // A connected disk knows these better than the file does.
        if !k.connected {
            k.volume.letter = letter_in(&meta.name);
            k.volume.name = meta.name;
            (k.volume.total, k.volume.free) = (meta.total, meta.free);
            k.last_seen = k.last_seen.max(meta.saved);
        }
        k.result = Some(Arc::new(root));
        k.scanned = meta.saved;
    }

    pub fn open_folder(&self, id: &str, path: &[String]) -> Result<View, String> {
        let unknown = || "This folder is no longer there.".to_owned();
        // The first folder asked for after a launch must not miss its saved scan
        // because load_snapshots hasn't got to it yet.
        if self.with(id, |k| k.result.is_none()) == Some(true) {
            self.load(&snapshot::file(&self.dir, id));
        }
        let (result, scan, used) = self
            .with(id, |k| {
                let used = k.volume.total.saturating_sub(k.volume.free);
                (k.result.clone(), k.scan.clone(), used)
            })
            .ok_or("This disk is not known.")?;
        let mut view = match (result, scan) {
            (Some(result), _) => result.find(path).map(Folder::view),
            (None, Some(scan)) => scan.view(path),
            (None, None) => None,
        }
        .ok_or_else(unknown)?;
        if path.is_empty() {
            if view.complete {
                view.missing = used.saturating_sub(view.total);
            }
            view.total = used;
        }
        Ok(view)
    }

    /// Where a scanned folder is on a connected disk, as a path other programs accept.
    pub fn locate(&self, id: &str, path: &[String]) -> Result<PathBuf, String> {
        self.open_folder(id, path)?;
        let letter = self
            .with(id, |k| k.connected.then_some(k.volume.letter))
            .flatten()
            .ok_or("This disk is not connected.")?;
        let mut folder = PathBuf::from(format!("{letter}:\\"));
        folder.extend(path);
        Ok(folder)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::test_dir::TestDir;

    const BLOCK: u64 = 64 * 1024;

    /// A folder standing in for a disk.
    fn volume(root: &str) -> Volume {
        let (total, free) = disks::space(root).unwrap_or((1000, 400));
        Volume {
            id: root.to_owned(),
            name: "Test (T:)".into(),
            letter: 'T',
            total,
            free,
            unique_ids: true,
        }
    }

    fn wait(engine: &Engine, id: &str) {
        let start = Instant::now();
        while engine.scanning(id) {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "scan never ended"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn unplugged_disk_stays_browsable_from_its_snapshot() {
        let disk = TestDir::new();
        let data = TestDir::new();
        disk.file("sub/file.bin", 32 * BLOCK);
        let id = disk.path().to_str().unwrap();

        let engine = Arc::new(Engine::new(data.path().to_owned()));
        engine.update(vec![volume(id)]);
        wait(&engine, id);
        let top = engine.open_folder(id, &[]).unwrap();
        let used = engine.with(id, |k| k.volume.total - k.volume.free).unwrap();
        assert!(top.complete);
        assert_eq!(top.total, used);
        assert_eq!(top.missing, used - 32 * BLOCK);
        let sub = engine.open_folder(id, &["sub".into()]).unwrap();
        assert_eq!((sub.total, sub.missing), (32 * BLOCK, 0));
        assert!(engine.open_folder(id, &["gone".into()]).is_err());
        assert!(engine.open_folder("nope", &[]).is_err());
        let place = engine.locate(id, &["sub".into()]).unwrap();
        assert_eq!(place, PathBuf::from(r"T:\sub"));
        assert!(engine.locate(id, &["gone".into()]).is_err());

        engine.update(Vec::new());
        engine.start_scan(id);
        assert!(
            !engine
                .with(id, |k| k.connected || k.scan.is_some())
                .unwrap()
        );
        assert!(engine.open_folder(id, &["sub".into()]).is_ok());
        assert!(engine.locate(id, &["sub".into()]).is_err());

        // The next launch, without the disk.
        let engine = Engine::new(data.path().to_owned());
        engine.load_snapshots();
        let sub = engine.open_folder(id, &["sub".into()]).unwrap();
        assert_eq!(sub.total, 32 * BLOCK);
        engine
            .with(id, |k| assert!(!k.connected && k.last_seen > 0))
            .unwrap();
    }

    #[test]
    fn saved_scan_shows_on_a_connected_disk_until_a_newer_one() {
        let disk = TestDir::new();
        let data = TestDir::new();
        disk.file("sub/first.bin", 32 * BLOCK);
        let id = disk.path().to_str().unwrap();
        let size = |engine: &Engine| engine.open_folder(id, &["sub".into()]).unwrap().total;
        let scanned = |engine: &Engine| engine.with(id, |k| k.scanned).unwrap();

        let first = Arc::new(Engine::new(data.path().to_owned()));
        first.update(vec![volume(id)]);
        wait(&first, id);
        let file = snapshot::file(data.path(), id);
        // The next read of its own file would be a waste.
        let written = file.metadata().unwrap().modified().unwrap();
        assert_eq!(first.with(id, |k| k.read), Some(Some(written)));
        disk.file("sub/second.bin", 16 * BLOCK);

        // Connected, and nothing scanned yet: the first folder asked for is the saved one.
        let engine = Arc::new(Engine::new(data.path().to_owned()));
        engine.known.lock().unwrap().push(Known::new(volume(id)));
        engine.with(id, |k| k.connected = true).unwrap();
        assert_eq!(size(&engine), 32 * BLOCK);
        assert_eq!(scanned(&engine), scanned(&first));
        engine.start_scan(id);
        wait(&engine, id);
        assert_eq!(size(&engine), 48 * BLOCK);

        // An older file never replaces what is in memory; a newer one does.
        let replace = |saved: u64, seconds: u64| {
            let (mut meta, _) = snapshot::load(&file).unwrap();
            meta.saved = saved;
            snapshot::save(data.path(), meta, &Folder::default()).unwrap();
            // Set by hand: two quick writes can get the same time.
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(written + Duration::from_secs(seconds))
                .unwrap();
            engine.load_snapshots();
        };
        replace(1, 10);
        assert_eq!(size(&engine), 48 * BLOCK);
        let later = scanned(&engine) + 1000;
        replace(later, 20);
        assert!(engine.open_folder(id, &["sub".into()]).is_err());
        assert_eq!(scanned(&engine), later);
    }

    #[test]
    fn scan_of_a_vanished_disk_is_not_saved() {
        let data = TestDir::new();
        let id = r"\\?\Volume{00000000-0000-0000-0000-000000000000}\";

        let engine = Arc::new(Engine::new(data.path().to_owned()));
        engine.update(vec![volume(id)]);
        wait(&engine, id);

        assert!(!snapshot::file(data.path(), id).exists());
        assert!(engine.with(id, |k| k.result.is_none()).unwrap());
        assert!(engine.open_folder(id, &[]).is_err());
    }
}
