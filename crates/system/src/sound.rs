//! The volume of the default output and of the microphone.

use crate::Ask;
use std::sync::mpsc::Sender;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows_core::{Result, implement};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// From 0 to 1.
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Output,
    Input,
}

#[implement(IAudioEndpointVolumeCallback)]
struct Listener(Sender<Ask>);

impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        let _ = self.0.send(Ask::Read);
        Ok(())
    }
}

fn device(kind: Kind) -> Result<IMMDevice> {
    // SAFETY: COM calls on live objects.
    unsafe {
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        match kind {
            Kind::Output => all.GetDefaultAudioEndpoint(eRender, eMultimedia),
            Kind::Input => all.GetDefaultAudioEndpoint(eCapture, eConsole),
        }
    }
}

fn id(device: &IMMDevice) -> Result<String> {
    // SAFETY: the text is freed after it is copied.
    unsafe {
        let text = device.GetId()?;
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        Ok(copy)
    }
}

/// The open device, until another one is the default.
struct Open {
    id: String,
    volume: IAudioEndpointVolume,
    listener: IAudioEndpointVolumeCallback,
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: the listener registered in `open`.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.listener) };
    }
}

pub(crate) struct Endpoint {
    kind: Kind,
    /// Told when the volume changes.
    changed: Sender<Ask>,
    open: Option<Open>,
}

impl Endpoint {
    pub fn new(kind: Kind, changed: Sender<Ask>) -> Endpoint {
        Endpoint {
            kind,
            changed,
            open: None,
        }
    }

    /// None without any device.
    pub fn level(&mut self) -> Option<Level> {
        let device = device(self.kind).ok();
        let id = device.as_ref().and_then(|d| id(d).ok());
        if self.open.as_ref().map(|o| &o.id) != id.as_ref() {
            let listener = Listener(self.changed.clone());
            self.open = device
                .zip(id)
                .and_then(|(d, id)| open(&d, id, listener).ok());
        }
        let volume = &self.open.as_ref()?.volume;
        // SAFETY: calls on a live object.
        unsafe {
            Some(Level {
                volume: volume.GetMasterVolumeLevelScalar().ok()?,
                muted: volume.GetMute().ok()?.as_bool(),
            })
        }
    }
}

impl Endpoint {
    /// Louder or quieter by a part of the whole range.
    pub fn change(&self, by: f32) {
        let Some(open) = &self.open else {
            return;
        };
        // SAFETY: calls on a live object.
        unsafe {
            if let Ok(old) = open.volume.GetMasterVolumeLevelScalar() {
                let new = (old + by).clamp(0.0, 1.0);
                let _ = open
                    .volume
                    .SetMasterVolumeLevelScalar(new, std::ptr::null());
            }
        }
    }
}

fn open(device: &IMMDevice, id: String, listener: Listener) -> Result<Open> {
    let listener = listener.into();
    // SAFETY: calls on live objects.
    unsafe {
        let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        volume.RegisterControlChangeNotify(&listener)?;
        Ok(Open {
            id,
            volume,
            listener,
        })
    }
}
