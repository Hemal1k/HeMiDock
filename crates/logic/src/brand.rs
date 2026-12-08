//! The names of the program: HeMiDock everywhere, in the test build too – it stays apart from the installed dock by the
//! folder of its exe and its test data (`testdata\config`), and the two never run at once (the same mutex lets only one
//! start). With the feature `production` the program also takes what HeMiDock keeps outside itself: its data folder, the
//! start at sign-in, the verb of Explorer and the updates.

/// Built to replace the original (`cargo build --features production`).
pub const PRODUCTION: bool = cfg!(feature = "production");

/// The name in titles, logs and texts.
pub const NAME: &str = "HeMiDock";

/// The mutex of the running dock, the one of the original: one dock at a time.
pub const MUTEX: &str = "HeMiDock_SingleInstance";

/// The app id of its notifications.
pub const APP_ID: &str = "HeMi.HeMiDock";

/// The name of the program file.
pub const EXE: &str = "HeMiDock.exe";

/// Its own name with something after it ("HeMiDock settings", "HeMiDock top bar").
pub fn named(what: &str) -> String {
    format!("{NAME} {what}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names() {
        assert_eq!(NAME, "HeMiDock");
        assert_eq!(named("top bar"), "HeMiDock top bar");
    }
}
