//! Windows shell integration. COM interfaces stay on their creating thread.
mod imaging;
mod video;
pub use video::Decoder;
mod transition;
pub use transition::{Cover, animations_enabled};
mod monitors;
pub use monitors::{Transaction, brightness};
mod tray;
pub use imaging::{Pixels, dimensions, scaled, thumb};
pub use tray::{Hotkey, hotkey, install, menu, reopen};

use crate::{app::wr_event, library::Display};
use notify::{RecursiveMode, Watcher};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::Com::*,
        UI::{Input::KeyboardAndMouse::GetActiveWindow, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PWSTR, Result, w},
};
use windows_registry::CURRENT_USER;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

thread_local! {
    // The UI, scanner and preview threads each need their own COM initialization.
    static COM: Result<Apartment> = unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map(|_| Apartment)
    };
    static WATCHER: RefCell<Option<notify::RecommendedWatcher>> = const { RefCell::new(None) };
}

fn init_com() -> Result<()> {
    COM.with(|state| state.as_ref().map(|_| ()).map_err(Clone::clone))
}

// Shell getters transfer ownership of a task-allocated, null-terminated string.
unsafe fn take_string(value: PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    unsafe {
        let text = String::from_utf16_lossy(value.as_wide());
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

fn desktop() -> Result<IDesktopWallpaper> {
    init_com()?;
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

#[cfg(test)]
pub(crate) fn has_system_slideshow() -> Result<bool> {
    Ok(unsafe { desktop()?.GetStatus()?.0 & DSS_SLIDESHOW.0 != 0 })
}

pub fn displays() -> std::result::Result<Vec<Display>, String> {
    enumerate().map_err(|e| format!("Reading displays: {e}"))
}

fn enumerate() -> Result<Vec<Display>> {
    let desktop = desktop()?;
    let mut names = monitors::details().unwrap_or_default();
    let mut screens = Vec::new();
    unsafe {
        for i in 0..desktop.GetMonitorDevicePathCount()? {
            let key = take_string(desktop.GetMonitorDevicePathAt(i)?);
            let id = HSTRING::from(&key);
            // Windows also lists detached monitors that have a saved wallpaper.
            let Ok(rect) = desktop.GetMonitorRECT(&id) else {
                continue;
            };
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w <= 0 || h <= 0 {
                continue;
            }
            let wallpaper = desktop
                .GetWallpaper(&id)
                .map(|p| take_string(p))
                .unwrap_or_default();
            let (mut name, builtin, caps) =
                names.remove(&key.to_ascii_lowercase()).unwrap_or_default();
            if name.is_empty() {
                name = if builtin {
                    "Built-in display".into()
                } else {
                    format!("Display {}", screens.len() + 1)
                };
            }
            screens.push(Display {
                name,
                key,
                x: rect.left as f32,
                y: rect.top as f32,
                w: w as f32,
                h: h as f32,
                width: w as u32,
                height: h as u32,
                builtin,
                caps,
                desktop: wallpaper.into(),
            });
        }
    }
    let keys: Vec<_> = screens.iter().map(|d| d.key.clone()).collect();
    for d in &mut screens {
        if let Some(id) = &d.caps.mirror {
            d.caps.mirror = keys.iter().find(|k| k.eq_ignore_ascii_case(id)).cloned();
        }
    }
    Ok(screens)
}

const POSITIONS: [DESKTOP_WALLPAPER_POSITION; 6] = [
    DWPOS_FILL,
    DWPOS_FIT,
    DWPOS_STRETCH,
    DWPOS_CENTER,
    DWPOS_TILE,
    DWPOS_SPAN,
];

pub fn image_fit(_: &str) -> Option<crate::library::Fit> {
    let current = unsafe { desktop().ok()?.GetPosition().ok()? };
    POSITIONS
        .iter()
        .position(|&p| p == current)
        .map(|i| crate::library::Fit::ALL[i])
}

pub fn set_fit(_: &str, fit: crate::library::Fit) -> std::result::Result<(), String> {
    let position = POSITIONS[fit as usize];
    let set = || -> Result<()> {
        let desktop = desktop()?;
        unsafe {
            if desktop.GetPosition()? != position {
                desktop.SetPosition(position)?;
            }
        }
        Ok(())
    };
    set().map_err(|e| format!("Could not set image fit: {e}"))
}

#[cfg(test)]
pub(crate) fn wallpaper_selected(key: &str, expected: &Path) -> bool {
    let Ok(desktop) = desktop() else { return false };
    unsafe {
        desktop
            .GetWallpaper(&HSTRING::from(key))
            .is_ok_and(|value| Path::new(&take_string(value)) == expected)
    }
}

pub fn apply(key: &str, path: &Path) -> std::result::Result<(), String> {
    let id = HSTRING::from(key);
    let path = HSTRING::from(path.as_os_str());
    let set = || -> Result<()> {
        let desktop = desktop()?;
        unsafe {
            let rect = desktop.GetMonitorRECT(&id)?;
            if rect.left >= rect.right || rect.top >= rect.bottom {
                return Err(windows::core::Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    "Display disconnected.",
                ));
            }
            desktop.SetWallpaper(&id, &path)?;
        }
        Ok(())
    };
    set().map_err(|e| format!("Could not set wallpaper: {e}"))
}

pub fn pick(folders: bool, multiple: bool) -> Vec<PathBuf> {
    select(folders, multiple).unwrap_or_default()
}

fn select(folders: bool, multiple: bool) -> Result<Vec<PathBuf>> {
    init_com()?;
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut flags = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        if folders {
            flags |= FOS_PICKFOLDERS;
            if multiple {
                flags |= FOS_ALLOWMULTISELECT;
            }
        } else {
            flags |= FOS_FILEMUSTEXIST;
            dialog.SetFileTypes(&[Common::COMDLG_FILTERSPEC {
                pszName: w!("Photos and videos"),
                pszSpec: w!("*.jpg;*.jpeg;*.png;*.heic;*.heif;*.tif;*.tiff;*.bmp;*.webp;*.mp4;*.m4v;*.mov;*.wmv;*.avi;*.mkv;*.webm"),
            }])?;
        }
        dialog.SetOptions(flags)?;
        dialog.Show(Some(GetActiveWindow()))?;
        let items = dialog.GetResults()?;
        let mut paths = vec![];
        for i in 0..items.GetCount()? {
            let file = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            paths.push(PathBuf::from(take_string(file)));
        }
        Ok(paths)
    }
}

pub fn watch(paths: &[PathBuf]) {
    WATCHER.with_borrow_mut(|slot| {
        *slot = None;
        if paths.is_empty() {
            return;
        }
        let Ok(mut watcher) =
            notify::recommended_watcher(|event: notify::Result<notify::Event>| {
                if event.is_ok_and(|e| !e.kind.is_access()) {
                    wr_event(6);
                }
            })
        else {
            return;
        };
        for path in paths {
            let _ = watcher.watch(path, RecursiveMode::Recursive);
        }
        *slot = Some(watcher);
    });
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn login() -> bool {
    CURRENT_USER
        .open(RUN)
        .and_then(|k| k.get_string("WallRelay"))
        .is_ok()
}

pub fn set_login(active: bool) -> std::result::Result<(), String> {
    let key = CURRENT_USER.create(RUN).map_err(|e| e.to_string())?;
    if active {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_string("WallRelay", format!(r#""{}" --background"#, exe.display()))
    } else {
        key.remove_value("WallRelay")
    }
    .map_err(|e| format!("Could not change startup setting: {e}"))
}

pub fn dark() -> bool {
    CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_u32("AppsUseLightTheme"))
        .is_ok_and(|v| v == 0)
}

pub fn activate(window: &slint::Window) {
    window.set_minimized(false);
    let handle = window.window_handle();
    if let Ok(h) = handle.window_handle()
        && let RawWindowHandle::Win32(win) = h.as_raw()
    {
        unsafe {
            let _ = SetForegroundWindow(HWND(win.hwnd.get() as _));
        }
    }
}

unsafe extern "system" fn window_events(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        // Also reject system-menu and keyboard maximize commands.
        if (msg == WM_SYSCOMMAND && wp.0 & 0xfff0 == SC_MAXIMIZE as usize)
            || (msg == WM_NCLBUTTONDBLCLK && wp.0 == HTCAPTION as usize)
        {
            return LRESULT(0);
        }
        if msg == WM_SIZE && wp.0 == SIZE_MINIMIZED as usize {
            wr_event(9);
        } else if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(window_events), id);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

pub fn window_options(window: &slint::Window, hide: bool) -> Result<()> {
    let handle = window.window_handle();
    if let Ok(h) = handle.window_handle()
        && let RawWindowHandle::Win32(win) = h.as_raw()
    {
        let hwnd = HWND(win.hwnd.get() as _);
        unsafe {
            SetWindowSubclass(hwnd, Some(window_events), 1, 0).ok()?;
            let taskbar: ITaskbarList = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            taskbar.HrInit()?;
            if hide {
                taskbar.DeleteTab(hwnd)?;
            } else {
                taskbar.AddTab(hwnd)?;
            }
        }
    }
    Ok(())
}

// Hiding the last Slint window already removes the taskbar button.
pub fn background() {}
pub fn gpu() -> bool {
    true
}
pub fn random(limit: usize) -> usize {
    fastrand::usize(..limit)
}

#[cfg(all(not(debug_assertions), not(feature = "ui-test")))]
pub fn show_error(message: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("WallRelay"),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub struct Labels {
    windows: Vec<HWND>,
    font: windows::Win32::Graphics::Gdi::HFONT,
}
impl Drop for Labels {
    fn drop(&mut self) {
        unsafe {
            for hwnd in self.windows.drain(..) {
                let _ = DestroyWindow(hwnd);
            }
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(self.font.into());
        }
    }
}

pub fn identify(screens: &[Display]) -> Result<Labels> {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let font = CreateFontW(
            -104,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let mut labels = Labels {
            windows: vec![],
            font,
        };
        for (i, d) in screens.iter().enumerate() {
            // STATIC control styles SS_CENTER and SS_CENTERIMAGE.
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                &HSTRING::from((i + 1).to_string()),
                WS_POPUP | WS_BORDER | WINDOW_STYLE(0x201),
                d.x as i32 + 40,
                d.y as i32 + 40,
                180,
                144,
                None,
                None,
                None,
                None,
            )?;
            labels.windows.push(hwnd);
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(labels)
    }
}
pub fn escape() -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(27) < 0 }
}
