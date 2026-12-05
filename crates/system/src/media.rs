//! What plays (music, a video in the browser) through the media controls of Windows. Waits for Windows: not on the thread
//! of the windows.

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::DataReader;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub title: String,
    pub artist: String,
    /// The id Windows gives the app: a program ("Spotify.exe") or the app id of a Store app or a browser.
    pub app: String,
    pub playing: bool,
    /// The cover or a frame of the video, the bytes of an image.
    pub picture: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Previous,
    PlayPause,
    Next,
}

fn session() -> Option<Session> {
    let manager = Manager::RequestAsync().ok()?.join().ok()?;
    manager.GetCurrentSession().ok()
}

fn picture(session: &Session) -> Option<Vec<u8>> {
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

/// None when nothing plays or is paused.
pub fn now() -> Option<Media> {
    let session = session()?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string();
    if title.trim().is_empty() {
        return None;
    }
    let playing = session
        .GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .is_ok_and(|s| s == PlaybackStatus::Playing);
    Some(Media {
        title,
        artist: props.Artist().map(|a| a.to_string()).unwrap_or_default(),
        app: session
            .SourceAppUserModelId()
            .map(|a| a.to_string())
            .unwrap_or_default(),
        playing,
        picture: picture(&session),
    })
}

pub fn command(c: Command) {
    let Some(session) = session() else { return };
    let asked = match c {
        Command::Previous => session.TrySkipPreviousAsync(),
        Command::PlayPause => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
    };
    if let Ok(asked) = asked {
        let _ = asked.join();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn asking_does_not_fail() {
        // nothing may play now
        if let Some(m) = super::now() {
            assert!(!m.title.is_empty());
        }
    }
}
