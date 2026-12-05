//! Own pictures, as HeMiDock's OwnPicture: the Start button in five looks, and an image file or the icon of a program
//! as its picture. Images are copied into the settings folder (they stay when the original is moved or deleted),
//! programs and shortcuts are kept by their path (their icon is used).

use logic::text::t;
use std::path::{Path, PathBuf};
use ui::{Color, Painter, Palette, Pixels, Rect};

/// Files whose icon is the picture; .ico is copied as an image.
const ICON_FILES: [&str; 4] = ["exe", "lnk", "dll", "ico"];

/// The colours of the dots of the app grid.
const DOTS: [u32; 9] = [
    0xFFFF_5F57,
    0xFFFE_BC2E,
    0xFF28_C840,
    0xFF4C_A3FF,
    0xFFAF_7BFF,
    0xFFFF_7AB6,
    0xFF36_D1C4,
    0xFFFF_9F1A,
    0xFF8E_8E93,
];

fn extension(file: &str) -> String {
    Path::new(file)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Windows' dialog for a file, with the pictures and programs a picture can be made of.
pub fn ask(owner: windows::Win32::Foundation::HWND) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
    };
    let filter: Vec<u16> = format!(
        "{}\0*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.ico;*.exe;*.lnk\0\0",
        t("Pictures")
    )
    .encode_utf16()
    .collect();
    let mut file = vec![0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: windows::core::PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: the struct, the filter and the buffer live during the call.
    let chosen = unsafe { GetOpenFileNameW(&mut dialog) }.as_bool();
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    chosen.then(|| String::from_utf16_lossy(&file[..end]))
}

/// An image file, or the icon of a program, shortcut or .ico; None when it cannot be read.
pub fn load(file: &str, px: u32) -> Option<Pixels> {
    if file.trim().is_empty() || !Path::new(file).exists() {
        return None;
    }
    if ICON_FILES.contains(&extension(file).as_str()) {
        return ui::shell_icon(file, px).ok();
    }
    Pixels::decode(&std::fs::read(file).ok()?).ok()
}

/// The picture of the Start button: an image is copied as "start-button.<ext>" into the settings folder (the old one
/// goes), a program or shortcut stays where it is. Without a folder (no test copy) the file is used where it is.
pub fn import_start(file: &str, folder: Option<&Path>) -> std::io::Result<String> {
    let ext = extension(file);
    let Some(folder) = folder.filter(|_| !ICON_FILES.contains(&ext.as_str()) || ext == "ico")
    else {
        return Ok(file.to_string());
    };
    std::fs::create_dir_all(folder)?;
    for old in std::fs::read_dir(folder)?.flatten() {
        if old
            .file_name()
            .to_string_lossy()
            .starts_with("start-button.")
        {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let target: PathBuf = folder.join(format!("start-button.{ext}"));
    std::fs::copy(file, &target)?;
    Ok(target.to_string_lossy().to_string())
}

/// The picture of a dock icon: a copy with its own name in the folder Icons of the settings; a program or shortcut stays
/// where it is.
pub fn import_icon(file: &str, folder: Option<&Path>) -> std::io::Result<String> {
    let ext = extension(file);
    let Some(folder) = folder.filter(|_| !ICON_FILES.contains(&ext.as_str()) || ext == "ico")
    else {
        return Ok(file.to_string());
    };
    let dir = folder.join("Icons");
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let target = dir.join(format!("{stamp:x}.{ext}"));
    std::fs::copy(file, &target)?;
    Ok(target.to_string_lossy().to_string())
}

/// The Start button in a square of `slot` with the icon `size`: 0 = the logo (blue gradient), 1 = the logo in one
/// colour, 2 = the app grid (3 × 3 coloured dots), 3 = the grid in one colour, 4 = the own picture (the logo while
/// there is none). One colour is the accent when the settings have their own, else the text.
pub fn start_icon(p: &Painter, look: i32, own: Option<&Pixels>, slot: f32, size: f32, mono: Color) {
    match (look, own) {
        (4, Some(picture)) => {
            let edge = (slot - size) / 2.0;
            p.picture(picture, Rect::new(edge, edge, size, size));
        }
        (2 | 3, _) => {
            let grid = size * 0.72;
            let unit = grid / 22.0;
            let edge = (slot - grid) / 2.0;
            for (i, argb) in DOTS.iter().enumerate() {
                let (x, y) = ((i % 3) as f32 * 8.25, (i / 3) as f32 * 8.25);
                let r = Rect::new(edge + x * unit, edge + y * unit, 5.5 * unit, 5.5 * unit);
                let color = if look == 3 { mono } else { Color(*argb) };
                p.fill(r, r.w / 2.0, color);
            }
        }
        _ => {
            // the logo, drawn on a grid of 100 units
            let logo = size * 0.86;
            let (unit, edge) = (logo / 100.0, (slot - logo) / 2.0);
            p.at(edge, edge, |p| {
                for (x, y, radius) in [
                    (0.0, 0.0, 15.0),
                    (55.0, 0.0, 15.0),
                    (0.0, 55.0, 15.0),
                    (55.0, 55.0, 22.5),
                ] {
                    let r = Rect::new(x * unit, y * unit, 45.0 * unit, 45.0 * unit);
                    if look == 1 {
                        p.fill(r, radius * unit, mono);
                    } else {
                        let (from, to) = (Color(0xFF60_CDFF), Color(0xFF00_78D4));
                        p.fill_gradient(r, radius * unit, logo, from, to);
                    }
                }
            });
        }
    }
}

/// The one colour of the Start button.
pub fn mono(accent_mode: i32, c: &Palette) -> Color {
    if accent_mode == 1 { c.accent } else { c.text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_stay_images_are_copied() {
        let folder = std::env::temp_dir().join(format!("hemidockrs-own-{}", std::process::id()));
        let image = folder.join("in").join("logo.png");
        std::fs::create_dir_all(image.parent().unwrap()).unwrap();
        std::fs::write(&image, b"png").unwrap();
        let out = folder.join("out");
        assert_eq!(
            import_start(r"C:\Windows\notepad.exe", Some(&out)).unwrap(),
            r"C:\Windows\notepad.exe"
        );
        let copied = import_start(&image.to_string_lossy(), Some(&out)).unwrap();
        assert!(copied.ends_with("start-button.png") && Path::new(&copied).exists());
        assert!(load("", 32).is_none());
        let _ = std::fs::remove_dir_all(folder);
    }
}
