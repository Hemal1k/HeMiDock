//! The volume of the default output and of the microphone.

use crate::Ask;
use std::sync::mpsc::Sender;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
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

/// What Windows calls the device: "Reproduktory (Realtek(R) Audio)".
fn friendly_name(device: &IMMDevice) -> Option<String> {
    // SAFETY: calls on live objects; the text is freed after it is copied.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

/// A device to choose for the sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The default device of Windows now.
    pub default: bool,
}

/// The active devices of the output or the input. COM must be ready on the thread.
pub fn devices(kind: Kind) -> Vec<Device> {
    let flow = match kind {
        Kind::Output => eRender,
        Kind::Input => eCapture,
    };
    let default = device(kind).ok().and_then(|d| id(&d).ok());
    let mut list = vec![];
    // SAFETY: COM calls on live objects.
    unsafe {
        let Ok(all) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return list;
        };
        let Ok(found) = all.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
            return list;
        };
        for i in 0..found.GetCount().unwrap_or(0) {
            let Ok(d) = found.Item(i) else { continue };
            let Ok(device_id) = id(&d) else { continue };
            list.push(Device {
                name: friendly_name(&d).unwrap_or_else(|| device_id.clone()),
                default: default.as_deref() == Some(device_id.as_str()),
                id: device_id,
            });
        }
    }
    list
}

/// The devices of the output and of the input, on a thread of its own (it gets COM ready).
pub fn all_devices() -> (Vec<Device>, Vec<Device>) {
    // SAFETY: the apartment of this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    (devices(Kind::Output), devices(Kind::Input))
}

/// The interface Windows itself uses to choose the default device; it does not document it.
mod policy {
    #![allow(non_snake_case)]
    use windows::Win32::Media::Audio::ERole;

    #[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: windows_core::IUnknown {
        fn GetMixFormat(
            &self,
            id: windows_core::PCWSTR,
            format: *mut *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        fn GetDeviceFormat(
            &self,
            id: windows_core::PCWSTR,
            default: i32,
            format: *mut *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        fn ResetDeviceFormat(&self, id: windows_core::PCWSTR) -> windows_core::HRESULT;
        fn SetDeviceFormat(
            &self,
            id: windows_core::PCWSTR,
            a: *mut core::ffi::c_void,
            b: *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        fn GetProcessingPeriod(
            &self,
            id: windows_core::PCWSTR,
            default: i32,
            a: *mut i64,
            b: *mut i64,
        ) -> windows_core::HRESULT;
        fn SetProcessingPeriod(
            &self,
            id: windows_core::PCWSTR,
            a: *mut i64,
        ) -> windows_core::HRESULT;
        fn GetShareMode(
            &self,
            id: windows_core::PCWSTR,
            mode: *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        fn SetShareMode(
            &self,
            id: windows_core::PCWSTR,
            mode: *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        fn GetPropertyValue(
            &self,
            id: windows_core::PCWSTR,
            key: *const core::ffi::c_void,
            value: *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        fn SetPropertyValue(
            &self,
            id: windows_core::PCWSTR,
            key: *const core::ffi::c_void,
            value: *mut core::ffi::c_void,
        ) -> windows_core::HRESULT;
        pub fn SetDefaultEndpoint(
            &self,
            id: windows_core::PCWSTR,
            role: ERole,
        ) -> windows_core::HRESULT;
        fn SetEndpointVisibility(
            &self,
            id: windows_core::PCWSTR,
            visible: i32,
        ) -> windows_core::HRESULT;
    }
}
use policy::IPolicyConfig;

const POLICY_CONFIG: windows_core::GUID =
    windows_core::GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// The device becomes the default one for everything, as the quick settings of Windows do it.
pub fn set_default(device: &str) -> Result<()> {
    let id = windows_core::HSTRING::from(device);
    // SAFETY: the apartment of this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // SAFETY: COM calls on a live object with a text that lives during them.
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy
                .SetDefaultEndpoint(windows_core::PCWSTR(id.as_ptr()), role)
                .ok()?;
        }
    }
    Ok(())
}

/// The open device, until another one is the default.
struct Open {
    id: String,
    name: String,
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
    pub fn name(&self) -> String {
        self.open
            .as_ref()
            .map(|o| o.name.clone())
            .unwrap_or_default()
    }

    /// From 0 to 1.
    pub fn set(&self, level: f32) {
        if let Some(open) = &self.open {
            // SAFETY: a call on a live object.
            let _ = unsafe {
                open.volume
                    .SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null())
            };
        }
    }

    pub fn toggle_mute(&self) {
        if let Some(open) = &self.open {
            // SAFETY: calls on a live object.
            unsafe {
                if let Ok(muted) = open.volume.GetMute() {
                    let _ = open.volume.SetMute(!muted.as_bool(), std::ptr::null());
                }
            }
        }
    }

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
            name: friendly_name(device).unwrap_or_default(),
            volume,
            listener,
        })
    }
}
