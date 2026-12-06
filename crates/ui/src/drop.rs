//! Things dragged from other programs onto a window (OLE): files from Explorer, links from a browser. The window says
//! what a drop at a place would do (with a caption at the cursor, as WinUI's `DragUIOverride`), and gets the drop.

use crate::Window;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM,
    TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
    DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, DROPDESCRIPTION, DROPIMAGE_COPY, DROPIMAGE_INVALID, DROPIMAGE_LABEL,
    DROPIMAGE_LINK, DROPIMAGE_MOVE, DROPIMAGE_NONE, DragQueryFileW, HDROP, IDropTargetHelper,
};
use windows::core::{Ref, Result, implement, w};

/// What is dragged: the paths of files and folders, or a web address.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dropped {
    pub files: Vec<String>,
    pub text: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropEffect {
    None,
    Copy,
    Move,
    Link,
}

pub trait DropHandler {
    /// What a drop at `x`, `y` (points in the window) would do, and the caption at the cursor.
    fn over(&self, x: f32, y: f32, what: &Dropped) -> (DropEffect, Option<String>);
    /// The drag left the window or was given up.
    fn leave(&self);
    fn dropped(&self, x: f32, y: f32, what: Dropped);
}

#[implement(IDropTarget)]
struct Target {
    window: Weak<Window>,
    handler: Weak<dyn DropHandler>,
    helper: Option<IDropTargetHelper>,
    seen: RefCell<Option<Dropped>>,
    data: RefCell<Option<IDataObject>>,
}

impl Window {
    /// Files and links can be dropped on the window from now on.
    pub fn accept_drops(self: &Rc<Self>, handler: Weak<dyn DropHandler>) -> Result<()> {
        // SAFETY: plain COM calls on the thread of the window (OLE was started there, see `Ui::new`).
        let helper =
            unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok() };
        let target: IDropTarget = Target {
            window: Rc::downgrade(self),
            handler,
            helper,
            seen: RefCell::default(),
            data: RefCell::default(),
        }
        .into();
        // SAFETY: the window lives on this thread; Windows keeps its own reference to the target.
        unsafe { RegisterDragDrop(self.hwnd(), &target) }
    }
}

impl Target {
    fn hwnd(&self) -> HWND {
        self.window.upgrade().map(|w| w.hwnd()).unwrap_or_default()
    }

    /// The point in points of the window.
    fn at(&self, pt: &POINTL) -> (f32, f32) {
        let Some(window) = self.window.upgrade() else {
            return (0.0, 0.0);
        };
        let mut p = POINT { x: pt.x, y: pt.y };
        // SAFETY: a live window of this thread.
        let _ = unsafe { ScreenToClient(window.hwnd(), &mut p) };
        let scale = window.scale();
        (p.x as f32 / scale, p.y as f32 / scale)
    }

    /// Asks the window and answers Windows: the effect within what the source allows, the caption.
    fn ask(&self, pt: &POINTL, effect: *mut DROPEFFECT) {
        let allowed = if effect.is_null() {
            DROPEFFECT_NONE
        } else {
            // SAFETY: Windows gives a valid pointer.
            unsafe { *effect }
        };
        let (x, y) = self.at(pt);
        let seen = self.seen.borrow().clone().unwrap_or_default();
        let (wanted, caption) = match self.handler.upgrade() {
            Some(h) => h.over(x, y, &seen),
            None => (DropEffect::None, None),
        };
        let mut chosen = match wanted {
            DropEffect::None => DROPEFFECT_NONE,
            DropEffect::Copy => DROPEFFECT_COPY,
            DropEffect::Move => DROPEFFECT_MOVE,
            DropEffect::Link => DROPEFFECT_LINK,
        };
        // a source that does not allow it: the nearest it does
        if chosen != DROPEFFECT_NONE && (allowed.0 & chosen.0) == 0 {
            chosen = [DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE]
                .into_iter()
                .find(|e| allowed.0 & e.0 != 0)
                .unwrap_or(DROPEFFECT_NONE);
        }
        if !effect.is_null() {
            // SAFETY: as above.
            unsafe { *effect = chosen };
        }
        if let Some(data) = &*self.data.borrow() {
            describe(data, chosen, caption.as_deref());
        }
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.cloned();
        *self.seen.borrow_mut() = data.as_ref().map(read);
        *self.data.borrow_mut() = data.clone();
        self.ask(pt, effect);
        if let (Some(helper), Some(data)) = (&self.helper, &data) {
            let p = POINT { x: pt.x, y: pt.y };
            // SAFETY: COM call with live objects; a null effect pointer was turned into none above.
            let e = if effect.is_null() {
                DROPEFFECT_NONE
            } else {
                unsafe { *effect }
            };
            let _ = unsafe { helper.DragEnter(self.hwnd(), data, &p, e) };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.ask(pt, effect);
        if let Some(helper) = &self.helper {
            let p = POINT { x: pt.x, y: pt.y };
            // SAFETY: as in DragEnter.
            let e = if effect.is_null() {
                DROPEFFECT_NONE
            } else {
                unsafe { *effect }
            };
            let _ = unsafe { helper.DragOver(&p, e) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(helper) = &self.helper {
            // SAFETY: COM call.
            let _ = unsafe { helper.DragLeave() };
        }
        self.seen.take();
        self.data.take();
        if let Some(h) = self.handler.upgrade() {
            h.leave();
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.ask(pt, effect);
        let data = data.cloned();
        if let (Some(helper), Some(data)) = (&self.helper, &data) {
            let p = POINT { x: pt.x, y: pt.y };
            // SAFETY: as in DragEnter.
            let e = if effect.is_null() {
                DROPEFFECT_NONE
            } else {
                unsafe { *effect }
            };
            let _ = unsafe { helper.Drop(data, &p, e) };
        }
        let what = data.as_ref().map(read).unwrap_or_default();
        let (x, y) = self.at(pt);
        self.seen.take();
        self.data.take();
        // a drop that is not wanted here is no drop
        // SAFETY: as in ask.
        let none = effect.is_null() || unsafe { *effect } == DROPEFFECT_NONE;
        if let Some(h) = self.handler.upgrade() {
            if none {
                h.leave();
            } else {
                h.dropped(x, y, what);
            }
        }
        Ok(())
    }
}

fn format(cf: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

/// The files of the drag, or its address or text.
fn read(data: &IDataObject) -> Dropped {
    let mut out = Dropped::default();
    // SAFETY: the medium is read while it is held and given back with ReleaseStgMedium.
    unsafe {
        if let Ok(mut m) = data.GetData(&format(CF_HDROP.0)) {
            let drop = HDROP(m.u.hGlobal.0);
            let n = DragQueryFileW(drop, u32::MAX, None);
            for i in 0..n {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(drop, i, Some(&mut buf));
                out.files.push(String::from_utf16_lossy(&buf[..len]));
            }
            ReleaseStgMedium(&mut m);
        }
        let url = RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16;
        for cf in [url, CF_UNICODETEXT.0] {
            if out.text.is_some() || cf == 0 {
                continue;
            }
            if let Ok(mut m) = data.GetData(&format(cf)) {
                out.text = wide_text(&m);
                ReleaseStgMedium(&mut m);
            }
        }
    }
    out
}

fn wide_text(m: &STGMEDIUM) -> Option<String> {
    // SAFETY: the global memory is held by the medium; read within its size.
    unsafe {
        let g = m.u.hGlobal;
        let p = GlobalLock(g) as *const u16;
        if p.is_null() {
            return None;
        }
        let units = GlobalSize(g) / 2;
        let all = std::slice::from_raw_parts(p, units);
        let end = all.iter().position(|&c| c == 0).unwrap_or(units);
        let text = String::from_utf16_lossy(&all[..end]);
        let _ = GlobalUnlock(g);
        Some(text)
    }
}

/// The caption at the cursor (`DROPDESCRIPTION`), shown by the drag image of Windows.
fn describe(data: &IDataObject, effect: DROPEFFECT, caption: Option<&str>) {
    // the sign of the operation before the caption, as WinUI shows it
    let kind = match effect {
        e if e == DROPEFFECT_NONE => DROPIMAGE_NONE,
        e if e == DROPEFFECT_COPY => DROPIMAGE_COPY,
        e if e == DROPEFFECT_MOVE => DROPIMAGE_MOVE,
        e if e == DROPEFFECT_LINK => DROPIMAGE_LINK,
        _ if caption.is_some() => DROPIMAGE_LABEL,
        _ => DROPIMAGE_INVALID,
    };
    let mut message = [0u16; 260];
    for (slot, unit) in message
        .iter_mut()
        .zip(caption.unwrap_or("").encode_utf16().take(259))
    {
        *slot = unit;
    }
    let d = DROPDESCRIPTION {
        r#type: kind,
        szMessage: message,
        ..Default::default()
    };
    // SAFETY: a fresh global memory block with the description, given to the data object (it frees it).
    unsafe {
        let cf = RegisterClipboardFormatW(w!("DropDescription")) as u16;
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, size_of::<DROPDESCRIPTION>()) else {
            return;
        };
        let p = GlobalLock(g) as *mut DROPDESCRIPTION;
        if p.is_null() {
            return;
        }
        p.write(d);
        let _ = GlobalUnlock(g);
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: windows::Win32::System::Com::STGMEDIUM_0 { hGlobal: g },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        };
        let _ = data.SetData(&format(cf), &medium, true);
    }
}

/// A web address in dropped text (`WebPins.UrlOf`): http or https, otherwise none.
pub fn web_address(text: &str) -> Option<String> {
    let text = text.trim_end_matches('\0').trim();
    let lower = text.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if host_end == 0 || text.chars().any(char::is_whitespace) {
        return None;
    }
    // as Uri.AbsoluteUri: the scheme and the host in small letters, a bare host ends with a slash
    let scheme = lower.len() - rest.len();
    let path = &text[scheme + host_end..];
    let path = if path.is_empty() { "/" } else { path };
    Some(format!("{}{}", &lower[..scheme + host_end], path))
}

#[cfg(test)]
mod tests {
    #[test]
    fn web_addresses() {
        use super::web_address as w;
        assert_eq!(
            w("https://example.com/a\0").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(w(" HTTP://X.cz ").as_deref(), Some("http://x.cz/"));
        assert_eq!(w("https://X.cz/A?b").as_deref(), Some("https://x.cz/A?b"));
        assert_eq!(w("ftp://x.cz"), None);
        assert_eq!(w("https://"), None);
        assert_eq!(w("hello world"), None);
    }
}
