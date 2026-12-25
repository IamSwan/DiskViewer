fn main() {
    // Declaring the commands makes each one need a permission in capabilities/.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "list_disks",
        "open_folder",
        "start_scan",
        "open_in_explorer",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build script failed");
}
