//! Explicitly opt in to a real wallpaper change on one named monitor.
//! A separate thread samples a single exposed test color even while
//! IDesktopWallpaper is blocking the application thread.
use super::*;
use std::{fs, thread};
use windows::Win32::{
    Foundation::POINT,
    Graphics::{
        Dwm::DwmFlush,
        Gdi::{GetDC, GetPixel, ReleaseDC},
    },
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const BEFORE: [u8; 3] = [40, 74, 178];
const AFTER: [u8; 3] = [48, 152, 82];

struct Restore {
    key: String,
    original: PathBuf,
    files: [PathBuf; 2],
    restored: bool,
}
impl Restore {
    fn restore(&mut self) -> Result<(), String> {
        let current = || {
            platform::displays()?
                .into_iter()
                .find(|s| s.key == self.key)
                .map(|s| s.desktop)
                .ok_or_else(|| "Monitor disconnected".to_owned())
        };
        let path = current()?;
        if self.files.contains(&path) {
            platform::apply(&self.key, &self.original)?;
        }
        if current()? != self.original {
            return Err("The original wallpaper was not restored.".into());
        }
        self.restored = true;
        Ok(())
    }
}
impl Drop for Restore {
    fn drop(&mut self) {
        if !self.restored
            && let Err(err) = self.restore()
        {
            eprintln!("Failed to restore the original wallpaper: {err}");
            return;
        }
        for path in &self.files {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(self.files[0].parent().unwrap());
    }
}

fn exposed(pt: POINT) -> bool {
    unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) == GetShellWindow() }
}
fn color(pt: POINT) -> [u8; 3] {
    unsafe {
        let dc = GetDC(None);
        let [r, g, b, _] = GetPixel(dc, pt.x, pt.y).0.to_le_bytes();
        let _ = ReleaseDC(None, dc);
        [r, g, b]
    }
}
fn error(rgb: [u8; 3], expected: [u8; 3]) -> u8 {
    rgb.into_iter()
        .zip(expected)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap()
}

#[test]
#[ignore = "opt-in only: replaces and restores the selected monitor's wallpaper"]
fn live_wallpaper_handoff() {
    let name = std::env::var("WALLRELAY_HANDOFF_MONITOR").expect("Set the exact test monitor name");
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut screens = platform::displays().unwrap();
    screens.retain(|s| s.name == name);
    assert_eq!(screens.len(), 1, "Select exactly one connected monitor");
    let mut screen = screens.pop().unwrap();
    assert!(screen.desktop.is_file() && screen.caps.mirror.is_none());
    assert!(matches!(
        platform::image_fit(&screen.key),
        Some(Fit::Fill | Fit::Contain | Fit::Stretch)
    ));
    assert!(!platform::has_system_slideshow().unwrap());
    assert!(platform::animations_enabled());
    let dir = std::env::temp_dir().join(format!("wallrelay-handoff-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut restore = Restore {
        key: screen.key.clone(),
        original: screen.desktop.clone(),
        files: [dir.join("before.png"), dir.join("after.png")],
        restored: false,
    };
    for (path, [r, g, b]) in restore.files.iter().zip([BEFORE, AFTER]) {
        let mut image = tiny_skia::Pixmap::new(screen.width, screen.height).unwrap();
        image.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        image.save_png(path).unwrap();
    }
    let points = (1..=12)
        .flat_map(|x| (1..=12).map(move |y| (x, y)))
        .map(|(x, y)| POINT {
            x: screen.x as i32 + screen.width as i32 * x / 13,
            y: screen.y as i32 + screen.height as i32 * y / 13,
        })
        .filter(|p| exposed(*p))
        .collect::<Vec<_>>();
    assert!(
        !points.is_empty(),
        "Expose part of the selected desktop first"
    );
    let [before, after] = &restore.files;
    println!("Testing {name}, {} x {}", screen.width, screen.height);
    platform::apply(&screen.key, before).unwrap();
    screen.desktop = before.clone();
    thread::sleep(Duration::from_millis(1600));
    let point = points
        .into_iter()
        .find(|p| exposed(*p) && error(color(*p), BEFORE) < 12)
        .expect("No exposed test color");
    let profile = Profile {
        transition_ms: 1000,
        ..Default::default()
    };
    let mut effect =
        Effect::prepare(&screen, after, &profile, true, Image::default(), None, None).unwrap();
    assert!(effect.staged());
    effect.cover.as_ref().unwrap().present();
    assert!(
        error(color(point), BEFORE) < 12,
        "New image flashed during staging"
    );
    let mut effects = Effects::default();
    effect.start = Instant::now();
    let start = effect.start;
    let limit = Duration::from_millis(4100);
    effects.active.insert(screen.key.clone(), effect);
    let observer = thread::spawn(move || {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let mut samples = vec![];
        while start.elapsed() < limit {
            unsafe {
                let _ = DwmFlush();
            }
            if exposed(point) {
                samples.push((start.elapsed().as_millis(), error(color(point), AFTER)));
            }
            thread::sleep(Duration::from_millis(2));
        }
        samples
    });
    while !effects.active.is_empty() || !effects.settling.is_empty() {
        let pending = !effects.active.is_empty();
        effects.tick(std::slice::from_ref(&screen), None).unwrap();
        if pending && effects.active.is_empty() {
            println!(
                "System switch returned at {} ms",
                start.elapsed().as_millis()
            );
        }
        thread::sleep(Duration::from_millis(12));
    }
    println!(
        "Released temporary layer at {} ms",
        start.elapsed().as_millis()
    );
    let released = start.elapsed().as_millis();
    let samples = observer.join().unwrap();
    let selected = platform::wallpaper_selected(&screen.key, after);
    restore.restore().unwrap();
    println!("{name} original wallpaper restored and verified");
    assert!(selected, "Windows never selected the incoming wallpaper");
    assert!(
        samples.iter().any(|(ms, _)| *ms > released + 500),
        "Need samples after the layer is gone"
    );
    let mut last = 0;
    let mut prev = 0;
    for &(ms, err) in &samples {
        if ms - last >= 250 || err.abs_diff(prev) > 12 {
            println!("{ms} ms: distance from final color {err}");
            last = ms;
            prev = err;
        }
    }
    let final_frames = samples
        .into_iter()
        .filter(|(ms, _)| *ms >= 1050)
        .collect::<Vec<_>>();
    assert!(final_frames.len() > 50, "Too few exposed desktop samples");
    let bad = final_frames.iter().filter(|(_, e)| *e > 15).count();
    println!(
        "{bad} mismatches in {} post-transition samples",
        final_frames.len()
    );
    assert_eq!(bad, 0, "Final desktop regressed after the fade");
}
