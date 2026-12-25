#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::os::windows::process::CommandExt;
use std::sync::Arc;

use tauri::{Manager, State, async_runtime::spawn_blocking};

use disk_viewer::engine::{Disk, Engine};
use disk_viewer::{data_dir, disks, tree};

// The commands are async and hand off to a blocking thread: a sleeping disk can
// take seconds to answer, and the window must not wait for it.

#[tauri::command]
async fn list_disks(engine: State<'_, Arc<Engine>>) -> Result<Vec<Disk>, String> {
    let engine = engine.inner().clone();
    spawn_blocking(move || engine.list_disks())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_folder(
    engine: State<'_, Arc<Engine>>,
    disk: String,
    path: Vec<String>,
) -> Result<tree::View, String> {
    let engine = engine.inner().clone();
    spawn_blocking(move || engine.open_folder(&disk, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn start_scan(engine: State<'_, Arc<Engine>>, disk: String) -> Result<(), String> {
    let engine = engine.inner().clone();
    spawn_blocking(move || engine.start_scan(&disk))
        .await
        .map_err(|e| e.to_string())
}

/// Shows a scanned folder in File Explorer.
#[tauri::command]
async fn open_in_explorer(
    engine: State<'_, Arc<Engine>>,
    disk: String,
    path: Vec<String>,
) -> Result<(), String> {
    let engine = engine.inner().clone();
    spawn_blocking(move || {
        let folder = engine.locate(&disk, &path)?;
        // Given a path it can't open, Explorer shows some other folder instead of failing.
        if !folder.is_dir() {
            return Err("This folder is no longer there.".to_owned());
        }
        let windows = std::env::var("SystemRoot").map_err(|e| e.to_string())?;
        // Quoted by hand: Explorer splits an unquoted path at commas.
        std::process::Command::new(format!(r"{windows}\explorer.exe"))
            .raw_arg(format!("\"{}\"", folder.display()))
            .spawn()
            .map(drop)
            .map_err(|e| format!("Explorer could not start: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn main() {
    disks::suppress_error_dialogs();
    tauri::Builder::default()
        .setup(|app| {
            let dir = data_dir().ok_or("LOCALAPPDATA is not set")?;
            let engine = Arc::new(Engine::new(dir));
            app.manage(engine.clone());
            // Off the main thread, so that the window doesn't wait for either.
            std::thread::spawn(move || {
                engine.list_disks();
                engine.load_snapshots();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_disks,
            open_folder,
            start_scan,
            open_in_explorer
        ])
        .run(tauri::generate_context!())
        .expect("Disk Viewer could not start");
}
