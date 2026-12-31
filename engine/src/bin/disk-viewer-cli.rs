//! A console program around the engine.

fn main() -> std::process::ExitCode {
    disk_viewer::headless::cli::run()
}
