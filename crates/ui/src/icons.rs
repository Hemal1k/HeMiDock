//! Icons of files and apps from the shell.

use crate::Pixels;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
    SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, HICON, ICONINFO};
use windows::core::{HSTRING, Result};

/// The icon of a file or of `shell:AppsFolder\…`, `size` pixels wide (`ShellItemIcon` of the original). An app without
/// big icons (7-Zip, the icon of a Remote Desktop shortcut) comes back at 128 px as its small icon in the middle of a
/// thin frame: then a smaller size is asked for, which the shell gives without the frame. The picture Windows gives
/// when it has no icon (an empty program) counts as none.
pub fn shell_icon(path: &str, size: u32) -> Result<Pixels> {
    // 128 pixels made smaller look better than the small pictures many programs have
    let first = size.max(128);
    let mut result: Option<Pixels> = None;
    for ask in [first, 96, 64, 48, 32].into_iter().filter(|&a| a <= first) {
        if result.is_some() && ask == first {
            continue;
        }
        let Ok(got) = shell_image(path, ask) else {
            break;
        };
        let framed = framed_small_icon(&got);
        result = Some(got);
        if !framed {
            break;
        }
    }
    let Some(mut icon) = result else {
        return Err(windows::core::Error::empty());
    };
    remove_stray_dots(&mut icon);
    if is_generic(&icon) {
        return Err(windows::core::Error::empty());
    }
    Ok(icon.scaled(size))
}

/// The picture of the shell for `path` at `ask` pixels (or the next bigger size).
fn shell_image(path: &str, ask: u32) -> Result<Pixels> {
    let ask = ask as i32;
    let flags = SIIGBF(SIIGBF_ICONONLY.0 | SIIGBF_BIGGERSIZEOK.0);
    // SAFETY: COM calls on live objects; the bitmap is deleted after its pixels are read.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let bitmap = item.GetImage(SIZE { cx: ask, cy: ask }, flags)?;
        let pixels = read(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

/// The shell's picture of a small icon blown up to a big size (`IsFramedSmallIcon` of the original): an opaque frame
/// along the edges, an empty ring inside it and the small icon in the middle. From every edge at 1/4, 1/2 and 3/4 of
/// it inwards: a thin line at the same depth (a round or a rounded logo has none at 1/4), then an empty gap. With
/// other display scaling the frame lies a few pixels inside and is fainter, so only the gap right behind the line
/// counts, not a fixed place.
fn framed_small_icon(p: &Pixels) -> bool {
    let (w, h) = (p.w as i32, p.h as i32);
    if w < 64 || h < 64 || p.data.len() < (w * h * 4) as usize {
        return false;
    }
    let a = |x: i32, y: i32| -> u8 {
        if x < 0 || y < 0 || x >= w || y >= h {
            return 0;
        }
        p.data[((y * w + x) * 4 + 3) as usize]
    };
    let limit = (w / 10).max(3);
    let gap = (w / 40).max(3);
    let side = |at: &dyn Fn(i32, i32) -> (i32, i32)| -> bool {
        let mut first = -1;
        for along in [w / 4, w / 2, w * 3 / 4] {
            let alpha = |d: i32| {
                let (x, y) = at(along, d);
                a(x, y)
            };
            let mut d = 0;
            while d < limit && alpha(d) <= 4 {
                d += 1;
            }
            if d >= limit || (first >= 0 && (d - first).abs() > 2) {
                return false;
            }
            if first < 0 {
                first = d;
            }
            // the line itself
            while d < limit + 3 && alpha(d) > 4 {
                d += 1;
            }
            if d - first > 4 {
                return false;
            }
            if (0..gap).any(|i| alpha(d + i) > 8) {
                return false;
            }
        }
        true
    };
    side(&|a, d| (a, d))
        && side(&|a, d| (a, h - 1 - d))
        && side(&|a, d| (d, a))
        && side(&|a, d| (w - 1 - d, a))
}

/// Specks around an icon (`RemoveStrayDots` of the original): with other display scaling the frame of a small icon
/// blown up is too faint to be found and only its corners stay, white dots around the icon. Small groups of pixels apart
/// from the drawing, outside the box of its biggest part, are cleared.
fn remove_stray_dots(icon: &mut Pixels) {
    let (w, h) = (icon.w as i32, icon.h as i32);
    if w < 32 || h < 32 || icon.data.len() < (w * h * 4) as usize {
        return;
    }
    let n = (w * h) as usize;
    let solid = |data: &[u8], i: usize| data[i * 4 + 3] >= 16;
    // 0 = not visited or empty, else the number of the group
    let mut group = vec![0usize; n];
    let mut sizes = vec![0usize];
    let mut boxes = vec![(0i32, 0i32, 0i32, 0i32)];
    let mut stack = vec![];
    for start in 0..n {
        if group[start] != 0 || !solid(&icon.data, start) {
            continue;
        }
        let id = sizes.len();
        let (mut count, mut x0, mut y0, mut x1, mut y1) = (0, w, h, 0, 0);
        group[start] = id;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = ((i as i32) % w, (i as i32) / w);
            count += 1;
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w || ny >= h {
                        continue;
                    }
                    let j = (ny * w + nx) as usize;
                    if group[j] == 0 && solid(&icon.data, j) {
                        group[j] = id;
                        stack.push(j);
                    }
                }
            }
        }
        sizes.push(count);
        boxes.push((x0, y0, x1, y1));
    }
    // one part only: nothing apart from it
    if sizes.len() <= 2 {
        return;
    }
    let main = (1..sizes.len())
        .max_by_key(|&g| (sizes[g], usize::MAX - g))
        .unwrap_or(1);
    let (bx0, by0, bx1, by1) = boxes[main];
    let small = ((w * h / 1000) as usize).max(4);
    let clear: Vec<bool> = (0..sizes.len())
        .map(|g| {
            let (x0, y0, x1, y1) = boxes[g];
            let outside = x1 < bx0 || x0 > bx1 || y1 < by0 || y0 > by1
                // in a corner of the box
                || (x1 < bx0 + w / 8 || x0 > bx1 - w / 8) && (y1 < by0 + h / 8 || y0 > by1 - h / 8);
            g != 0 && g != main && sizes[g] <= small && outside
        })
        .collect();
    let px = &mut icon.data;
    for i in 0..n {
        // the faint edge around a cleared speck goes with it
        if group[i] != 0 && clear[group[i]] {
            px[i * 4..i * 4 + 4].fill(0);
            continue;
        }
        if group[i] == 0 && px[i * 4 + 3] != 0 {
            let (x, y) = ((i as i32) % w, (i as i32) / w);
            let near = (-1..=1).any(|dy| {
                (-1..=1).any(|dx| {
                    let (nx, ny) = (x + dx, y + dy);
                    nx >= 0 && ny >= 0 && nx < w && ny < h && {
                        let g = group[(ny * w + nx) as usize];
                        g != 0 && clear[g]
                    }
                })
            });
            if near {
                px[i * 4..i * 4 + 4].fill(0);
            }
        }
    }
}

/// The picture Windows gives when it cannot read the icon of an app (`IsGeneric` of the original): the icon of an
/// empty program, taken once per size. File Explorer got it for a while and kept it; it is no icon then.
fn is_generic(icon: &Pixels) -> bool {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static GENERIC: Mutex<Option<HashMap<u32, Pixels>>> = Mutex::new(None);
    let known = GENERIC
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(&icon.w).cloned()));
    let generic = match known {
        Some(g) => g,
        None => {
            let empty = std::env::temp_dir().join("HeMiDock-generic.exe");
            if !empty.exists() && std::fs::write(&empty, []).is_err() {
                return false;
            }
            let Ok(got) = shell_image(&empty.to_string_lossy(), icon.w) else {
                return false;
            };
            if let Ok(mut g) = GENERIC.lock() {
                g.get_or_insert_default().insert(icon.w, got.clone());
            }
            got
        }
    };
    if generic.w != icon.w || generic.h != icon.h || generic.data.len() != icon.data.len() {
        return false;
    }
    let limit = icon.data.len() / 100;
    let differ = icon
        .data
        .iter()
        .zip(&generic.data)
        .filter(|(a, b)| a.abs_diff(**b) > 24)
        .count();
    differ <= limit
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

    /// A small icon blown up by the shell: a 1 px frame 4 px inside, empty ring, the icon in the middle.
    fn framed(w: u32) -> Pixels {
        let mut data = vec![0u8; (w * w * 4) as usize];
        for y in 0..w {
            for x in 0..w {
                let edge = (x == 4 || y == 4 || x == w - 5 || y == w - 5)
                    && (4..w - 4).contains(&x)
                    && (4..w - 4).contains(&y);
                let middle =
                    (w / 2 - 8..w / 2 + 8).contains(&x) && (w / 2 - 8..w / 2 + 8).contains(&y);
                if edge || middle {
                    data[((y * w + x) * 4 + 3) as usize] = 255;
                }
            }
        }
        Pixels { w, h: w, data }
    }

    #[test]
    fn small_icons_in_a_frame_are_found() {
        assert!(framed_small_icon(&framed(128)));
        // a full tile has no empty ring
        let full = Pixels {
            w: 128,
            h: 128,
            data: vec![255; 128 * 128 * 4],
        };
        assert!(!framed_small_icon(&full));
        assert!(!framed_small_icon(&framed(48)));
    }

    #[test]
    fn stray_dots_are_cleared() {
        let w = 64u32;
        let mut data = vec![0u8; (w * w * 4) as usize];
        let mut set = |x: u32, y: u32| data[((y * w + x) * 4 + 3) as usize] = 255;
        for y in 16..48 {
            for x in 16..48 {
                set(x, y);
            }
        }
        // a speck in the corner
        set(1, 1);
        let mut icon = Pixels { w, h: w, data };
        remove_stray_dots(&mut icon);
        assert_eq!(icon.data[((w + 1) * 4 + 3) as usize], 0);
        assert_eq!(icon.data[((20 * w + 20) * 4 + 3) as usize], 255);
    }
}
