//! The files of the dock, in the formats of HeMiDock.

mod json;
mod pins;
mod settings;
pub mod tray;
pub mod workspaces;

pub use pins::Pin;
pub use settings::Settings;

use std::path::PathBuf;

/// The folder with a copy of the real files, for trying things out.
pub fn test_folder() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/config"
    ))
}
