//! Where the self-test window goes: by default on a screen other than the main one, so the
//! test windows don't pop up where the user is working. `--selftest-monitor <index|primary>`
//! picks another; with one screen the window opens where Windows puts it.

use std::sync::OnceLock;

/// A screen, in physical pixels of the virtual desktop.
#[derive(Clone, Debug)]
pub struct Monitor {
    pub index: usize,
    pub name: String,
    pub primary: bool,
    /// left, top, right, bottom
    pub area: [i32; 4],
    /// The area without the taskbar.
    pub work: [i32; 4],
    /// Pixels per point (Windows scaling: 1.0 at 100 %).
    pub scale: f32,
}

impl Monitor {
    pub fn describe(&self) -> String {
        let [l, t, r, b] = self.area;
        format!("#{} {} ({}×{} at {l},{t}{})", self.index, self.name, r - l, b - t, if self.primary { ", primary" } else { "" })
    }
}

/// The screen chosen for this run (set once, before the window opens).
static CHOSEN: OnceLock<Option<Monitor>> = OnceLock::new();

pub fn chosen() -> Option<&'static Monitor> {
    CHOSEN.get().and_then(|m| m.as_ref())
}

/// Picks the screen from `--selftest-monitor` (None: the first screen that is not the main one).
/// Returns the description for the log, or an error for a bad choice.
pub fn choose(spec: Option<&str>) -> Result<Option<Monitor>, String> {
    let all = monitors();
    let pick = match spec {
        None => all.iter().find(|m| !m.primary).cloned(),
        Some("primary") => all.iter().find(|m| m.primary).cloned(),
        Some(s) => {
            let i: usize = s.parse().map_err(|_| format!("--selftest-monitor wants a number or \"primary\", not {s}"))?;
            Some(all.get(i).cloned().ok_or_else(|| {
                let list: Vec<String> = all.iter().map(Monitor::describe).collect();
                format!("there is no screen #{i}; the screens are: {}", list.join("; "))
            })?)
        }
    };
    let _ = CHOSEN.set(pick.clone());
    Ok(pick)
}

/// The window's place on the chosen screen: top-left of its work area (with a small margin), and
/// its inner size in points, made smaller if the screen is.
pub fn placement(want: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
    let m = chosen()?;
    let max = fit_inner(m, [MARGIN, MARGIN]);
    Some((top_left(m), [want[0].min(max[0]), want[1].min(max[1])]))
}

/// Space left between the work area's corner and the window, in points.
pub const MARGIN: f32 = 8.0;

/// The window's outer top-left on the screen, in points.
pub fn top_left(m: &Monitor) -> [f32; 2] {
    [m.work[0] as f32 / m.scale + MARGIN, m.work[1] as f32 / m.scale + MARGIN]
}

/// Title bar and borders of a normal window, in points (measured on the real window when it
/// can be; this is the usual Windows 11 size).
pub const DECORATION: [f32; 2] = [16.0, 39.0];

/// The largest inner size that fits the work area, with `margin` points at the top-left.
pub fn fit_inner(m: &Monitor, margin: [f32; 2]) -> [f32; 2] {
    let [l, t, r, b] = m.work;
    let s = m.scale;
    [((r - l) as f32) / s - margin[0] - DECORATION[0], ((b - t) as f32) / s - margin[1] - DECORATION[1]]
}

/// Where our window really is: its outer rectangle (physical pixels) and the screen it is on.
pub fn our_window() -> Option<([i32; 4], String)> {
    win::our_window()
}

pub fn monitors() -> Vec<Monitor> {
    win::monitors()
}

/// Makes the coordinates above match what Windows reports on scaled screens (winit asks for the
/// same mode when the window opens; asking first is harmless).
pub fn dpi_aware() {
    win::dpi_aware();
}

#[cfg(windows)]
mod win {
    use super::Monitor;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        l: i32,
        t: i32,
        r: i32,
        b: i32,
    }

    #[repr(C)]
    struct MonitorInfoEx {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
        device: [u16; 32],
    }

    type MonitorEnum = unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32;
    type WindowEnum = unsafe extern "system" fn(isize, isize) -> i32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumDisplayMonitors(hdc: isize, clip: *const Rect, f: MonitorEnum, data: isize) -> i32;
        fn GetMonitorInfoW(mon: isize, info: *mut MonitorInfoEx) -> i32;
        fn EnumWindows(f: WindowEnum, data: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn GetWindowRect(hwnd: isize, r: *mut Rect) -> i32;
        fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
        fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
    }
    #[link(name = "shcore")]
    unsafe extern "system" {
        fn GetDpiForMonitor(mon: isize, kind: u32, x: *mut u32, y: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    fn info(mon: isize) -> Option<MonitorInfoEx> {
        let mut i = MonitorInfoEx { size: std::mem::size_of::<MonitorInfoEx>() as u32, monitor: Rect::default(), work: Rect::default(), flags: 0, device: [0; 32] };
        (unsafe { GetMonitorInfoW(mon, &mut i) } != 0).then_some(i)
    }

    fn device(i: &MonitorInfoEx) -> String {
        let n = i.device.iter().position(|&c| c == 0).unwrap_or(32);
        String::from_utf16_lossy(&i.device[..n])
    }

    unsafe extern "system" fn add(mon: isize, _: isize, _: *mut Rect, data: isize) -> i32 {
        let list = unsafe { &mut *(data as *mut Vec<isize>) };
        list.push(mon);
        1
    }

    pub fn monitors() -> Vec<Monitor> {
        let mut handles: Vec<isize> = Vec::new();
        unsafe { EnumDisplayMonitors(0, std::ptr::null(), add, &mut handles as *mut _ as isize) };
        let mut out = Vec::new();
        for h in handles {
            let Some(i) = info(h) else { continue };
            let (mut dx, mut dy) = (96u32, 96u32);
            let dpi = if unsafe { GetDpiForMonitor(h, 0, &mut dx, &mut dy) } == 0 { dx } else { 96 };
            out.push(Monitor {
                index: out.len(),
                name: device(&i),
                primary: i.flags & 1 != 0,
                area: [i.monitor.l, i.monitor.t, i.monitor.r, i.monitor.b],
                work: [i.work.l, i.work.t, i.work.r, i.work.b],
                scale: dpi as f32 / 96.0,
            });
        }
        out
    }

    /// The largest visible window of this process (it has small helper windows too).
    unsafe extern "system" fn find(hwnd: isize, data: isize) -> i32 {
        let found = unsafe { &mut *(data as *mut (u32, isize, i64)) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == found.0 && unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut r = Rect::default();
            unsafe { GetWindowRect(hwnd, &mut r) };
            let area = (r.r - r.l) as i64 * (r.b - r.t) as i64;
            if area > found.2 {
                found.1 = hwnd;
                found.2 = area;
            }
        }
        1
    }

    pub fn our_window() -> Option<([i32; 4], String)> {
        let mut found = (unsafe { GetCurrentProcessId() }, 0isize, 0i64);
        unsafe { EnumWindows(find, &mut found as *mut _ as isize) };
        if found.1 == 0 {
            return None;
        }
        let mut r = Rect::default();
        unsafe { GetWindowRect(found.1, &mut r) };
        let mon = unsafe { MonitorFromWindow(found.1, 2) };
        let name = info(mon).map(|i| device(&i)).unwrap_or_default();
        Some(([r.l, r.t, r.r, r.b], name))
    }

    pub fn dpi_aware() {
        // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
        unsafe { SetProcessDpiAwarenessContext(-4) };
    }
}

#[cfg(not(windows))]
mod win {
    use super::Monitor;
    pub fn monitors() -> Vec<Monitor> {
        Vec::new()
    }
    pub fn our_window() -> Option<([i32; 4], String)> {
        None
    }
    pub fn dpi_aware() {}
}
