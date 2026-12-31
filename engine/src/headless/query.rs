//! What `disks` and `folder` answer. The command line and the MCP server share it.

use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;

use super::location::{self, Drive};
use crate::engine::{Disk, Engine};
use crate::tree::{Rest, View};

pub const DEFAULT_ROWS: usize = 20;
pub const MOST_ROWS: usize = 100;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskReport {
    name: String,
    path: String,
    connected: bool,
    total: u64,
    free: u64,
    scanned_at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderReport {
    path: String,
    scanned_at: Option<u64>,
    #[serde(flatten)]
    view: View,
}

/// The connected disk with this letter; otherwise the one last seen with it.
fn by_letter(disks: &[Disk], letter: char) -> Option<&Disk> {
    disks
        .iter()
        .filter(|disk| disk.letter.eq_ignore_ascii_case(&letter))
        .max_by_key(|disk| (disk.connected, disk.last_seen))
}

/// The path of a disk's top level: its letter, or its volume id once another disk
/// answers to that letter.
fn top_path(disks: &[Disk], disk: &Disk) -> String {
    let owns_letter = disk.letter.is_ascii_alphabetic()
        && by_letter(disks, disk.letter).is_some_and(|other| other.id == disk.id);
    if owns_letter {
        format!("{}:\\", disk.letter.to_ascii_uppercase())
    } else {
        disk.id.clone()
    }
}

fn listed(engine: &Arc<Engine>) -> Vec<Disk> {
    engine.load_snapshots();
    engine.list_disks()
}

pub fn disks(engine: &Arc<Engine>) -> Vec<DiskReport> {
    let disks = listed(engine);
    disks
        .iter()
        .map(|disk| DiskReport {
            name: disk.name.clone(),
            path: top_path(&disks, disk),
            connected: disk.connected,
            total: disk.total,
            free: disk.free,
            scanned_at: disk.scanned_at,
        })
        .collect()
}

/// The folder at `path`, with at most `rows` rows. Scans the disk first if asked to
/// or if there is no saved scan, and waits for a running scan until `deadline`.
pub fn folder(
    engine: &Arc<Engine>,
    path: &str,
    rows: usize,
    refresh: bool,
    deadline: Option<Instant>,
) -> Result<FolderReport, String> {
    let location = location::parse(path)?;
    let disks = listed(engine);
    let disk = match &location.drive {
        Drive::Letter(letter) => by_letter(&disks, *letter),
        Drive::Volume(id) => disks.iter().find(|disk| disk.id.eq_ignore_ascii_case(id)),
    }
    .ok_or_else(|| {
        let known: Vec<String> = disks.iter().map(|disk| top_path(&disks, disk)).collect();
        format!(
            "There is no such disk for `{path}`. The disks are: {}",
            known.join(", ")
        )
    })?;

    if refresh && !disk.connected {
        return Err(
            "This disk isn't connected, so it can't be scanned again. Ask without refresh \
             for its saved scan."
                .into(),
        );
    }
    if disk.connected && (refresh || disk.scanned_at.is_none()) {
        engine.start_scan(&disk.id);
    }
    let running = engine.wait(&disk.id, deadline);
    // Read before the folder: a scan ending in between must not date old sizes as new.
    let scanned_at = engine.scanned_at(&disk.id);
    if !running && scanned_at.is_none() {
        return Err("The disk couldn't be scanned.".into());
    }

    let (path, mut view) = look_up(
        engine,
        &disk.id,
        &top_path(&disks, disk),
        &location.names,
        running,
    )?;
    view.complete &= !running;
    fold(&mut view, rows);
    Ok(FolderReport {
        path,
        scanned_at,
        view,
    })
}

/// Follows `names` down the scan, without regard to case but an exact match first.
/// Returns the folder's path as the disk spells it.
fn look_up(
    engine: &Engine,
    disk: &str,
    top: &str,
    names: &[String],
    running: bool,
) -> Result<(String, View), String> {
    let mut found: Vec<String> = Vec::new();
    let mut view = engine.open_folder(disk, &found)?;
    for wanted in names {
        let lower = wanted.to_lowercase();
        let row = view
            .items
            .iter()
            .find(|row| row.name == *wanted)
            .or_else(|| {
                view.items
                    .iter()
                    .find(|row| row.name.to_lowercase() == lower)
            });
        let here = format!("{top}{}", found.join("\\"));
        match row {
            Some(row) if row.folder => found.push(row.name.clone()),
            Some(row) => {
                return Err(format!(
                    "`{}` in `{here}` is a file. Only folders can be opened; its size is \
                     listed in `{here}`.",
                    row.name
                ));
            }
            None => {
                let mut why = format!(
                    "`{wanted}` was not found in `{here}`. Small items are grouped into \
                     `rest`, not listed, so they can't be opened."
                );
                if view.unread > 0 {
                    why += " Some folders there couldn't be read.";
                }
                if running {
                    why += " The disk is still being scanned: try again.";
                }
                return Err(why);
            }
        }
        view = engine.open_folder(disk, &found)?;
    }
    Ok((format!("{top}{}", found.join("\\")), view))
}

/// Adds the rows past `rows` to the rest.
fn fold(view: &mut View, rows: usize) {
    if view.items.len() <= rows {
        return;
    }
    let cut = view.items.split_off(rows);
    let rest = view.rest.get_or_insert(Rest { count: 0, size: 0 });
    rest.count += cut.len() as u64;
    rest.size += cut.iter().map(|row| row.size).sum::<u64>();
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::Path;

    use serde_json::{Value, json};

    use super::*;
    use crate::disks::Volume;
    use crate::snapshot::{self, Meta};
    use crate::test_dir::TestDir;
    use crate::tree::{Folder, Item};

    const BLOCK: u64 = 64 * 1024;
    const MIB: u64 = 1024 * 1024;
    const OLD: &str = r"\\?\Volume{0000-old}\";

    /// An engine whose only connected disk is `disk`, a folder standing in for T:.
    pub fn engine(disk: &TestDir, data: &TestDir) -> Arc<Engine> {
        let id = disk.path().to_str().unwrap().to_owned();
        let volumes = move || {
            vec![Volume {
                id: id.clone(),
                name: "Test (T:)".into(),
                letter: 'T',
                total: 1000 * MIB,
                free: 400 * MIB,
                unique_ids: true,
            }]
        };
        Arc::new(Engine::on_demand(data.path().to_owned(), volumes))
    }

    /// Saves the scan of a disk that isn't connected.
    fn save(data: &Path, id: &str, name: &str, saved: u64, root: &Folder) {
        let meta = Meta {
            id: id.into(),
            name: name.into(),
            total: 1000,
            free: 400,
            saved,
        };
        snapshot::save(data, meta, root).unwrap();
    }

    fn folder_of(items: &[(&str, u64, Option<Folder>)]) -> Folder {
        let items = items.iter().map(|(name, size, folder)| Item {
            name: (*name).into(),
            size: *size,
            folder: folder.as_ref().map(|inner| {
                Box::new(Folder {
                    items: inner
                        .items
                        .iter()
                        .map(|item| Item {
                            name: item.name.clone(),
                            size: item.size,
                            folder: None,
                        })
                        .collect(),
                    ..Folder::default()
                })
            }),
        });
        Folder {
            items: items.collect(),
            ..Folder::default()
        }
    }

    fn ask(engine: &Arc<Engine>, path: &str) -> Result<Value, String> {
        folder(engine, path, DEFAULT_ROWS, false, None)
            .map(|report| serde_json::to_value(report).unwrap())
    }

    #[test]
    fn disk_without_a_saved_scan_is_scanned_first() {
        let disk = TestDir::new();
        let data = TestDir::new();
        disk.file("Sub/Inner/file.bin", 2 * BLOCK);
        disk.file("top.bin", BLOCK);
        let engine = engine(&disk, &data);

        let listed = serde_json::to_value(disks(&engine)).unwrap();
        assert_eq!(
            listed,
            json!([{"name": "Test (T:)", "path": "T:\\", "connected": true,
                    "total": 1000 * MIB, "free": 400 * MIB, "scannedAt": null}])
        );
        // `disks` never starts a scan.
        assert!(!engine.scanning(disk.path().to_str().unwrap()));

        let found = ask(&engine, "t:/sub/INNER/").unwrap();
        assert_eq!(found["path"], "T:\\Sub\\Inner");
        assert_eq!(
            found["items"],
            json!([{"name": "file.bin", "size": 2 * BLOCK, "folder": false}])
        );
        assert_eq!(found["complete"], true);
        assert!(found["scannedAt"].as_u64().unwrap() > 0);
        assert!(disks(&engine)[0].scanned_at.is_some());

        let gone = ask(&engine, r"T:\Sub\nothing").unwrap_err();
        assert!(
            gone.contains("`nothing` was not found in `T:\\Sub`"),
            "{gone}"
        );
        assert!(gone.contains("grouped"), "{gone}");
        let file = ask(&engine, r"T:\TOP.bin").unwrap_err();
        assert!(file.contains("`top.bin` in `T:\\` is a file"), "{file}");
        let none = ask(&engine, r"Q:\").unwrap_err();
        assert!(none.contains("T:\\"), "{none}");
    }

    #[test]
    fn exact_name_wins_and_a_reused_letter_gives_way_to_the_volume_id() {
        let disk = TestDir::new();
        let data = TestDir::new();
        let inner = |name| Some(folder_of(&[(name, MIB, None)]));
        let root = folder_of(&[
            ("DIR", 3 * MIB, inner("upper")),
            ("Dir", 2 * MIB, inner("mixed")),
        ]);
        save(data.path(), OLD, "Old (T:)", 5, &root);
        save(data.path(), r"\\?\Volume{0000-usb}\", "Usb (U:)", 6, &root);
        let engine = engine(&disk, &data);

        let paths: Vec<String> = disks(&engine).into_iter().map(|d| d.path).collect();
        assert_eq!(paths, ["T:\\", OLD, "U:\\"]);

        let first = |path: &str| ask(&engine, path).unwrap()["items"][0]["name"].clone();
        assert_eq!(first(&format!("{OLD}Dir")), "mixed");
        assert_eq!(first(&format!("{}dir", OLD.to_uppercase())), "upper");
        assert_eq!(first(r"u:\Dir"), "mixed");
        let found = ask(&engine, OLD).unwrap();
        assert_eq!(
            (&found["path"], &found["scannedAt"]),
            (&json!(OLD), &json!(5))
        );

        let refused = folder(&engine, "U:", DEFAULT_ROWS, true, None);
        assert!(refused.err().unwrap().contains("isn't connected"));
    }

    #[test]
    fn rows_past_the_limit_join_the_rest() {
        let disk = TestDir::new();
        let data = TestDir::new();
        let mut root = folder_of(&[
            ("a", 4 * MIB, None),
            ("b", 3 * MIB, None),
            ("c", 2 * MIB, None),
        ]);
        (root.rest_count, root.rest_size) = (7, 10);
        save(data.path(), OLD, "Old (O:)", 5, &root);
        let engine = engine(&disk, &data);

        let report = folder(&engine, "O:", 1, false, None).unwrap();
        let rest = report.view.rest.unwrap();
        assert_eq!(report.view.items.len(), 1);
        assert_eq!((rest.count, rest.size), (9, 5 * MIB + 10));
    }

    #[test]
    fn running_scan_is_waited_for_only_until_the_deadline() {
        let disk = TestDir::new();
        let data = TestDir::new();
        let id = disk.path().to_str().unwrap();
        let engine = engine(&disk, &data);
        disks(&engine);
        engine.stall(id);
        let now = || Some(Instant::now());

        // A first scan: the live view, with no date.
        let report = folder(&engine, "T:", DEFAULT_ROWS, false, now()).unwrap();
        assert!(!report.view.complete && report.scanned_at.is_none());

        // With a saved scan: that one, with its own date, refresh or not.
        let root = folder_of(&[("kept", 2 * MIB, None)]);
        save(data.path(), id, "Test (T:)", 5, &root);
        for refresh in [false, true] {
            let report = folder(&engine, "T:", DEFAULT_ROWS, refresh, now()).unwrap();
            assert_eq!(report.scanned_at, Some(5));
            assert!(!report.view.complete);
            assert_eq!(report.view.items[0].name, "kept");
        }
    }
}
