//! A console program: it uses the engine and never starts Tauri or WebView2.

fn main() -> std::process::ExitCode {
    disk_viewer::headless::cli::run()
}
