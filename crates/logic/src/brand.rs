//! The names of the program. The test version (`HeMiDockRs`) runs beside the original and touches nothing of it; with the
//! feature `production` the program takes the names of HeMiDock, which it replaces: its mutex, its app id, its data
//! folder, the start at sign-in and the verb of Explorer (docs/09_PRECHOD_NA_RUST.md, step 2).

/// Built to replace the original (`cargo build --features production`).
pub const PRODUCTION: bool = cfg!(feature = "production");

/// The name in titles, logs and texts.
pub const NAME: &str = if PRODUCTION { "HeMiDock" } else { "HeMiDockRs" };

/// The mutex of the running dock: one dock at a time.
pub const MUTEX: &str = if PRODUCTION {
    "HeMiDock_SingleInstance"
} else {
    "HeMiDockRs_SingleInstance"
};

/// The app id of its notifications.
pub const APP_ID: &str = if PRODUCTION {
    "HeMi.HeMiDock"
} else {
    "HeMi.HeMiDockRs"
};

/// The name of the program file.
pub const EXE: &str = if PRODUCTION {
    "HeMiDock.exe"
} else {
    "HeMiDockRs.exe"
};

/// Its own name with something after it ("HeMiDockRs settings", "HeMiDockRs top bar").
pub fn named(what: &str) -> String {
    format!("{NAME} {what}")
}

// without the feature: never the names of the original
#[cfg(all(test, not(feature = "production")))]
mod tests {
    use super::*;

    #[test]
    fn the_test_version_has_its_own_names() {
        assert_eq!(NAME, "HeMiDockRs");
        assert_eq!(MUTEX, "HeMiDockRs_SingleInstance");
        assert_eq!(named("top bar"), "HeMiDockRs top bar");
    }
}
