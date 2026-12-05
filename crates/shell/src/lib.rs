//! What the dock does in place of the taskbar of Windows.

mod appbar;
pub mod catalog;
pub mod desktop;
pub mod fullscreen;
pub mod game_mode;
pub mod keys;
pub mod programs;
pub mod recent;
pub mod recycle_bin;
mod taskbar;
pub mod tasks;
pub mod tray;
pub mod watchdog;
pub mod zones;

pub use appbar::{AppBar, Edge};
pub use taskbar::{HiddenTaskbar, TaskbarState};
