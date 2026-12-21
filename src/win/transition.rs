//! A short-lived, non-interactive child behind Explorer's icon view. Paint
//! only the previous wallpaper, never a screenshot or a top-level overlay.
use super::{desktop, imaging, take_string};
use crate::{
    library::{Display, Fit},
    transitions::Frame,
};
use std::path::{Path, PathBuf};
use windows::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::{BOOL, HSTRING, w},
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

// Avoid sending private shell commands, moving Explorer windows or creating
// a foreground window when a separate wallpaper surface isn't available.
fn host() -> Option<(HWND, HWND)> {
    unsafe {
        let shell = GetShellWindow();
        if shell.is_invalid() {
            return None;
        }
        let icons = FindWindowExW(Some(shell), None, w!("SHELLDLL_DefView"), None).ok()?;
        Some((shell, icons))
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
    let tile = matches!(fit, Fit::Tile);
    let native = imaging::dimensions(path)?;
    let photo = imaging::backdrop(path, w.max(h) as u32)?;
    let (iw, ih) = (photo.w as i32, photo.h as i32);
    let (ow, oh) = (i32::try_from(native.0).ok()?, i32::try_from(native.1).ok()?);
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
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let bitmap = Bitmap(CreateCompatibleBitmap(screen, w, h));
        let _ = ReleaseDC(None, screen);
        if bitmap.0.is_invalid() {
            return None;
        }
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let initial = SelectObject(dc, bitmap.0.into());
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
        SetStretchBltMode(dc, HALFTONE);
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
        painted.then_some(bitmap)
    }
}

pub struct Cover {
    window: HWND,
    bitmap: Bitmap,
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
            Self::attach(parent, icons, origin, w, h, bitmap)
        }
    }

    fn attach(
        parent: HWND,
        icons: HWND,
        origin: POINT,
        width: i32,
        height: i32,
        bitmap: Bitmap,
    ) -> Option<Self> {
        unsafe {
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
            SetWindowPos(
                window,
                Some(icons),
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
            if !IsWindow(Some(self.window)).as_bool() {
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
            if !IsWindow(Some(self.window)).as_bool() {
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
                // A successful call transfers region ownership to Windows.
                if !region.is_invalid() && SetWindowRgn(self.window, Some(region), true) == 0 {
                    let _ = DeleteObject(region.into());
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
    #[test]
    #[ignore = "requires an interactive Windows desktop"]
    fn check_wallpaper_host() {
        let (shell, icons) = host().expect("Desktop icon layer not found");
        unsafe {
            let dc = GetDC(None);
            let bitmap = Bitmap(CreateCompatibleBitmap(dc, 100, 60));
            let _ = ReleaseDC(None, dc);
            let cover = Cover::attach(shell, icons, POINT { x: -4096, y: -4096 }, 100, 60, bitmap)
                .expect("Unable to create desktop layer");
            let hwnd = cover.window;
            assert_eq!(GetParent(hwnd).unwrap(), shell);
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
