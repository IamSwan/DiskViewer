#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod disks;
mod engine;
mod listing;
mod scan;
mod snapshot;
mod tree;

#[cfg(test)]
mod real_run;
#[cfg(test)]
mod test_dir;

use std::sync::Arc;

use tauri::{Manager, State, async_runtime::spawn_blocking};

use engine::{Disk, Engine};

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

fn main() {
    disks::suppress_error_dialogs();
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().local_data_dir()?.join("DiskViewer");
            let engine = Arc::new(Engine::new(dir));
            app.manage(engine.clone());
            // Connected disks first: a snapshot is only loaded for a disk that isn't one.
            std::thread::spawn(move || {
                engine.list_disks();
                engine.load_snapshots();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_disks,
            open_folder,
            start_scan
        ])
        .run(tauri::generate_context!())
        .expect("Disk Viewer could not start");
}
