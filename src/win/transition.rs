//! Animated, non-interactive children of the desktop. Some Explorer
//! versions paint a fully opaque wallpaper in the same view as the icons.
//! Keep the animation above that view, with holes over the desktop items.
use super::{desktop, imaging, take_string};
use crate::{
    library::{Display, Fit},
    transitions::Frame,
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Accessibility::{AccessibleObjectFromWindow, IAccessible},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, Interface, w},
};

pub fn animations_enabled() -> bool {
    let mut enabled = BOOL::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            Default::default(),
        )
        .is_ok()
            && enabled.as_bool()
    }
}

// The icon view can move into a WorkerW on older versions of Explorer.
// Only accept a desktop host belonging to the shell process.
fn host() -> Option<(HWND, HWND)> {
    unsafe {
        let shell = GetShellWindow();
        if shell.is_invalid() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(shell, Some(&mut pid));
        let mut parent = shell;
        let mut worker = None;
        loop {
            let mut owner = 0;
            GetWindowThreadProcessId(parent, Some(&mut owner));
            if pid != 0
                && pid == owner
                && IsWindowVisible(parent).as_bool()
                && let Ok(icons) = FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), None)
            {
                return Some((parent, icons));
            }
            parent = FindWindowExW(None, worker, w!("WorkerW"), None).ok()?;
            worker = Some(parent);
        }
    }
}

struct Region(HRGN);
impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
impl Region {
    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Option<Self> {
        let r = unsafe { CreateRectRgn(left, top, right, bottom) };
        (!r.is_invalid()).then(|| Self(r))
    }
    fn apply(self, window: HWND, icons: Option<&Region>) {
        unsafe {
            if let Some(icons) = icons {
                CombineRgn(Some(self.0), Some(self.0), Some(icons.0), RGN_DIFF);
            }
            if SetWindowRgn(window, Some(self.0), true) != 0 {
                // Ownership moved to the window.
                std::mem::forget(self);
            }
        }
    }
}

// Query only item bounds, never labels, file paths or screen contents.
// Use the same cutouts for the first frame and every subsequent wipe.
fn desktop_items(icons: HWND, origin: POINT, width: i32, height: i32) -> Option<Region> {
    unsafe {
        let list = FindWindowExW(Some(icons), None, w!("SysListView32"), None).ok()?;
        if !IsWindowVisible(list).as_bool() {
            return None;
        }
        let mut ptr = std::ptr::null_mut();
        AccessibleObjectFromWindow(list, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut ptr)
            .ok()?;
        if ptr.is_null() {
            return None;
        }
        let items = IAccessible::from_raw(ptr);
        let count = items.accChildCount().ok()?;
        let mut cutouts: Option<Region> = None;
        for id in 1..=count {
            let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
            if items
                .accLocation(&mut x, &mut y, &mut w, &mut h, &id.into())
                .is_err()
                || w <= 0
                || h <= 0
            {
                continue;
            }
            let x = x - origin.x;
            let y = y - origin.y;
            if x >= width || y >= height || x + w <= 0 || y + h <= 0 {
                continue;
            }
            let item = Region::rect(x, y, x + w, y + h)?;
            if let Some(all) = &cutouts {
                CombineRgn(Some(all.0), Some(all.0), Some(item.0), RGN_OR);
            } else {
                cutouts = Some(item);
            }
        }
        cutouts
    }
}
struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

fn destination(fit: Fit, (w, h): (i32, i32), (iw, ih): (i32, i32)) -> (i32, i32, i32, i32) {
    let sx = w as f64 / iw as f64;
    let sy = h as f64 / ih as f64;
    let scale = match fit {
        Fit::Fill => sx.max(sy),
        Fit::Contain => sx.min(sy),
        Fit::Center => 1.,
        _ => return (0, 0, w, h),
    };
    let dw = (iw as f64 * scale).round().max(1.) as i32;
    let dh = (ih as f64 * scale).round().max(1.) as i32;
    ((w - dw) / 2, (h - dh) / 2, dw, dh)
}

fn render(path: &Path, fit: Fit, w: i32, h: i32, background: COLORREF) -> Option<Bitmap> {
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 34_000_000 {
        return None;
    }
    let native = imaging::dimensions(path)?;
    let photo = imaging::backdrop(path, w.max(h) as u32)?;
    let bitmap = allocate(w, h)?;
    paint(bitmap.0, &photo, native, fit, (w, h), background, false).then_some(bitmap)
}

fn allocate(w: i32, h: i32) -> Option<Bitmap> {
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 34_000_000 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let bitmap = Bitmap(CreateCompatibleBitmap(screen, w, h));
        let _ = ReleaseDC(None, screen);
        if bitmap.0.is_invalid() {
            return None;
        }
        Some(bitmap)
    }
}

// Paint the STATIC control's own backing bitmap so a repaint also preserves
// the last video frame while the player is paused or hidden by another app.
fn paint(
    bitmap: HBITMAP,
    photo: &imaging::Pixels,
    native: (u32, u32),
    fit: Fit,
    (w, h): (i32, i32),
    background: COLORREF,
    video: bool,
) -> bool {
    let tile = matches!(fit, Fit::Tile);
    let (iw, ih) = (photo.w as i32, photo.h as i32);
    let (ow, oh) = (native.0 as i32, native.1 as i32);
    let (x, y, dw, dh) = destination(fit, (w, h), (ow, oh));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: iw,
            biHeight: -ih,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return false;
        }
        let initial = SelectObject(dc, bitmap.into());
        if !video || matches!(fit, Fit::Contain | Fit::Center) {
            let brush = CreateSolidBrush(background);
            FillRect(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                },
                brush,
            );
            let _ = DeleteObject(brush.into());
        }
        SetStretchBltMode(dc, if video { COLORONCOLOR } else { HALFTONE });
        let _ = SetBrushOrgEx(dc, 0, 0, None);
        let draw = |x, y, dw, dh| {
            StretchDIBits(
                dc,
                x,
                y,
                dw,
                dh,
                0,
                0,
                iw,
                ih,
                Some(photo.rgba.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            ) > 0
        };
        let painted = if tile {
            // Grow the painted area exponentially, even for tiny patterns.
            let mut ok = draw(0, 0, ow, oh);
            let mut u = ow;
            let mut v = oh;
            while ok && u < w {
                ok = BitBlt(dc, u, 0, u.min(w - u), v.min(h), Some(dc), 0, 0, SRCCOPY).is_ok();
                u *= 2;
            }
            while ok && v < h {
                ok = BitBlt(dc, 0, v, w, v.min(h - v), Some(dc), 0, 0, SRCCOPY).is_ok();
                v *= 2;
            }
            ok
        } else {
            draw(x, y, dw, dh)
        };
        SelectObject(dc, initial);
        let _ = DeleteDC(dc);
        painted
    }
}

pub struct Cover {
    window: HWND,
    bitmap: Bitmap,
    cutouts: RefCell<Option<Region>>,
    parent: HWND,
    icons: HWND,
    width: i32,
    height: i32,
}

impl Cover {
    pub fn new(screen: &Display, next: &Path) -> Option<Self> {
        let (parent, icons) = host()?;
        let desktop = desktop().ok()?;
        let id = HSTRING::from(&screen.key);
        let fit = super::image_fit(&screen.key)?;
        if fit == Fit::Span {
            return None;
        }
        unsafe {
            let previous = PathBuf::from(take_string(desktop.GetWallpaper(&id).ok()?));
            if previous == next || previous != screen.desktop {
                return None;
            }
            let rect = desktop.GetMonitorRECT(&id).ok()?;
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            let mut origin = POINT {
                x: rect.left,
                y: rect.top,
            };
            ScreenToClient(parent, &mut origin).ok().ok()?;
            let bitmap = render(
                &previous,
                fit,
                w,
                h,
                desktop.GetBackgroundColor().unwrap_or_default(),
            )?;
            Self::attach(parent, icons, origin, w, h, bitmap, None)
        }
    }

    // Insert the new bitmap directly below the current desktop layer. Creating
    // it at HWND_TOP, even briefly, exposes it before the first fade frame.
    pub fn stage(&self, screen: &Display, path: &Path) -> Option<Self> {
        let fit = super::image_fit(&screen.key)?;
        if fit == Fit::Span || !self.ready() {
            return None;
        }
        let background = unsafe { desktop().ok()?.GetBackgroundColor().unwrap_or_default() };
        let bitmap = render(path, fit, self.width, self.height, background)?;
        let mut origin = POINT::default();
        unsafe {
            ClientToScreen(self.window, &mut origin).ok().ok()?;
            ScreenToClient(self.parent, &mut origin).ok().ok()?;
        }
        Self::attach(
            self.parent,
            self.icons,
            origin,
            self.width,
            self.height,
            bitmap,
            Some(self),
        )
    }

    pub fn video(
        screen: &Display,
        pixels: &imaging::Pixels,
        fit: Fit,
        below: Option<&Self>,
    ) -> Option<Self> {
        let (parent, icons) = host()?;
        let desktop = desktop().ok()?;
        let id = HSTRING::from(&screen.key);
        let rect = unsafe { desktop.GetMonitorRECT(&id).ok()? };
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let mut origin = POINT {
            x: rect.left,
            y: rect.top,
        };
        unsafe {
            ScreenToClient(parent, &mut origin).ok().ok()?;
        }
        let bitmap = allocate(w, h)?;
        if !Self::video_bitmap(bitmap.0, (w, h), pixels, fit) {
            return None;
        }
        Self::attach(parent, icons, origin, w, h, bitmap, below)
    }

    fn video_bitmap(bitmap: HBITMAP, size: (i32, i32), pixels: &imaging::Pixels, fit: Fit) -> bool {
        let mut data = pixels.rgba.clone();
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 0;
        }
        let bgra = imaging::Pixels {
            w: pixels.w,
            h: pixels.h,
            rgba: data,
        };
        // Video is scoped to one monitor, including when Windows spans photos.
        let fit = if fit == Fit::Span { Fit::Fill } else { fit };
        paint(
            bitmap,
            &bgra,
            (pixels.w, pixels.h),
            fit,
            size,
            COLORREF(0),
            true,
        )
    }
    pub fn show_video(&self, pixels: &imaging::Pixels, fit: Fit) -> bool {
        if !self.ready() {
            return false;
        }
        unsafe {
            let displayed = SendMessageW(
                self.window,
                STM_GETIMAGE,
                Some(WPARAM(IMAGE_BITMAP.0 as usize)),
                None,
            );
            if displayed.0 == 0
                || !Self::video_bitmap(
                    HBITMAP(displayed.0 as _),
                    (self.width, self.height),
                    pixels,
                    fit,
                )
            {
                return false;
            }
            let _ = InvalidateRect(Some(self.window), None, false);
            let _ = UpdateWindow(self.window);
        }
        true
    }
    pub fn present(&self) {
        if self.ready() {
            unsafe {
                let _ = UpdateWindow(self.window);
                let _ = GdiFlush();
                let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            }
        }
    }

    fn raise(&self) {
        unsafe {
            let _ = SetWindowPos(
                self.window,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }

    fn attach(
        parent: HWND,
        icons: HWND,
        origin: POINT,
        width: i32,
        height: i32,
        bitmap: Bitmap,
        below: Option<&Self>,
    ) -> Option<Self> {
        unsafe {
            let after = match below {
                Some(upper) if upper.parent == parent && upper.ready() => upper.window,
                Some(_) => return None,
                None => HWND_TOP,
            };
            let mut offset = origin;
            ClientToScreen(parent, &mut offset).ok().ok()?;
            let cutouts = desktop_items(icons, offset, width, height);
            // SS_BITMAP. The control and bitmap have exactly the monitor size.
            let window = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_NOPARENTNOTIFY,
                w!("STATIC"),
                None,
                WS_CHILD | WS_DISABLED | WINDOW_STYLE(0x000e),
                origin.x,
                origin.y,
                width,
                height,
                Some(parent),
                None,
                None,
                None,
            )
            .ok()?;
            let cover = Self {
                window,
                bitmap,
                parent,
                icons,
                cutouts: RefCell::new(cutouts),
                width,
                height,
            };
            SendMessageW(
                window,
                STM_SETIMAGE,
                Some(WPARAM(IMAGE_BITMAP.0 as usize)),
                Some(LPARAM(cover.bitmap.0.0 as isize)),
            );
            SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA).ok()?;
            if cover.cutouts.borrow().is_some() {
                Region::rect(0, 0, width, height)?.apply(window, cover.cutouts.borrow().as_ref());
            }
            // HWND_TOP is scoped to siblings by WS_CHILD. It cannot put
            // the animation above app windows or the taskbar.
            SetWindowPos(
                window,
                Some(after),
                origin.x,
                origin.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .ok()?;
            let _ = UpdateWindow(window);
            Some(cover)
        }
    }

    // A clip can outlive a rearrangement of the desktop icons. Refresh
    // their bounds at a low frequency, including while the clip is paused.
    pub fn refresh_icons(&self) {
        if !self.ready() {
            return;
        }
        let mut origin = POINT::default();
        if !unsafe { ClientToScreen(self.window, &mut origin) }.as_bool() {
            return;
        }
        let current = desktop_items(self.icons, origin, self.width, self.height);
        let mut old = self.cutouts.borrow_mut();
        match (&*old, &current) {
            (None, None) => return,
            (Some(a), Some(b)) if unsafe { EqualRgn(a.0, b.0) }.as_bool() => return,
            _ => {}
        }
        if let Some(region) = Region::rect(0, 0, self.width, self.height) {
            region.apply(self.window, current.as_ref());
            *old = current;
        }
    }

    pub(crate) fn ready(&self) -> bool {
        unsafe {
            if !IsWindow(Some(self.window)).as_bool()
                || GetParent(self.window).ok() != Some(self.parent)
            {
                return false;
            }
            // SetWallpaper can reorder the desktop children after the
            // cover is first shown. Move only our own child if needed.
            let mut sibling = self.window;
            for _ in 0..64 {
                let Ok(prev) = GetWindow(sibling, GW_HWNDPREV) else {
                    break;
                };
                if prev == self.icons {
                    self.raise();
                    break;
                }
                sibling = prev;
            }
            true
        }
    }

    pub fn show_cards(&self, pic: &tiny_skia::Pixmap) {
        let (w, h) = (pic.width() as i32, pic.height() as i32);
        let mut bgra = pic.data().to_vec();
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            if !self.ready() {
                return;
            }
            let dc = GetDC(Some(self.window));
            if dc.is_invalid() {
                return;
            }
            SetStretchBltMode(dc, COLORONCOLOR);
            StretchDIBits(
                dc,
                0,
                0,
                self.width,
                self.height,
                0,
                0,
                w,
                h,
                Some(bgra.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            let _ = ReleaseDC(Some(self.window), dc);
        }
    }

    pub fn reveal(&self, frame: &Frame) {
        unsafe {
            if !self.ready() {
                return;
            }
            if !frame.counts.is_empty() {
                let points: Vec<_> = frame
                    .points
                    .iter()
                    .map(|[x, y]| POINT {
                        x: (self.width as f32 * x).round() as i32,
                        y: (self.height as f32 * y).round() as i32,
                    })
                    .collect();
                let region = CreatePolyPolygonRgn(points.as_ptr(), &frame.counts, ALTERNATE);
                if !region.is_invalid() {
                    Region(region).apply(self.window, self.cutouts.borrow().as_ref());
                }
            } else {
                let alpha = (255. * frame.alpha).round() as u8;
                let _ = SetLayeredWindowAttributes(self.window, COLORREF(0), alpha, LWA_ALPHA);
            }
        }
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        unsafe {
            if !IsWindow(Some(self.window)).as_bool() {
                return;
            }
            // A visible STATIC can repaint its empty background synchronously
            // when STM_SETIMAGE detaches the bitmap.
            let _ = ShowWindow(self.window, SW_HIDE);
            let old = SendMessageW(
                self.window,
                STM_SETIMAGE,
                Some(WPARAM(IMAGE_BITMAP.0 as usize)),
                Some(LPARAM(0)),
            );
            let _ = DestroyWindow(self.window);
            // STATIC may create a private copy for an alpha bitmap.
            if old.0 != 0 && old.0 != self.bitmap.0.0 as isize {
                let _ = DeleteObject(HGDIOBJ(old.0 as _));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{Graphics::Dwm::DwmFlush, UI::HiDpi::*};

    const BLUE: [u8; 3] = [45, 130, 208];
    const GREEN: [u8; 3] = [48, 195, 117];

    fn patch(host: HWND, icons: HWND, pt: POINT, color: [u8; 3], below: Option<&Cover>) -> Cover {
        unsafe {
            let dc = GetDC(None);
            let bitmap = Bitmap(CreateCompatibleBitmap(dc, 24, 16));
            let _ = ReleaseDC(None, dc);
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.0.into());
            let [r, g, b] = color;
            let brush = CreateSolidBrush(COLORREF(u32::from_le_bytes([r, g, b, 0])));
            FillRect(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: 24,
                    bottom: 16,
                },
                brush,
            );
            let _ = DeleteObject(brush.into());
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            let mut origin = POINT {
                x: pt.x - 12,
                y: pt.y - 8,
            };
            ScreenToClient(host, &mut origin).ok().unwrap();
            Cover::attach(host, icons, origin, 24, 16, bitmap, below)
                .expect("Creating a desktop patch")
        }
    }
    // Compare only the known test colors within our small synthetic surface.
    fn check_patch(pt: POINT, left: [u8; 3], right: [u8; 3], label: &str) {
        unsafe {
            let _ = GdiFlush();
            let _ = DwmFlush();
            std::thread::sleep(std::time::Duration::from_millis(65));
            let dc = GetDC(None);
            let matches = |dx: i32, rgb: [u8; 3]| {
                let actual = GetPixel(dc, pt.x + dx, pt.y).0.to_le_bytes();
                rgb.into_iter().zip(actual).all(|(a, b)| a.abs_diff(b) < 16)
            };
            let ok = matches(-6, left) && matches(6, right);
            let _ = ReleaseDC(None, dc);
            assert!(ok, "{label} failed to reach the monitor");
            println!("{label} visible");
        }
    }
    #[test]
    #[ignore = "briefly draws test colors on exposed wallpaper"]
    fn visible_desktop_frames() {
        use crate::transitions::Transition;
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let (shell, icons) = host().expect("Missing Explorer host");
            let mut tested = 0;
            for screen in crate::platform::displays().unwrap() {
                let items = desktop_items(
                    icons,
                    POINT {
                        x: screen.x as i32,
                        y: screen.y as i32,
                    },
                    screen.width as i32,
                    screen.height as i32,
                );
                let point = (1..=18)
                    .flat_map(|x| (1..=18).map(move |y| (x, y)))
                    .find_map(|(i, j)| {
                        let (x, y) = (screen.width as i32 * i / 19, screen.height as i32 * j / 19);
                        let pt = POINT {
                            x: screen.x as i32 + x,
                            y: screen.y as i32 + y,
                        };
                        let rect = RECT {
                            left: x - 12,
                            top: y - 8,
                            right: x + 12,
                            bottom: y + 8,
                        };
                        (GetAncestor(WindowFromPoint(pt), GA_ROOT) == shell
                            && !items
                                .as_ref()
                                .is_some_and(|r| RectInRegion(r.0, &rect).as_bool()))
                        .then_some(pt)
                    });
                let Some(pt) = point else { continue };
                tested += 1;
                println!(
                    "{}: desktop surface, icon cutouts={}",
                    screen.name,
                    items.is_some()
                );
                let top = patch(shell, icons, pt, GREEN, None);
                check_patch(pt, GREEN, GREEN, "Initial desktop frame");
                let base = patch(shell, icons, pt, BLUE, Some(&top));
                top.present();
                check_patch(pt, GREEN, GREEN, "Outgoing slideshow frame");
                for (t, expected) in [
                    (0., GREEN),
                    (0.25, [47, 179, 140]),
                    (0.5, [47, 163, 163]),
                    (0.75, [46, 146, 185]),
                    (1., BLUE),
                ] {
                    top.reveal(&Transition::Crossfade.frame(t, 1.5));
                    check_patch(pt, expected, expected, &format!("Fade {:.0}%", t * 100.));
                }
                drop(top);
                base.present();
                check_patch(pt, BLUE, BLUE, "Revealed wallpaper");
                let wipe = patch(shell, icons, pt, GREEN, None);
                wipe.reveal(&Transition::WipeLeft.frame(0.5, 1.5));
                check_patch(pt, GREEN, BLUE, "Partial wipe");
                drop(wipe);
                let mut card = tiny_skia::Pixmap::new(12, 8).unwrap();
                for [r, g, b] in [[168, 77, 201], GREEN] {
                    card.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
                    base.show_cards(&card);
                    check_patch(pt, [r, g, b], [r, g, b], "Collage card");
                }
                for [r, g, b] in [BLUE, GREEN] {
                    let pixels = imaging::Pixels {
                        w: 12,
                        h: 8,
                        rgba: [r, g, b, 255].repeat(96),
                    };
                    assert!(base.show_video(&pixels, Fit::Fill));
                    check_patch(pt, [r, g, b], [r, g, b], "Video frame");
                }
                if let Some(file) = std::env::var_os("WALLRELAY_VIDEO_FIXTURE") {
                    let mut decoder =
                        crate::platform::Decoder::open(Path::new(&file), 320).unwrap();
                    let mut verified = 0;
                    while let Some(frame) = decoder.next().unwrap() {
                        if verified == 1 && frame.at < 0.6 {
                            continue;
                        }
                        let offset = (64 * 320 + 140) * 4;
                        let sample = &frame.pixels.rgba[offset..offset + 4];
                        let pixels = imaging::Pixels {
                            w: 12,
                            h: 8,
                            rgba: sample.repeat(96),
                        };
                        assert!(base.show_video(&pixels, Fit::Fill));
                        let expected = if verified == 0 {
                            [255, 0, 0]
                        } else {
                            [0, 128, 0]
                        };
                        check_patch(pt, expected, expected, "Decoded MP4 color");
                        verified += 1;
                        if verified == 2 {
                            break;
                        }
                    }
                    assert_eq!(verified, 2);
                }
                assert_eq!(GetAncestor(WindowFromPoint(pt), GA_ROOT), shell);
            }
            assert!(tested > 0, "Expose desktop space to test visibility");
        }
    }
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn check_wallpaper_host() {
        let (shell, icons) = host().expect("Desktop icon layer not found");
        unsafe {
            let dc = GetDC(None);
            let bitmap = Bitmap(CreateCompatibleBitmap(dc, 100, 60));
            let _ = ReleaseDC(None, dc);
            let cover = Cover::attach(
                shell,
                icons,
                POINT { x: -4096, y: -4096 },
                100,
                60,
                bitmap,
                None,
            )
            .expect("Unable to create desktop layer");
            let hwnd = cover.window;
            assert_eq!(GetParent(hwnd).unwrap(), shell);
            cover.refresh_icons();
            let p = imaging::Pixels {
                w: 8,
                h: 4,
                rgba: [220, 55, 15, 255].repeat(32),
            };
            assert!(cover.show_video(&p, Fit::Contain));
            let dc = GetDC(Some(hwnd));
            let center = GetPixel(dc, 50, 30).0.to_le_bytes();
            let edge = GetPixel(dc, 50, 2).0.to_le_bytes();
            let _ = ReleaseDC(Some(hwnd), dc);
            assert_eq!(center[..3], [220, 55, 15]);
            assert_eq!(edge[..3], [0, 0, 0]);
            cover.show_cards(&tiny_skia::Pixmap::new(100, 60).unwrap());
            cover.reveal(&crate::transitions::Transition::Crossfade.frame(0.5, 1.));
            cover.reveal(&crate::transitions::Transition::DiamondIn.frame(0.5, 1.));
            drop(cover);
            assert!(!IsWindow(Some(hwnd)).as_bool());
            println!(
                "animation={} shell={:x} icons={:x} wallpaper child={}",
                animations_enabled(),
                GetWindowLongW(shell, GWL_EXSTYLE),
                GetWindowLongW(icons, GWL_EXSTYLE),
                FindWindowExW(Some(shell), None, w!("WorkerW"), None).is_ok()
            );
        }
    }
    #[test]
    fn crop_and_letterbox_are_centered() {
        assert_eq!(
            destination(Fit::Fill, (160, 100), (160, 90)),
            (-9, 0, 178, 100)
        );
        assert_eq!(
            destination(Fit::Contain, (160, 100), (160, 90)),
            (0, 5, 160, 90)
        );
        assert_eq!(
            destination(Fit::Stretch, (160, 100), (160, 90)),
            (0, 0, 160, 100)
        );
        assert_eq!(
            destination(Fit::Center, (160, 100), (96, 60)),
            (32, 20, 96, 60)
        );
    }
}
