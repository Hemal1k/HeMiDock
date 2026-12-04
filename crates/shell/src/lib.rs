//! What the dock does in place of the taskbar of Windows.

mod appbar;
mod taskbar;
pub mod watchdog;

pub use appbar::{AppBar, Edge};
pub use taskbar::{HiddenTaskbar, TaskbarState};
