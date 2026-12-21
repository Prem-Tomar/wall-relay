#![cfg_attr(
    all(windows, not(debug_assertions), not(feature = "ui-test")),
    windows_subsystem = "windows"
)]

mod app;
mod cards;
mod collage;
mod layout;
mod library;
#[cfg_attr(target_os = "macos", path = "mac.rs")]
#[cfg_attr(windows, path = "win/mod.rs")]
mod platform;
mod playback;
mod transitions;
mod video;

use std::{
    env,
    fs::{self, File},
    path::PathBuf,
    process::Command,
};

slint::slint! {
    #[edition = "1.19"]
    export { Tile, Piece } from "ui/collage.slint";
    export { WallRelay } from "ui/main.slint";
    export { Monitor, DropTarget } from "ui/arrange.slint";
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let result = start();
    #[cfg(all(windows, not(debug_assertions), not(feature = "ui-test")))]
    if let Err(error) = &result {
        platform::show_error(&error.to_string());
    }
    result
}

fn start() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let background = args.iter().any(|a| a == "--background");
    let software = args.iter().any(|a| a == "--software") || !platform::gpu();
    if args.iter().any(|a| a == "--verify") {
        #[cfg(feature = "ui-test")]
        return app::verify(software);
        #[cfg(not(feature = "ui-test"))]
        return Err("Run with cargo run --features ui-test -- --verify".into());
    }
    #[cfg(target_os = "macos")]
    let dir = PathBuf::from(env::var_os("HOME").ok_or("Missing home directory")?)
        .join("Library/Application Support/WallRelay");
    #[cfg(windows)]
    let dir =
        PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?).join("WallRelay");
    fs::create_dir_all(&dir)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            if !background {
                platform::reopen();
            }
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    }
    let path = dir.join("settings.json");
    let config = library::Config::read(&path)?;
    let software = software || config.software;
    let background = background && !config.show_on_login;
    let renderer = if software { "software" } else { "femtovg" };
    let result = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(renderer.into())
        .select()
        .and_then(|()| app::run(config, Some(path), background, software));
    if let Err(e) = result {
        if software {
            return Err(e.into());
        }
        eprintln!("GPU window failed ({e}), retrying in software.");
        drop(lock);
        let mut retry = Command::new(env::current_exe()?);
        retry.args(args).arg("--software");
        #[cfg(target_os = "macos")]
        return Err(std::os::unix::process::CommandExt::exec(&mut retry).into());
        #[cfg(windows)]
        retry.spawn()?;
    }
    Ok(())
}
