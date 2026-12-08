//! A live picture of another window, drawn by Windows.

use crate::{Rect, Window};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::*;
use windows::core::Result;

pub struct Thumbnail(isize);

impl Thumbnail {
    pub fn new(on: &Window, of: HWND) -> Result<Thumbnail> {
        // SAFETY: a plain call; the thumbnail is given back in the end.
        unsafe { DwmRegisterThumbnail(on.hwnd(), of) }.map(Thumbnail)
    }

    /// The width divided by the height of the window.
    pub fn ratio(&self) -> Option<f32> {
        // SAFETY: the own thumbnail.
        let size = unsafe { DwmQueryThumbnailSourceSize(self.0) }.ok()?;
        (size.cx > 0 && size.cy > 0).then(|| size.cx as f32 / size.cy as f32)
    }

    /// As big as it fits in the middle of a part of `on`.
    pub fn show(&self, on: &Window, place: Rect) -> Result<()> {
        let place = fit(place, self.ratio().unwrap_or(1.0));
        let s = on.scale();
        let px = |v: f32| (v * s).round() as i32;
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: windows::Win32::Foundation::RECT {
                left: px(place.x),
                top: px(place.y),
                right: px(place.x + place.w),
                bottom: px(place.y + place.h),
            },
            opacity: 255,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
            ..Default::default()
        };
        // SAFETY: the own thumbnail and a local struct.
        unsafe { DwmUpdateThumbnailProperties(self.0, &p) }
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: the own thumbnail.
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}

fn fit(r: Rect, ratio: f32) -> Rect {
    let w = r.w.min(r.h * ratio);
    let h = w / ratio;
    Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_in_the_middle() {
        let r = Rect::new(10.0, 10.0, 100.0, 50.0);
        assert_eq!(fit(r, 4.0), Rect::new(10.0, 22.5, 100.0, 25.0));
        assert_eq!(fit(r, 1.0), Rect::new(35.0, 10.0, 50.0, 50.0));
    }
}
