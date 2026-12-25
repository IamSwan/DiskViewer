//! The last completed scan of each volume, one file each.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::tree::{Folder, Item};

const VERSION: u32 = 1;
/// Smaller entries are folded into the rest in the saved copy.
const SMALLEST_SAVED: u64 = 1024 * 1024;
/// Deeper than any NTFS path can go; a file claiming more is damaged.
const DEEPEST: u32 = 20_000;

#[derive(Serialize, Deserialize)]
pub struct Meta {
    pub id: String,
    pub name: String,
    pub total: u64,
    pub free: u64,
    /// When the scan completed, in Unix milliseconds.
    pub saved: u64,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    meta: Meta,
    /// Flat, parents before children: a nested tree would hit JSON's depth limit.
    folders: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    /// Index of the parent folder; the first record is the root.
    p: usize,
    n: String,
    /// Count and size of the rest.
    r: u64,
    s: u64,
    u: u32,
    /// Files, as name and size.
    f: Vec<(String, u64)>,
}

pub fn file(dir: &Path, id: &str) -> PathBuf {
    let name: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    dir.join(format!("{name}.json"))
}

/// Returns the write time of the new file.
pub fn save(dir: &Path, meta: Meta, root: &Folder) -> io::Result<SystemTime> {
    let path = file(dir, &meta.id);
    fs::create_dir_all(dir)?;
    // Written beside and renamed, so a crash can't leave half a snapshot. Named by
    // process: two can save the same disk at once.
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let saved = write(&temp, &encode(meta, root)?)
        .and_then(|written| fs::rename(&temp, &path).map(|()| written));
    if saved.is_err() {
        let _ = fs::remove_file(&temp);
    }
    saved
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<SystemTime> {
    let mut out = fs::File::create(path)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    out.metadata()?.modified()
}

fn encode(meta: Meta, root: &Folder) -> io::Result<Vec<u8>> {
    let mut folders = Vec::new();
    let mut waiting = vec![(0, "", root)];
    while let Some((p, name, folder)) = waiting.pop() {
        let mut record = Record {
            p,
            n: name.to_owned(),
            r: folder.rest_count,
            s: folder.rest_size,
            u: folder.unread,
            f: Vec::new(),
        };
        for item in &folder.items {
            if item.size < SMALLEST_SAVED {
                record.r += 1;
                record.s += item.size;
            } else if let Some(child) = &item.folder {
                waiting.push((folders.len(), &item.name, child));
            } else {
                record.f.push((item.name.to_string(), item.size));
            }
        }
        folders.push(record);
    }
    let saved = Saved {
        version: VERSION,
        meta,
        folders,
    };
    Ok(serde_json::to_vec(&saved)?)
}

/// `None` for a file that is missing, damaged or from another version.
pub fn load(path: &Path) -> Option<(Meta, Folder)> {
    let saved: Saved = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if saved.version != VERSION {
        return None;
    }
    let mut depths = Vec::with_capacity(saved.folders.len());
    let mut built = Vec::with_capacity(saved.folders.len());
    for (i, record) in saved.folders.into_iter().enumerate() {
        let depth = match i {
            0 => 0,
            _ if record.p < i => depths[record.p] + 1,
            _ => return None,
        };
        if depth > DEEPEST {
            return None;
        }
        depths.push(depth);
        let files = record.f.into_iter().map(|(name, size)| Item {
            name: name.into(),
            size,
            folder: None,
        });
        let folder = Folder {
            items: files.collect(),
            rest_count: record.r,
            rest_size: record.s,
            unread: record.u,
        };
        built.push((record.p, record.n, folder));
    }
    // Backwards, every folder is whole before it is put into its parent.
    while built.len() > 1 {
        let (parent, name, mut folder) = built.pop()?;
        folder.seal();
        built[parent].2.items.push(Item {
            name: name.into(),
            size: folder.size(),
            folder: Some(Box::new(folder)),
        });
    }
    let (_, _, mut root) = built.pop()?;
    root.seal();
    Some((saved.meta, root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    const MIB: u64 = SMALLEST_SAVED;

    fn meta() -> Meta {
        Meta {
            id: r"\\?\Volume{1234-abcd}\".into(),
            name: "Data (D:)".into(),
            total: 1000,
            free: 400,
            saved: 123_456,
        }
    }

    fn item(name: &str, size: u64, folder: Option<Folder>) -> Item {
        Item {
            name: name.into(),
            size,
            folder: folder.map(Box::new),
        }
    }

    #[test]
    fn round_trips_and_folds_small_entries() {
        let dir = TestDir::new();
        // Deeper than serde_json would nest.
        let mut deep = Folder {
            items: vec![item("leaf", 2 * MIB, None)],
            ..Folder::default()
        };
        for _ in 0..200 {
            deep = Folder {
                items: vec![item("d", 2 * MIB, Some(deep))],
                ..Folder::default()
            };
        }
        let root = Folder {
            items: vec![
                item("big", 9 * MIB, None),
                item("deep", 2 * MIB, Some(deep)),
                item("tiny", 5, None),
                item("small folder", 7, Some(Folder::default())),
            ],
            rest_count: 3,
            rest_size: 30,
            unread: 2,
        };

        save(dir.path(), meta(), &root).unwrap();
        let (loaded_meta, loaded) = load(&file(dir.path(), &meta().id)).unwrap();

        assert_eq!(loaded_meta.name, "Data (D:)");
        assert_eq!(
            (loaded_meta.total, loaded_meta.free, loaded_meta.saved),
            (1000, 400, 123_456)
        );
        let names: Vec<&str> = loaded.items.iter().map(|i| &*i.name).collect();
        assert_eq!(names, ["big", "deep"]);
        assert_eq!((loaded.rest_count, loaded.rest_size), (5, 42));
        assert_eq!(loaded.unread, 2);
        assert_eq!(loaded.size(), root.size());
        let mut path = vec!["deep".to_owned()];
        path.extend(vec!["d".to_owned(); 200]);
        assert_eq!(&*loaded.find(&path).unwrap().items[0].name, "leaf");
    }

    #[test]
    fn failed_save_leaves_nothing_behind() {
        let dir = TestDir::new();
        // A folder where the snapshot goes: the rename fails.
        fs::create_dir(file(dir.path(), &meta().id)).unwrap();

        assert!(save(dir.path(), meta(), &Folder::default()).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn damaged_files_are_ignored() {
        let dir = TestDir::new();
        let path = dir.path().join("x.json");
        assert!(load(&path).is_none());
        let meta = r#""meta":{"id":"i","name":"n","total":1,"free":0,"saved":1}"#;
        let record = |p: usize| format!(r#"{{"p":{p},"n":"a","r":0,"s":0,"u":0,"f":[]}}"#);
        for text in [
            String::new(),
            "{\"version\":1".into(),
            "[[[[[[".repeat(10_000),
            format!(r#"{{"version":2,{meta},"folders":[{}]}}"#, record(0)),
            format!(r#"{{"version":1,{meta},"folders":[]}}"#),
            // A parent that comes later.
            format!(
                r#"{{"version":1,{meta},"folders":[{},{}]}}"#,
                record(0),
                record(7)
            ),
        ] {
            fs::write(&path, &text).unwrap();
            assert!(load(&path).is_none(), "{text:.60}");
        }
    }
}
