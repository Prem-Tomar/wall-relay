//! Explicitly opt in to a real wallpaper change on one named monitor.
//! Sample both a flat color and fine edges while IDesktopWallpaper blocks
//! the application thread. A solid color alone hides resampling changes.
use super::*;
use std::{fs, thread};
use windows::Win32::{
    Foundation::POINT,
    Graphics::{Dwm::DwmFlush, Gdi::*},
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const BEFORE: [u8; 3] = [40, 74, 178];
const AFTER: [u8; 3] = [48, 152, 82];
const WIDTH: usize = 64;
type Strip = [[u8; 3]; WIDTH];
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
// Inspect one row on the desktop only. Keep no screenshots or pixel logs.
fn strip(origin: POINT) -> Option<Strip> {
    if !(0..WIDTH).all(|dx| {
        exposed(POINT {
            x: origin.x + dx as i32,
            y: origin.y,
        })
    }) {
        return None;
    }
    unsafe {
        let dc = GetDC(None);
        let scratch = CreateCompatibleDC(Some(dc));
        let w = WIDTH as i32;
        let bitmap = CreateCompatibleBitmap(dc, w, 1);
        let old = SelectObject(scratch, bitmap.into());
        let copied = BitBlt(
            scratch,
            0,
            0,
            w,
            1,
            Some(dc),
            origin.x,
            origin.y,
            SRCCOPY | CAPTUREBLT,
        )
        .is_ok();
        SelectObject(scratch, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: 1,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = [[0u8; 4]; WIDTH];
        let ok = copied
            && GetDIBits(
                dc,
                bitmap,
                0,
                1,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            ) == 1;
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(scratch);
        let _ = ReleaseDC(None, dc);
        ok.then(|| pixels.map(|[b, g, r, _]| [r, g, b]))
    }
}

// Pick a detailed area from the wallpaper file before sampling the desktop.
fn photo_points(screen: &Display) -> Vec<POINT> {
    let image = platform::scaled(&screen.desktop, screen.width.max(screen.height)).unwrap();
    println!(
        "Source resolution {:?}",
        platform::dimensions(&screen.desktop).unwrap()
    );
    let mut candidates = Vec::new();
    for (y, row) in image
        .rgba
        .chunks_exact(image.w as usize * 4)
        .enumerate()
        .step_by(8)
    {
        for (i, band) in row.chunks_exact(WIDTH * 4).enumerate() {
            let contrast: u32 = band
                .chunks_exact(4)
                .map(|p| p[1])
                .zip(band.chunks_exact(4).skip(1).map(|p| p[1]))
                .map(|(a, b)| u32::from(a.abs_diff(b)))
                .sum();
            let x = (i * WIDTH) as u32 * screen.width / image.w;
            if x + WIDTH as u32 <= screen.width {
                candidates.push((
                    contrast,
                    POINT {
                        x: screen.x as i32 + x as i32,
                        y: screen.y as i32 + (y as u32 * screen.height / image.h) as i32,
                    },
                ));
            }
        }
    }
    candidates.sort_unstable_by_key(|c| std::cmp::Reverse(c.0));
    candidates.into_iter().map(|c| c.1).collect()
}
fn difference(a: Strip, b: Strip) -> u8 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| error(a, b))
        .max()
        .unwrap()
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
    let current = std::env::var_os("WALLRELAY_HANDOFF_CURRENT").is_some();
    for (path, [r, g, b]) in restore.files.iter().zip([BEFORE, AFTER]) {
        if current && path == &restore.files[1] {
            continue;
        }
        let scale = if path == &restore.files[1] { 2 } else { 1 };
        let mut image =
            tiny_skia::Pixmap::new(screen.width * scale, screen.height * scale).unwrap();
        image.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        if scale == 2 {
            for row in image.data_mut().chunks_exact_mut(screen.width as usize * 8) {
                for block in row.chunks_exact_mut(128 * 4) {
                    for x in [64, 65, 66, 69, 70, 71, 72] {
                        block[x * 4..x * 4 + 4].copy_from_slice(&[224, 245, 230, 255]);
                    }
                }
            }
        }
        image.save_png(path).unwrap();
    }
    let points = if current {
        photo_points(&screen)
    } else {
        (1..=12)
            .flat_map(|x| (1..=12).map(move |y| (x, y)))
            .map(|(x, y)| POINT {
                x: screen.x as i32 + (screen.width as i32 * x / 13 / 64) * 64,
                y: screen.y as i32 + screen.height as i32 * y / 13,
            })
            .filter(|p| p.x + WIDTH as i32 <= screen.x as i32 + screen.width as i32)
            .collect()
    };
    let [before, after] = &restore.files;
    let after = if current { &restore.original } else { after };
    assert!(
        points.iter().any(|&p| exposed(p)),
        "Expose part of the selected desktop first"
    );
    assert!(platform::wallpaper_selected(&screen.key, &restore.original));
    println!("Testing {name}, {} x {}", screen.width, screen.height);
    platform::apply(&screen.key, before).unwrap();
    screen.desktop = before.clone();
    thread::sleep(Duration::from_millis(1600));
    let point = points
        .into_iter()
        .find(|&p| strip(p).is_some_and(|s| difference(s, [BEFORE; WIDTH]) < 12))
        .expect("No exposed test color");
    let mut profile = Profile {
        transition_ms: 3000,
        ..Default::default()
    };
    let effect =
        Effect::prepare(&screen, after, &profile, true, Image::default(), None, None).unwrap();
    assert!(!effect.staged() && effect.outgoing().is_some());
    assert!(platform::wallpaper_selected(&screen.key, before));
    assert!(
        difference(strip(point).unwrap(), [BEFORE; WIDTH]) < 12,
        "New image flashed during staging"
    );
    let mut effects = Effects::default();
    let start = Instant::now();
    let limit = Duration::from_secs(7);
    let observer = thread::spawn(move || {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let mut samples = vec![];
        while start.elapsed() < limit {
            unsafe {
                let _ = DwmFlush();
            }
            if let Some(pixels) = strip(point) {
                samples.push((start.elapsed().as_millis(), pixels));
            }
            thread::sleep(Duration::from_millis(2));
        }
        samples
    });
    let mut player = crate::playback::Playback::default();
    player
        .apply(&screen, &mut profile, after, true, !effect.staged())
        .unwrap();
    effects.start(&screen.key, Some(effect));
    let animation = effects.active[&screen.key]
        .start
        .duration_since(start)
        .as_millis();
    println!("Requested the native wallpaper before the fade at {animation} ms");
    while !effects.active.is_empty() {
        effects.tick(std::slice::from_ref(&screen), None).unwrap();
        thread::sleep(Duration::from_millis(12));
    }
    assert!(effects.settling.is_empty(), "Unexpected second transition");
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
    let reference = samples.last().unwrap().1;
    if !current {
        assert!(error(reference[0], AFTER) < 12);
        assert!(
            reference.iter().any(|&p| error(p, AFTER) > 90),
            "Test edges missing"
        );
    }
    assert!(difference(reference, [BEFORE; WIDTH]) > 40);
    let mut last = 0;
    let mut previous = u8::MAX;
    let mut intermediate = 0;
    let initial = difference(reference, [BEFORE; WIDTH]);
    let mut final_frames = Vec::new();
    for (ms, pixels) in samples {
        let delta = difference(pixels, reference);
        if ms - last >= 250 {
            println!("{ms} ms: distance from native desktop {delta}");
            last = ms;
        }
        if ms <= animation + 75 {
            assert!(
                difference(pixels, [BEFORE; WIDTH]) < 12,
                "New image appeared before the fade"
            );
        }
        assert!(
            delta <= previous.saturating_add(6),
            "Fade reversed at {ms} ms"
        );
        previous = delta;
        if delta > initial / 4 && delta < initial - initial / 4 {
            intermediate += 1;
        }
        if ms >= animation + u128::from(profile.transition_ms) + 50 {
            final_frames.push(delta);
        }
    }
    assert!(intermediate >= 5, "Missing intermediate fade frames");
    assert!(final_frames.len() > 50, "Too few exposed desktop samples");
    let bad = final_frames.iter().filter(|&&e| e > 6).count();
    println!(
        "{bad} mismatches in {} post-transition samples, peak difference {}",
        final_frames.len(),
        final_frames.iter().max().unwrap()
    );
    assert_eq!(bad, 0, "Final desktop regressed after the fade");
}
