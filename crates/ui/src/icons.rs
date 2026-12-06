//! Icons of files and apps from the shell.

use crate::Pixels;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO};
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

/// A photo (an account picture, …) as a picture without transparency, about `size` pixels wide.
pub fn shell_photo(path: &str, size: u32) -> Result<Pixels> {
    let ask = size as i32;
    // SAFETY: COM calls on live objects; the bitmap is deleted after its pixels are read.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let bitmap = item.GetImage(SIZE { cx: ask, cy: ask }, SIIGBF_RESIZETOFIT)?;
        let pixels = read(bitmap);
        let _ = DeleteObject(bitmap.into());
        let mut pixels = pixels?;
        // a photo has no alpha: Windows leaves it 0
        for a in pixels.data.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
        Ok(pixels)
    }
}

/// The icon of this program (its first icon resource), `size` pixels wide.
pub fn own_icon(size: u32) -> Option<Pixels> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
    };
    use windows::core::PCWSTR;
    // SAFETY: the icon of the own exe at the size asked for; destroyed after its pixels are read.
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let s = size as i32;
        let image = LoadImageW(
            Some(module.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            s,
            s,
            LR_DEFAULTCOLOR,
        )
        .ok()?;
        let icon = HICON(image.0);
        let pixels = icon_pixels(icon, size).ok();
        let _ = DestroyIcon(icon);
        pixels
    }
}

/// The picture of an icon, `size` pixels wide.
pub fn icon_pixels(icon: HICON, size: u32) -> Result<Pixels> {
    let mut info = ICONINFO::default();
    // SAFETY: the bitmaps Windows gives are deleted after their pixels are read.
    unsafe {
        GetIconInfo(icon, &mut info)?;
        let color = if info.hbmColor.is_invalid() {
            Err(windows::core::Error::empty())
        } else {
            read(info.hbmColor)
        };
        let mask = read(info.hbmMask);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        Ok(join(color?, &mask?).scaled(size))
    }
}

/// The colours of an icon with their transparency. Old icons have it in the mask (white = nothing there).
fn join(mut color: Pixels, mask: &Pixels) -> Pixels {
    let old = color.data.iter().skip(3).step_by(4).all(|&a| a == 0);
    if old && mask.data.len() >= color.data.len() {
        for (c, m) in color
            .data
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(mask.data.as_chunks::<4>().0)
        {
            c[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    for c in color.data.as_chunks_mut::<4>().0 {
        let a = c[3] as u32;
        for v in &mut c[..3] {
            *v = ((*v as u32 * a + 127) / 255) as u8;
        }
    }
    color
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{IDI_INFORMATION, LoadIconW};

    #[test]
    fn transparency_of_icons() {
        let px = |data: &[u8]| Pixels {
            w: data.len() as u32 / 4,
            h: 1,
            data: data.to_vec(),
        };
        let old = join(
            px(&[10, 20, 30, 0, 9, 9, 9, 0]),
            &px(&[0, 0, 0, 0, 255, 255, 255, 0]),
        );
        assert_eq!(old.data, [10, 20, 30, 255, 0, 0, 0, 0]);
        let new = join(px(&[255, 100, 0, 128]), &px(&[0; 4]));
        assert_eq!(new.data, [128, 50, 0, 128]);
        // SAFETY: an icon of Windows.
        let icon = unsafe { LoadIconW(None, IDI_INFORMATION) }.unwrap();
        let picture = icon_pixels(icon, 20).unwrap();
        assert_eq!((picture.w, picture.data.len()), (20, 1600));
        let alpha = |x: usize, y: usize| picture.data[(y * 20 + x) * 4 + 3];
        assert!(alpha(10, 10) > 250 && alpha(0, 0) == 0);
    }
}
