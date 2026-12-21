#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod desktop;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod elevate;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod service;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn main() -> anyhow::Result<std::process::ExitCode> {
    // The system service invokes the same executable with easytier-core arguments.
    if std::env::args_os().len() > 1 {
        return Ok(tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(easytier::core::main()));
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if !elevate::Command::is_elevated() {
        let command = std::process::Command::new(std::env::current_exe()?);
        elevate::Command::new(command).output()?;
        return Ok(std::process::ExitCode::SUCCESS);
    }
    desktop::run()?;
    Ok(std::process::ExitCode::SUCCESS)
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn main() -> std::process::ExitCode {
    app_lib::run_gui()
}
