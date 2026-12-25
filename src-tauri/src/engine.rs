//! The disks the screen knows about, and their scans.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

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
}

struct Known {
    volume: Volume,
    connected: bool,
    last_seen: u64,
    /// The last completed scan.
    result: Option<Arc<Folder>>,
    scan: Option<Arc<Scan>>,
}

pub struct Engine {
    /// Where snapshots are kept: the only place the app writes.
    dir: PathBuf,
    known: Mutex<Vec<Known>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

impl Engine {
    pub fn new(dir: PathBuf) -> Self {
        Engine {
            dir,
            known: Mutex::default(),
        }
    }

    pub fn list_disks(self: &Arc<Self>) -> Vec<Disk> {
        // Asked before locking: open_folder must not wait for a slow disk.
        self.update(disks::list());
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
            })
            .collect()
    }

    /// Takes in the volumes present now, and scans those that have just appeared.
    pub(crate) fn update(self: &Arc<Self>, volumes: Vec<Volume>) {
        let mut known = self.known.lock().unwrap();
        for k in known.iter_mut() {
            k.connected &= volumes.iter().any(|v| v.id == k.volume.id);
        }
        for volume in volumes {
            let i = match known.iter().position(|k| k.volume.id == volume.id) {
                Some(i) => i,
                None => {
                    known.push(Known {
                        volume: Volume {
                            id: volume.id.clone(),
                            name: String::new(),
                            ..volume
                        },
                        connected: false,
                        last_seen: 0,
                        result: None,
                        scan: None,
                    });
                    known.len() - 1
                }
            };
            let k = &mut known[i];
            let appeared = !k.connected;
            k.volume = volume;
            k.connected = true;
            k.last_seen = now();
            if appeared {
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
        let older = if complete {
            None
        } else {
            snapshot::load(&snapshot::file(&self.dir, id))
        };

        let meta = self.with(id, |k| {
            if let Some((total, free)) = space {
                (k.volume.total, k.volume.free) = (total, free);
            }
            if complete {
                k.result = Some(root.clone());
            } else if k.result.is_none() {
                // The previous scan if there is one; else the partial one, unsaved,
                // as long as the disk is still there to be looked at.
                k.result = older
                    .map(|(_, folder)| Arc::new(folder))
                    .or_else(|| space.is_some().then(|| root.clone()));
            }
            Meta {
                id: k.volume.id.clone(),
                name: k.volume.name.clone(),
                total: k.volume.total,
                free: k.volume.free,
                saved: now(),
            }
        });
        if complete
            && let Some(meta) = meta
            && let Err(error) = snapshot::save(&self.dir, meta, &root)
        {
            // The scan is still shown; it just won't be there once the disk is gone.
            eprintln!("could not save the scan of {id}: {error}");
        }
        self.with(id, |k| k.scan = None);
    }

    #[cfg(test)]
    pub fn scanning(&self, id: &str) -> bool {
        self.with(id, |k| k.scan.is_some()) == Some(true)
    }

    fn with<T>(&self, id: &str, change: impl FnOnce(&mut Known) -> T) -> Option<T> {
        let mut known = self.known.lock().unwrap();
        known.iter_mut().find(|k| k.volume.id == id).map(change)
    }

    /// Adds the disks that aren't connected but were scanned before.
    pub fn load_snapshots(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Some((meta, root)) = snapshot::load(&path) else {
                continue;
            };
            let mut known = self.known.lock().unwrap();
            if known.iter().any(|k| k.volume.id == meta.id) {
                continue;
            }
            known.push(Known {
                volume: Volume {
                    id: meta.id,
                    name: meta.name,
                    letter: ' ',
                    total: meta.total,
                    free: meta.free,
                    unique_ids: false,
                },
                connected: false,
                last_seen: meta.saved,
                result: Some(Arc::new(root)),
                scan: None,
            });
        }
    }

    pub fn open_folder(&self, id: &str, path: &[String]) -> Result<View, String> {
        let unknown = || "This folder is no longer there.".to_owned();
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
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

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

        engine.update(Vec::new());
        engine.start_scan(id);
        assert!(
            !engine
                .with(id, |k| k.connected || k.scan.is_some())
                .unwrap()
        );
        assert!(engine.open_folder(id, &["sub".into()]).is_ok());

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
