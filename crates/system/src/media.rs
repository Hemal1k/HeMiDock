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
    /// Where it is, when the app tells it.
    pub timeline: Option<Timeline>,
    /// All players with a media session (YouTube in a browser and Spotify at once).
    pub players: Vec<Player>,
}

/// In seconds; the position as it was when asked.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timeline {
    pub position: f64,
    pub length: f64,
    /// The app lets others move it.
    pub can_seek: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// The id Windows gives the app.
    pub app: String,
    pub playing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Previous,
    PlayPause,
    Next,
}

fn app_of(s: &Session) -> String {
    s.SourceAppUserModelId()
        .map(|a| a.to_string())
        .unwrap_or_default()
}

fn plays(s: &Session) -> bool {
    s.GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .is_ok_and(|s| s == PlaybackStatus::Playing)
}

/// The player chosen by its app (while it has a session), else the current one of Windows; and all of them.
fn sessions(chosen: Option<&str>) -> Option<(Session, Vec<Session>)> {
    let manager = Manager::RequestAsync().ok()?.join().ok()?;
    let all: Vec<Session> = manager
        .GetSessions()
        .map(|s| s.into_iter().collect())
        .unwrap_or_default();
    let picked = chosen.and_then(|c| all.iter().find(|s| app_of(s) == c).cloned());
    let session = picked.or_else(|| manager.GetCurrentSession().ok())?;
    Some((session, all))
}

fn session(chosen: Option<&str>) -> Option<Session> {
    sessions(chosen).map(|(s, _)| s)
}

/// 100 ns since 1601, now.
fn file_time_now() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (since.as_nanos() / 100) as i64 + 116_444_736_000_000_000
}

/// While it plays, the position goes on from the moment the app told it last.
fn timeline(s: &Session) -> Option<Timeline> {
    const SECOND: f64 = 10_000_000.0;
    let t = s.GetTimelineProperties().ok()?;
    let start = t.StartTime().ok()?.Duration;
    let length = (t.EndTime().ok()?.Duration - start) as f64 / SECOND;
    if length < 1.0 {
        return None;
    }
    let mut position = (t.Position().ok()?.Duration - start) as f64 / SECOND;
    let info = s.GetPlaybackInfo().ok()?;
    let updated = t.LastUpdatedTime().map(|d| d.UniversalTime).unwrap_or(0);
    // after the year 2000
    if plays(s) && updated > 125_000_000_000_000_000 {
        let rate = info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0);
        let since = (file_time_now() - updated) as f64 / SECOND;
        if since > 0.0 {
            position += since * rate;
        }
    }
    let can_seek = info
        .Controls()
        .and_then(|c| c.IsPlaybackPositionEnabled())
        .unwrap_or(false);
    Some(Timeline {
        position: position.clamp(0.0, length),
        length,
        can_seek,
    })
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

/// What plays for the top bar: "Artist – title" (the album without an artist, only the title without both) and whether
/// it plays; None when nothing plays or is paused. Without its picture: asked every few seconds.
pub fn playing() -> Option<(String, bool)> {
    let (session, _) = sessions(None)?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string();
    if title.trim().is_empty() {
        return None;
    }
    let text = |t: windows::core::Result<windows::core::HSTRING>| {
        t.map(|t| t.to_string())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let mut artist = text(props.Artist());
    if artist.is_empty() {
        artist = text(props.AlbumTitle());
    }
    let shown = if artist.is_empty() {
        title
    } else {
        format!("{artist} – {title}")
    };
    Some((shown, plays(&session)))
}

/// None when nothing plays or is paused. `chosen`: the app of the player the user picked.
pub fn now(chosen: Option<&str>) -> Option<Media> {
    let (session, all) = sessions(chosen)?;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string();
    if title.trim().is_empty() {
        return None;
    }
    let playing = plays(&session);
    let players = all
        .iter()
        .map(|s| Player {
            app: app_of(s),
            playing: plays(s),
        })
        .collect();
    Some(Media {
        title,
        artist: props.Artist().map(|a| a.to_string()).unwrap_or_default(),
        app: session
            .SourceAppUserModelId()
            .map(|a| a.to_string())
            .unwrap_or_default(),
        playing,
        picture: picture(&session),
        timeline: timeline(&session),
        players,
    })
}

pub fn command(c: Command, chosen: Option<&str>) {
    let Some(session) = session(chosen) else {
        return;
    };
    let asked = match c {
        Command::Previous => session.TrySkipPreviousAsync(),
        Command::PlayPause => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
    };
    if let Ok(asked) = asked {
        let _ = asked.join();
    }
}

/// Moves what plays to a place, in seconds from its start.
pub fn seek(seconds: f64, chosen: Option<&str>) {
    let Some(session) = session(chosen) else {
        return;
    };
    let Ok(start) = session.GetTimelineProperties().and_then(|t| t.StartTime()) else {
        return;
    };
    let to = start.Duration + (seconds * 10_000_000.0) as i64;
    if let Ok(asked) = session.TryChangePlaybackPositionAsync(to) {
        let _ = asked.join();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn asking_does_not_fail() {
        // nothing may play now
        if let Some(m) = super::now(None) {
            assert!(!m.title.is_empty());
        }
    }
}
