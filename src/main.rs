mod app;
mod library;
mod mac;
mod playback;

use std::{
    env,
    fs::{self, File},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::Command,
};

slint::slint! {
    #[edition = "1.19"]
    export { WallRelay, Monitor, Tile } from "ui/main.slint";
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let background = args.iter().any(|a| a == "--background");
    let software = args.iter().any(|a| a == "--software") || !mac::gpu();
    if args.iter().any(|a| a == "--verify") {
        #[cfg(feature = "ui-test")]
        return app::verify(software);
        #[cfg(not(feature = "ui-test"))]
        return Err("Run with cargo run --features ui-test -- --verify".into());
    }
    let home = PathBuf::from(env::var_os("HOME").ok_or("Missing home directory")?);
    let dir = home.join("Library/Application Support/WallRelay");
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
                mac::reopen();
            }
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    }
    let path = dir.join("settings.json");
    let config = library::Config::read(&path)?;
    let renderer = if software { "software" } else { "femtovg" };
    let result = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(renderer.into())
        .select()
        .and_then(|()| app::run(config, Some(path), background));
    if let Err(e) = result {
        if software {
            return Err(e.into());
        }
        eprintln!("GPU window failed ({e}), retrying in software.");
        drop(lock);
        return Err(Command::new(env::current_exe()?)
            .args(args)
            .arg("--software")
            .exec()
            .into());
    }
    Ok(())
}
