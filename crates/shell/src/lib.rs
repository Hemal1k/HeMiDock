//! What the dock does in place of the taskbar of Windows.

mod app_rules;
mod appbar;
pub mod catalog;
pub mod desktop;
pub mod file_search;
pub mod fullscreen;
pub mod game_mode;
pub mod keys;
pub mod launcher;
pub mod notify;
pub mod peek;
pub mod programs;
pub mod recent;
pub mod recycle_bin;
mod taskbar;
pub mod tasks;
pub mod toasts;
pub mod tray;
pub mod uninstall;
pub mod virtual_desktops;
pub mod watchdog;
pub mod window_places;
pub mod zones;

pub use app_rules::set as set_app_rules;
pub use appbar::{AppBar, Edge, tell_apps};
pub use taskbar::{HiddenTaskbar, TaskbarState};
