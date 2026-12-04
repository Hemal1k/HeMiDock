//! Icons of files and apps from the shell.

use crate::Pixels;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY,
};
use windows::core::{HSTRING, Result};

/// The icon of a file or of `shell:AppsFolder\…`, `size` pixels wide.
pub fn shell_icon(path: &str, size: u32) -> Result<Pixels> {
    // 128 pixels made smaller look better than the small pictures many programs have
    let ask = size.max(128) as i32;
    // SAFETY: COM calls on live objects; the bitmap is deleted after its pixels are read.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let bitmap = item.GetImage(SIZE { cx: ask, cy: ask }, SIIGBF_ICONONLY)?;
        let pixels = read(bitmap);
        let _ = DeleteObject(bitmap.into());
        Ok(pixels?.scaled(size))
    }
}

/// # Safety
/// `bitmap` is a live bitmap that is not selected into a device context.
unsafe fn read(bitmap: HBITMAP) -> Result<Pixels> {
    // SAFETY: the buffers have the sizes passed with them.
    unsafe {
        let mut info = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        GetObjectW(bitmap.into(), size, Some((&raw mut info).cast()));
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let to = Some(data.as_mut_ptr().cast());
        let rows = GetDIBits(dc, bitmap, 0, h as u32, to, &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if rows == 0 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Pixels {
            w: w as u32,
            h: h as u32,
            data,
        })
    }
}
