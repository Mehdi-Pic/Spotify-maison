//! The notification-area icon and its menu, and "one app at a time".
//!
//! A hidden window of our own, on a thread with its own message loop, owns the icon: it works
//! whether the main window is shown, hidden or busy. Its menu sends commands to the app over a
//! channel. A second launch of the app finds that window (by a class name tied to the data folder,
//! so a self-test copy is another app) and asks it to show the main window, then exits.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Mutex};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, LoadIconW, LoadImageW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, TranslateMessage, ASFW_ANY, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, MF_SEPARATOR, MF_STRING, MSG,
    TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    PlayPause = 1,
    Next = 2,
    Previous = 3,
    Open = 4,
    Mini = 5,
    Quit = 6,
}

impl Cmd {
    fn from_id(id: usize) -> Option<Cmd> {
        [Cmd::PlayPause, Cmd::Next, Cmd::Previous, Cmd::Open, Cmd::Mini, Cmd::Quit].into_iter().find(|c| *c as usize == id)
    }
}

const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1: the icon was clicked
const WM_SHOW: u32 = 0x8000 + 2; // another launch of the app asks for the window
const WM_HINT: u32 = 0x8000 + 4; // show the "still playing" message

/// What the icon shows.
#[derive(Default, Clone)]
struct State {
    tip: String,
    playing: bool,
    hint: String,
    icon: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static SENDER: Mutex<Option<(mpsc::Sender<Cmd>, egui::Context)>> = Mutex::new(None);
static HWND_NOW: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicIsize = AtomicIsize::new(0);
/// Windows took the icon.
static ADDED: AtomicBool = AtomicBool::new(false);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_into(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

/// The name shared by every launch on the same data folder.
pub fn instance_name(data_dir: &std::path::Path) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data_dir.to_string_lossy().to_lowercase().bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("MediaDropMusic-{h:016x}")
}

/// True when this is the only app on this data folder. Otherwise the running one is asked to
/// show its window (and allowed to come to the front), and this returns false.
pub fn claim(name: &str) -> bool {
    unsafe {
        let m = CreateMutexW(std::ptr::null(), 0, wide(name).as_ptr());
        if m.is_null() || GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        AllowSetForegroundWindow(ASFW_ANY);
        let class = wide(&format!("{name}-tray"));
        // The other app may be starting: its window comes a moment later.
        for _ in 0..40 {
            let w = FindWindowW(class.as_ptr(), std::ptr::null());
            if !w.is_null() {
                PostMessageW(w, WM_SHOW, 0, 0);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    }
}

pub struct Tray {
    pub rx: mpsc::Receiver<Cmd>,
    last: (String, bool),
}

fn add_or_modify(hwnd: HWND, add: bool) {
    let st = STATE.lock().unwrap().clone().unwrap_or_default();
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon();
        copy_into(&mut nid.szTip, if st.tip.is_empty() { "MediaDrop Music" } else { &st.tip });
        let ok = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid) != 0;
        if add {
            ADDED.store(ok, Ordering::Relaxed);
        }
    }
}

fn icon() -> HICON {
    unsafe {
        // The exe's own icon (resource 1, see build.rs), at the small size.
        let h = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR);
        if h.is_null() { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) } else { h as HICON }
    }
}

fn send(c: Cmd) {
    if let Some((tx, ctx)) = SENDER.lock().unwrap().as_ref() {
        let _ = tx.send(c);
        ctx.request_repaint();
    }
}

fn menu(hwnd: HWND) {
    let playing = STATE.lock().unwrap().as_ref().is_some_and(|s| s.playing);
    unsafe {
        let m = CreatePopupMenu();
        let item = |id: Cmd, text: &str| AppendMenuW(m, MF_STRING, id as usize, wide(text).as_ptr());
        item(Cmd::PlayPause, if playing { "Pause" } else { "Play" });
        item(Cmd::Next, "Next");
        item(Cmd::Previous, "Previous");
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        item(Cmd::Open, "Open MediaDrop Music");
        item(Cmd::Mini, "Mini player");
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        item(Cmd::Quit, "Quit");
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        // Without this the menu stays open when clicking elsewhere.
        SetForegroundWindow(hwnd);
        TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(m);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match (lp & 0xffff) as u32 {
                WM_LBUTTONUP => {
                    unsafe { SetForegroundWindow(hwnd) };
                    send(Cmd::Open);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => menu(hwnd),
                _ => {}
            }
            0
        }
        WM_SHOW => {
            unsafe { SetForegroundWindow(hwnd) };
            send(Cmd::Open);
            0
        }
        WM_NOTIFY_MODIFY => {
            if STATE.lock().unwrap().as_ref().is_some_and(|s| s.icon) {
                add_or_modify(hwnd, false);
            }
            0
        }
        WM_HINT => {
            let st = STATE.lock().unwrap().clone().unwrap_or_default();
            if st.icon {
                unsafe {
                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = 1;
                    nid.uFlags = NIF_INFO;
                    nid.dwInfoFlags = NIIF_INFO;
                    copy_into(&mut nid.szInfoTitle, "MediaDrop Music");
                    copy_into(&mut nid.szInfo, &st.hint);
                    Shell_NotifyIconW(NIM_MODIFY, &nid);
                }
            }
            0
        }
        WM_COMMAND => {
            if let Some(c) = Cmd::from_id(wp & 0xffff) {
                send(c);
            }
            0
        }
        WM_DESTROY => {
            unsafe {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1;
                Shell_NotifyIconW(NIM_DELETE, &nid);
                PostQuitMessage(0);
            }
            0
        }
        m if m as isize == TASKBAR_CREATED.load(Ordering::Relaxed) && m != 0 => {
            // Explorer restarted: the icon must be added again.
            if STATE.lock().unwrap().as_ref().is_some_and(|s| s.icon) {
                add_or_modify(hwnd, true);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

impl Tray {
    /// Starts the hidden window; `show_icon` false keeps it out of the notification area (the
    /// self-tests, except the tray's own).
    pub fn start(name: &str, ctx: egui::Context, show_icon: bool) -> Tray {
        let (tx, rx) = mpsc::channel();
        *SENDER.lock().unwrap() = Some((tx, ctx));
        *STATE.lock().unwrap() = Some(State { tip: "MediaDrop Music".into(), icon: show_icon, ..Default::default() });
        let class = format!("{name}-tray");
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) as isize, Ordering::Relaxed);
            let cls = wide(&class);
            let hinst = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: cls.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&wc);
            // A top-level window that is never shown (it can take the foreground for the menu).
            let hwnd = CreateWindowExW(0, cls.as_ptr(), wide("MediaDrop Music tray").as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
            HWND_NOW.store(hwnd as isize, Ordering::Relaxed);
            if show_icon {
                add_or_modify(hwnd, true);
            }
            let _ = ready_tx.send(());
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            HWND_NOW.store(0, Ordering::Relaxed);
        });
        let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(2));
        Tray { rx, last: (String::new(), false) }
    }

    /// Keeps the tooltip and the menu's Play / Pause in step with the player.
    pub fn update(&mut self, tip: &str, playing: bool) {
        if self.last.0 == tip && self.last.1 == playing {
            return;
        }
        self.last = (tip.to_string(), playing);
        if let Some(s) = STATE.lock().unwrap().as_mut() {
            s.tip = tip.chars().take(120).collect();
            s.playing = playing;
        }
        post(WM_NOTIFY_MODIFY);
    }

    /// The balloon "still playing here" (once ever, see the prefs).
    pub fn hint(&self, text: &str) {
        if let Some(s) = STATE.lock().unwrap().as_mut() {
            s.hint = text.into();
        }
        post(WM_HINT);
    }

    /// The tooltip as it is now.
    pub fn tip(&self) -> String {
        STATE.lock().unwrap().as_ref().map(|s| s.tip.clone()).unwrap_or_default()
    }

    /// The icon is in the notification area for real.
    pub fn icon_shown(&self) -> bool {
        ADDED.load(Ordering::Relaxed)
    }

    /// Whether the window may be hidden: never without an icon to bring it back (the self-tests
    /// run without one on purpose).
    pub fn can_hide(&self) -> bool {
        self.icon_shown() || !STATE.lock().unwrap().as_ref().is_some_and(|s| s.icon)
    }
}

/// Modify only (the icon is there already).
const WM_NOTIFY_MODIFY: u32 = 0x8000 + 5;

fn post(msg: u32) {
    let h = HWND_NOW.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, msg, 0, 0) };
    }
}

/// What the menu would do, through Windows (self-test): posts the menu command to the window.
pub fn post_command(c: Cmd) {
    let h = HWND_NOW.load(Ordering::Relaxed);
    if h != 0 {
        unsafe { PostMessageW(h as HWND, WM_COMMAND, c as usize, 0) };
    }
}

/// Whether a window whose top-left corner is at `(x, y)` (points) would be on a connected screen.
pub fn on_a_screen([x, y]: [f32; 2], scale: f32) -> bool {
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    // A point well inside the window, so that a corner alone does not count.
    let p = POINT { x: ((x + 60.0) * scale) as i32, y: ((y + 40.0) * scale) as i32 };
    unsafe { !MonitorFromPoint(p, MONITOR_DEFAULTTONULL).is_null() }
}

/// The pixels of this app's window titled `title` (self-test).
pub fn capture(title: &str) -> Option<image::RgbaImage> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn PrintWindow(hwnd: HWND, dc: *mut std::ffi::c_void, flags: u32) -> i32;
    }
    const PW_RENDERFULLCONTENT: u32 = 2;
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), wide(title).as_ptr());
        let mut r: RECT = std::mem::zeroed();
        if hwnd.is_null() || GetWindowRect(hwnd, &mut r) == 0 {
            return None;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bmp);
        let printed = PrintWindow(hwnd, dc as _, PW_RENDERFULLCONTENT) != 0;
        SelectObject(dc, old);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(dc, bmp, 0, h as u32, px.as_mut_ptr() as _, &mut info, DIB_RGB_COLORS);
        DeleteObject(bmp);
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
        if !printed || lines != h {
            return None;
        }
        for p in px.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        image::RgbaImage::from_raw(w as u32, h as u32, px)
    }
}

/// Titles of this process's visible top-level windows, as Windows sees them (self-test).
pub fn visible_windows() -> Vec<String> {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn each(h: HWND, data: LPARAM) -> windows_sys::core::BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == GetCurrentProcessId() && IsWindowVisible(h) != 0 {
                let mut buf = [0u16; 256];
                let n = GetWindowTextW(h, buf.as_mut_ptr(), 256);
                (*(data as *mut Vec<String>)).push(String::from_utf16_lossy(&buf[..n.max(0) as usize]));
            }
        }
        1
    }
    let mut out: Vec<String> = Vec::new();
    unsafe { EnumWindows(Some(each), &mut out as *mut Vec<String> as LPARAM) };
    out
}

/// Whether this process's window titled `title` stays on top of the others (self-test).
pub fn is_topmost(title: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongW, GWL_EXSTYLE, WS_EX_TOPMOST};
    unsafe {
        let h = FindWindowW(std::ptr::null(), wide(title).as_ptr());
        !h.is_null() && (GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST) != 0
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let h = HWND_NOW.load(Ordering::Relaxed);
        if h != 0 {
            // Only the window's own thread may destroy it.
            unsafe { PostMessageW(h as HWND, WM_CLOSE, 0, 0) };
            // The process ends right after this: without the wait the icon could stay behind,
            // dead, until the mouse passes over it.
            for _ in 0..50 {
                if HWND_NOW.load(Ordering::Relaxed) == 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_place_off_every_screen_is_refused() {
        assert!(super::on_a_screen([0.0, 0.0], 1.0), "the primary screen holds (0, 0)");
        assert!(!super::on_a_screen([90_000.0, 90_000.0], 1.0));
    }

    #[test]
    fn one_name_per_data_folder() {
        let a = super::instance_name(std::path::Path::new(r"C:\Users\x\AppData\Roaming\MediaDrop Music"));
        assert_eq!(a, super::instance_name(std::path::Path::new(r"c:\users\x\appdata\roaming\mediadrop music")));
        assert_ne!(a, super::instance_name(std::path::Path::new(r"C:\Temp\mediadrop-selftest-tray")));
        assert!(a.starts_with("MediaDropMusic-"));
    }
}
