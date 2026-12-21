//! A hidden top-level window receives shell broadcasts on Slint's event loop.
use crate::app::wr_event;
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, Result, w},
};

const CLASS: PCWSTR = w!("WallRelay.NotificationWindow");
const TRAY: u32 = WM_APP + 1;
const OPEN: u32 = WM_APP + 2;

thread_local! {
    static MENU: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    static TASKBAR_CREATED: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
}

pub struct Session(HWND);

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(self.0));
            let _ = DestroyWindow(self.0);
        }
    }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

fn add_icon(hwnd: HWND) -> Result<()> {
    unsafe {
        let mut data = icon_data(hwnd);
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = TRAY;
        let module = GetModuleHandleW(None)?;
        data.hIcon = LoadIconW(Some(module.into()), PCWSTR(1 as _))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
        for (dst, ch) in data.szTip.iter_mut().zip("WallRelay".encode_utf16()) {
            *dst = ch;
        }
        Shell_NotifyIconW(NIM_ADD, &data).ok()
    }
}

pub fn install(test: bool) -> std::result::Result<Session, String> {
    super::init_com()
        .and_then(|_| create(test))
        .map_err(|e| format!("Starting WallRelay tray: {e}"))
}

fn create(test: bool) -> Result<Session> {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: if test {
                w!("WallRelay.PreviewWindow")
            } else {
                CLASS
            },
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let session = Session(CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(class.hInstance),
            None,
        )?);
        add_icon(session.0)?;
        Ok(session)
    }
}

pub fn reopen() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(CLASS, None) {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let _ = AllowSetForegroundWindow(pid);
            let _ = PostMessageW(Some(hwnd), OPEN, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn menu(paused: bool, enabled: bool) {
    MENU.set((paused, enabled));
}

fn popup(hwnd: HWND) -> Result<()> {
    let (paused, enabled) = MENU.get();
    let flags = if enabled { MF_STRING } else { MF_GRAYED };
    let toggle = if paused {
        w!("Resume slideshows and videos")
    } else {
        w!("Pause slideshows and videos")
    };
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt)?;
        let menu = CreatePopupMenu()?;
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open WallRelay"));
        let _ = AppendMenuW(menu, MF_STRING, 10, w!("Settings…"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, flags, 2, w!("Next wallpaper"));
        let _ = AppendMenuW(menu, flags, 3, toggle);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, 4, w!("Quit"));
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if command.0 != 0 {
            wr_event(command.0);
        }
    }
    Ok(())
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        TRAY => match lp.0 as u32 {
            WM_LBUTTONUP => wr_event(1),
            WM_RBUTTONUP => {
                let _ = popup(hwnd);
            }
            _ => {}
        },
        WM_HOTKEY => wr_event(wp.0 as i32),
        OPEN => wr_event(1),
        WM_DISPLAYCHANGE => wr_event(5),
        WM_POWERBROADCAST if wp.0 == 4 => wr_event(11),
        WM_POWERBROADCAST if wp.0 == 18 => wr_event(5),
        WM_SETTINGCHANGE | WM_THEMECHANGED => wr_event(7),
        _ if msg != 0 && TASKBAR_CREATED.with(|id| *id == msg) => {
            let _ = add_icon(hwnd);
            wr_event(5);
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

pub struct Hotkey(HWND, i32);
impl Drop for Hotkey {
    fn drop(&mut self) {
        unsafe {
            let _ =
                windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(Some(self.0), self.1);
        }
    }
}
pub fn hotkey(id: i32, modifier: usize, key: u8) -> std::result::Result<Hotkey, String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let flags = [
        MOD_CONTROL | MOD_ALT,
        MOD_CONTROL | MOD_SHIFT,
        MOD_ALT | MOD_SHIFT,
        MOD_CONTROL | MOD_ALT | MOD_SHIFT,
    ][modifier];
    unsafe {
        let hwnd = FindWindowW(CLASS, None).map_err(|e| e.to_string())?;
        RegisterHotKey(Some(hwnd), id, flags | MOD_NOREPEAT, key.into())
            .map_err(|e| e.to_string())?;
        Ok(Hotkey(hwnd, id))
    }
}
