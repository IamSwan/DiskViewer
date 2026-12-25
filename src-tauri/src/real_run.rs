//! Scans real disks and prints what the engine measures. Reads them only.
//!
//! `$env:DV_DRIVES = "CD"; cargo test --release real_disks -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::disks::{self, Volume};
use crate::engine::Engine;
use crate::test_dir::TestDir;
use crate::{scan, snapshot, tree::View};

fn peak_mib() -> u64 {
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    counters.PeakWorkingSetSize as u64 >> 20
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

/// Opens the top level, then follows the largest folders down, timing each call.
fn probe(engine: &Engine, id: &str, slowest: &mut Duration) -> Option<View> {
    let mut path = Vec::new();
    let mut top = None;
    for _ in 0..8 {
        let start = Instant::now();
        let view = engine.open_folder(id, &path);
        *slowest = (*slowest).max(start.elapsed());
        let Ok(view) = view else { break };
        let next = view.items.iter().find(|row| row.folder);
        let next = next.map(|row| row.name.clone());
        top = top.or(Some(view));
        let Some(next) = next else { break };
        path.push(next);
    }
    top
}

#[test]
#[ignore = "scans whole disks"]
fn real_disks() {
    disks::suppress_error_dialogs();
    let wanted = std::env::var("DV_DRIVES").unwrap_or_else(|_| "CD".into());
    let volumes: Vec<Volume> = disks::list()
        .into_iter()
        .filter(|v| wanted.contains(v.letter))
        .collect();
    let data = TestDir::new();
    let engine = Arc::new(Engine::new(PathBuf::from(data.path())));
    let ids: Vec<(String, String)> = volumes
        .iter()
        .map(|v| (v.id.clone(), v.name.clone()))
        .collect();

    let start = Instant::now();
    engine.update(volumes);
    let mut slowest = vec![Duration::ZERO; ids.len()];
    let mut ended = vec![None; ids.len()];
    while ended.iter().any(Option::is_none) {
        for (i, (id, _)) in ids.iter().enumerate() {
            if ended[i].is_none() {
                probe(&engine, id, &mut slowest[i]);
                if !engine.scanning(id) {
                    ended[i] = Some(start.elapsed());
                }
            }
        }
        thread::sleep(Duration::from_millis(10));
    }

    for (i, (id, name)) in ids.iter().enumerate() {
        let top = engine.open_folder(id, &[]).unwrap();
        let file = snapshot::file(data.path(), id);
        let load = Instant::now();
        assert!(snapshot::load(&file).is_some());
        println!("\n{name}, {} workers", scan::workers(Path::new(id)));
        println!(
            "  scan and save {:.1?}, snapshot {} KiB (loads in {:.0?})",
            ended[i].unwrap(),
            std::fs::metadata(&file).unwrap().len() >> 10,
            load.elapsed(),
        );
        println!(
            "  used {:.2} GiB, scanned {:.2} GiB, missing {:.2} GiB, unread {}",
            gib(top.total),
            gib(top.total - top.missing),
            gib(top.missing),
            top.unread,
        );
        println!("  slowest open_folder while scanning: {:.2?}", slowest[i]);
        for row in top.items.iter().take(10) {
            let kind = if row.folder { "\\" } else { "" };
            println!("  {:9.2} GiB  {}{kind}", gib(row.size), row.name);
        }
    }
    println!("\npeak working set: {} MiB", peak_mib());
}
