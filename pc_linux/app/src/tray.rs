//! The notification-area icon and its menu, and "one app at a time".

#[cfg(windows)]
include!("tray_win.rs");

#[cfg(not(windows))]
mod unix {
    use std::sync::mpsc;

    #[allow(dead_code)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Cmd {
        PlayPause = 1,
        Next = 2,
        Previous = 3,
        Open = 4,
        Mini = 5,
        Quit = 6,
    }

    /// The name shared by every launch on the same data folder.
    pub fn instance_name(data_dir: &std::path::Path) -> String {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in data_dir.to_string_lossy().to_lowercase().bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        format!("MediaDropMusic-{h:016x}")
    }

    /// Single-instance check (no Win32 mutex on Linux yet; always allows launch).
    pub fn claim(_name: &str) -> bool {
        true
    }

    pub struct Tray {
        pub rx: mpsc::Receiver<Cmd>,
        last_tip: String,
    }

    impl Tray {
        pub fn start(_name: &str, _ctx: egui::Context, _show_icon: bool) -> Tray {
            let (_tx, rx) = mpsc::channel();
            Tray { rx, last_tip: String::new() }
        }

        pub fn update(&mut self, tip: &str, _playing: bool) {
            if self.last_tip != tip {
                self.last_tip = tip.chars().take(120).collect();
            }
        }

        pub fn hint(&self, _text: &str) {}

        pub fn tip(&self) -> String {
            self.last_tip.clone()
        }

        pub fn icon_shown(&self) -> bool {
            false
        }
    }

    #[allow(dead_code)]
    pub fn post_command(_c: Cmd) {}

    #[allow(dead_code)]
    pub fn post_show(_name: &str) -> bool {
        false
    }

    #[allow(dead_code)]
    pub fn visible_windows() -> Vec<String> {
        Vec::new()
    }

    #[allow(dead_code)]
    pub fn is_topmost(_title: &str) -> bool {
        false
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn one_name_per_data_folder() {
            let a = super::instance_name(std::path::Path::new("/home/x/.local/share/mediadrop-music"));
            assert_eq!(a, super::instance_name(std::path::Path::new("/home/x/.local/share/mediadrop-music")));
            assert_ne!(a, super::instance_name(std::path::Path::new("/tmp/mediadrop-selftest-tray")));
            assert!(a.starts_with("MediaDropMusic-"));
        }
    }
}

#[cfg(not(windows))]
pub use unix::*;
