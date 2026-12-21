//! AppKit and ImageIO bindings. Only the media readers may run off the main thread.
use crate::{
    library::{Display, Fit},
    transitions::Frame,
};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};

unsafe extern "C" {
    fn wr_free(ptr: *mut c_void);
    fn wr_displays() -> *mut c_char;
    fn wr_change(layout: *const c_char, persist: bool) -> *mut c_char;
    fn wr_identify(show: bool);
    fn wr_escape() -> bool;
    fn wr_pick(folders: bool, multiple: bool) -> *mut c_char;
    fn wr_dimensions(file: *const c_char, w: *mut u32, h: *mut u32) -> bool;
    fn wr_thumb(file: *const c_char, limit: u32, w: *mut u32, h: *mut u32) -> *mut u8;
    fn wr_set(key: *const c_char, file: *const c_char) -> *mut c_char;
    fn wr_fit(key: *const c_char) -> i32;
    fn wr_change_fit(key: *const c_char, fit: i32) -> *mut c_char;
    fn wr_animations_enabled() -> bool;
    fn wr_cover(key: *const c_char, path: *const c_char, below: *mut c_void) -> *mut c_void;
    fn wr_cover_frame(
        window: *mut c_void,
        alpha: f32,
        points: *const f32,
        counts: *const i32,
        len: usize,
    );
    fn wr_cards(window: *mut c_void, pixels: *const u8, w: u32, h: u32, fit: i32) -> bool;
    fn wr_cover_show(window: *mut c_void, below: *mut c_void);
    fn wr_video_size(file: *const c_char, w: *mut u32, h: *mut u32) -> bool;
    fn wr_video_open(file: *const c_char, w: u32, h: u32) -> *mut c_void;
    fn wr_video_read(
        reader: *mut c_void,
        rgba: *mut u8,
        w: u32,
        h: u32,
        at: *mut f64,
        duration: *mut f64,
    ) -> i32;
    fn wr_video_drop(reader: *mut c_void);
    fn wr_cover_drop(window: *mut c_void);
    fn wr_login_enabled() -> bool;
    fn wr_login(enable: bool) -> *mut c_char;
    fn wr_watch(paths: *const c_char);
    fn wr_gpu() -> bool;
    fn wr_reopen();
    fn wr_activate();
    fn wr_background();
    fn wr_install(test: bool);
    fn wr_update_menu(paused: bool, enabled: bool);
    fn wr_dark() -> bool;
    fn arc4random_uniform(limit: u32) -> u32;
}

fn take(ptr: *mut c_char) -> String {
    assert!(!ptr.is_null());
    // All strings returned by the bridge are owned copies allocated with strdup.
    unsafe {
        let value = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        wr_free(ptr.cast());
        value
    }
}
fn result(ptr: *mut c_char) -> Result<(), String> {
    if ptr.is_null() {
        Ok(())
    } else {
        Err(take(ptr))
    }
}
pub fn displays() -> Result<Vec<Display>, String> {
    let data = take(unsafe { wr_displays() });
    serde_json::from_str(&data).map_err(|e| format!("Reading displays: {e}"))
}
pub fn pick(folders: bool, multiple: bool) -> Vec<PathBuf> {
    let data = take(unsafe { wr_pick(folders, multiple) });
    serde_json::from_str(&data).unwrap_or_default()
}
pub fn dimensions(path: &Path) -> Option<(u32, u32)> {
    let file = CString::new(path.to_str()?).ok()?;
    let (mut w, mut h) = (0, 0);
    let read = if crate::video::is_video(path) {
        wr_video_size
    } else {
        wr_dimensions
    };
    unsafe { read(file.as_ptr(), &mut w, &mut h) }.then_some((w, h))
}
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}
pub fn thumb(path: &Path) -> Option<Pixels> {
    scaled(path, 800)
}
pub fn scaled(path: &Path, limit: u32) -> Option<Pixels> {
    if crate::video::is_video(path) {
        return crate::video::poster(path, limit);
    }
    let file = CString::new(path.to_str()?).ok()?;
    let (mut w, mut h) = (0, 0);
    unsafe {
        let data = wr_thumb(file.as_ptr(), limit, &mut w, &mut h);
        if data.is_null() {
            return None;
        }
        let rgba = std::slice::from_raw_parts(data, (w * h * 4) as usize).to_vec();
        wr_free(data.cast());
        Some(Pixels { w, h, rgba })
    }
}
pub fn apply(key: &str, path: &Path) -> Result<(), String> {
    let key = CString::new(key).unwrap();
    let path = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    result(unsafe { wr_set(key.as_ptr(), path.as_ptr()) })
}
pub fn image_fit(key: &str) -> Option<Fit> {
    let key = CString::new(key).ok()?;
    Fit::ALL
        .get(unsafe { wr_fit(key.as_ptr()) } as usize)
        .copied()
}
pub fn set_fit(key: &str, fit: Fit) -> Result<(), String> {
    let key = CString::new(key).map_err(|e| e.to_string())?;
    result(unsafe { wr_change_fit(key.as_ptr(), fit as i32) })
}
pub fn animations_enabled() -> bool {
    unsafe { wr_animations_enabled() }
}
pub struct Decoder {
    handle: *mut c_void,
    w: u32,
    h: u32,
    origin: Option<f64>,
}
impl Decoder {
    pub fn open(path: &Path, limit: u32) -> Option<Self> {
        let (w, h) = dimensions(path)?;
        let (w, h) = crate::video::scaled_size(w, h, limit);
        let file = CString::new(path.to_str()?).ok()?;
        let handle = unsafe { wr_video_open(file.as_ptr(), w, h) };
        (!handle.is_null()).then(|| Self {
            handle,
            w,
            h,
            origin: None,
        })
    }
    pub fn next(&mut self) -> Result<Option<crate::video::Frame>, String> {
        let (w, h) = (self.w, self.h);
        let mut rgba = vec![0; (w * h * 4) as usize];
        let (mut at, mut duration) = (0., 0.);
        let status =
            unsafe { wr_video_read(self.handle, rgba.as_mut_ptr(), w, h, &mut at, &mut duration) };
        match status {
            0 => Ok(None),
            1 => Ok(Some(crate::video::Frame {
                pixels: Pixels { w, h, rgba },
                at: (at - *self.origin.get_or_insert(at)).max(0.),
                duration: if duration.is_finite() && duration > 0. {
                    duration
                } else {
                    1. / 30.
                },
            })),
            _ => Err("Could not read the next video frame.".into()),
        }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { wr_video_drop(self.handle) }
    }
}
pub struct Cover(*mut c_void);
impl Cover {
    pub fn new(screen: &Display, _next: &Path) -> Option<Self> {
        let key = CString::new(screen.key.as_str()).ok()?;
        let path = CString::new(screen.desktop.to_str()?).ok()?;
        let ptr = unsafe { wr_cover(key.as_ptr(), path.as_ptr(), std::ptr::null_mut()) };
        (!ptr.is_null()).then(|| Self(ptr))
    }
    pub fn reveal(&self, frame: &Frame) {
        unsafe {
            wr_cover_frame(
                self.0,
                frame.alpha,
                frame.points.as_ptr().cast(),
                frame.counts.as_ptr(),
                frame.counts.len(),
            )
        }
    }
    pub fn show_cards(&self, pic: &tiny_skia::Pixmap) {
        unsafe {
            wr_cards(
                self.0,
                pic.data().as_ptr(),
                pic.width(),
                pic.height(),
                Fit::Stretch as i32,
            );
        }
    }
    pub fn stage(&self, screen: &Display, path: &Path) -> Option<Self> {
        let key = CString::new(screen.key.as_str()).ok()?;
        let path = CString::new(path.to_str()?).ok()?;
        let ptr = unsafe { wr_cover(key.as_ptr(), path.as_ptr(), self.0) };
        (!ptr.is_null()).then(|| Self(ptr))
    }
    pub fn video(screen: &Display, p: &Pixels, fit: Fit, below: Option<&Self>) -> Option<Self> {
        let key = CString::new(screen.key.as_str()).ok()?;
        let ptr = unsafe { wr_cover(key.as_ptr(), std::ptr::null(), std::ptr::null_mut()) };
        if ptr.is_null() {
            return None;
        }
        let cover = Self(ptr);
        if !cover.show_video(p, fit) {
            return None;
        }
        unsafe { wr_cover_show(cover.0, below.map_or(std::ptr::null_mut(), |upper| upper.0)) };
        Some(cover)
    }
    pub fn present(&self) {
        unsafe { wr_cover_show(self.0, std::ptr::null_mut()) }
    }
    pub fn show_video(&self, p: &Pixels, fit: Fit) -> bool {
        unsafe { wr_cards(self.0, p.rgba.as_ptr(), p.w, p.h, fit as i32) }
    }
}
impl Drop for Cover {
    fn drop(&mut self) {
        unsafe { wr_cover_drop(self.0) }
    }
}
pub fn watch(paths: &[PathBuf]) {
    let list = CString::new(serde_json::to_string(paths).unwrap()).unwrap();
    unsafe { wr_watch(list.as_ptr()) }
}
pub fn login() -> bool {
    unsafe { wr_login_enabled() }
}
pub fn set_login(active: bool) -> Result<(), String> {
    result(unsafe { wr_login(active) })
}
pub fn gpu() -> bool {
    unsafe { wr_gpu() }
}
pub fn reopen() {
    unsafe { wr_reopen() }
}
pub fn activate(_: &slint::Window) {
    unsafe { wr_activate() }
}
pub fn background() {
    unsafe { wr_background() }
}
pub struct Session;
pub fn install(test: bool) -> Result<Session, String> {
    unsafe { wr_install(test) }
    Ok(Session)
}
pub fn menu(paused: bool, enabled: bool) {
    unsafe { wr_update_menu(paused, enabled) }
}
pub fn dark() -> bool {
    unsafe { wr_dark() }
}
pub fn random(limit: usize) -> usize {
    unsafe { arc4random_uniform(limit as u32) as usize }
}

pub struct Transaction {
    before: Option<CString>,
    after: CString,
}
impl Transaction {
    pub fn begin(draft: &crate::layout::Layout) -> Result<Self, String> {
        let encode = |layout: &crate::layout::Layout| {
            CString::new(serde_json::to_vec(layout).unwrap()).unwrap()
        };
        let before = Some(encode(&crate::layout::current(&displays()?)));
        let after = encode(draft);
        result(unsafe { wr_change(after.as_ptr(), false) })?;
        Ok(Self { before, after })
    }
    pub fn keep(&mut self) -> Result<(), String> {
        result(unsafe { wr_change(self.after.as_ptr(), true) })?;
        self.before = None;
        Ok(())
    }
    pub fn revert(&mut self) -> Result<(), String> {
        if let Some(b) = &self.before {
            result(unsafe { wr_change(b.as_ptr(), false) })?;
        }
        self.before = None;
        Ok(())
    }
}
impl Drop for Transaction {
    fn drop(&mut self) {
        let _ = self.revert();
    }
}
pub struct Labels;
impl Drop for Labels {
    fn drop(&mut self) {
        unsafe { wr_identify(false) }
    }
}
pub fn identify(_: &[Display]) -> Result<Labels, String> {
    unsafe { wr_identify(true) }
    Ok(Labels)
}
pub fn escape() -> bool {
    unsafe { wr_escape() }
}

unsafe extern "C" {
    fn wr_hotkey(id: i32, modifier: u32, key: u8) -> *mut c_void;
    fn wr_unbind(token: *mut c_void);
}
pub struct Hotkey(*mut c_void);
impl Drop for Hotkey {
    fn drop(&mut self) {
        unsafe { wr_unbind(self.0) }
    }
}
pub fn hotkey(id: i32, modifier: usize, key: u8) -> Result<Hotkey, String> {
    let token = unsafe { wr_hotkey(id, modifier as u32, key) };
    if token.is_null() {
        Err("macOS refused registration".into())
    } else {
        Ok(Hotkey(token))
    }
}
