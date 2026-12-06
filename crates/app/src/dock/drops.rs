//! Things dragged onto the dock from other programs (`Root_Drop`, `Bin_Drop` and the drop on an app of the original):
//! files and links are pinned, files dropped on an app open with it (on a folder: the folder opens), files dropped on
//! the Recycle Bin go there.

use super::{Dock, Part};
use crate::layout::Extra;
use config::Pin;
use logic::text::{t, t1};
use logic::web_pin;
use shell::programs;
use std::path::Path;
use std::time::Instant;
use ui::{DropEffect, DropHandler, Dropped, web_address};
use windows::core::Result;

/// What a drop at a place does.
#[derive(Clone, Debug, PartialEq)]
enum Drop {
    Nothing,
    /// Into the Recycle Bin.
    Bin,
    /// Opened with the app, or the folder of a pin opened.
    OpenWith(usize),
    /// Pinned: the files, or a web address.
    Pin,
}

impl Dock {
    fn drop_at(&self, x: f32, y: f32, what: &Dropped) -> Drop {
        let files = !what.files.is_empty();
        match self.under(x, y) {
            Some(Part::Extra(Extra::Bin)) if files => return Drop::Bin,
            Some(Part::App(i)) if files => {
                let look = self.look();
                if let Some(e) = look.entries.get(i)
                    && e.program.as_deref().is_some_and(opens_files)
                {
                    return Drop::OpenWith(i);
                }
            }
            _ => {}
        }
        let web = what.text.as_deref().and_then(web_address).is_some();
        if (files || web) && self.save.is_some() {
            Drop::Pin
        } else {
            Drop::Nothing
        }
    }

    pub(super) fn pin_paths(&self, files: &[String]) -> Result<()> {
        let new: Vec<Pin> = files
            .iter()
            .filter(|f| {
                !self
                    .pins
                    .borrow()
                    .iter()
                    .any(|p| p.path.as_deref().is_some_and(|q| q.eq_ignore_ascii_case(f)))
            })
            .map(|f| {
                let path = Path::new(f);
                // a folder by its name, a program by what Windows calls it
                let name = if path.is_dir() {
                    path.file_name().map(|n| n.to_string_lossy().into_owned())
                } else {
                    programs::name(f)
                };
                Pin {
                    path: Some(f.clone()),
                    name,
                    ..Default::default()
                }
            })
            .collect();
        if new.is_empty() {
            return Ok(());
        }
        self.change_pins(|pins| pins.extend(new))
    }

    /// A shortcut in the folder `WebPins` of the settings; the icon of the site comes a moment later.
    fn pin_web(&self, url: &str) -> Result<()> {
        let (Some(folder), Some(host)) = (&self.save, web_pin::host(url)) else {
            return Ok(());
        };
        let folder = folder.join("WebPins");
        let name = web_pin::file_name(&host);
        let mut file = folder.join(format!("{name}.url"));
        let mut n = 2;
        while file.exists() {
            file = folder.join(format!("{name} {n}.url"));
            n += 1;
        }
        let written = std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(&file, web_pin::shortcut(url)));
        if let Err(e) = written {
            crate::diag::error("web pin", &e.to_string());
            return Ok(());
        }
        let file = file.to_string_lossy().into_owned();
        self.change_pins(|pins| {
            pins.push(Pin {
                path: Some(file.clone()),
                name: Some(host.clone()),
                ..Default::default()
            });
        })?;
        // the icon on a thread of its own, then into the pin
        let (came, waker) = (self.web_icons.clone(), self.window.waker());
        let url = url.to_string();
        std::thread::spawn(move || {
            if let Some(icon) = site_icon(&url, &file) {
                came.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((file, icon));
                waker.wake();
            }
        });
        Ok(())
    }

    /// The icons of web pins that came.
    pub(super) fn take_web_icons(&self) -> Result<()> {
        let came: Vec<(String, String)> = std::mem::take(
            &mut *self
                .web_icons
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if came.is_empty() {
            return Ok(());
        }
        self.change_pins(|pins| {
            for (file, icon) in &came {
                if let Some(pin) = pins.iter_mut().find(|p| {
                    p.path
                        .as_deref()
                        .is_some_and(|q| q.eq_ignore_ascii_case(file))
                }) {
                    pin.icon_path = Some(icon.clone());
                }
            }
        })
    }

    fn open_with(&self, i: usize, files: &[String]) -> Result<()> {
        let look = self.look();
        let Some(e) = look.entries.get(i) else {
            return Ok(());
        };
        let Some(program) = e.program.as_deref() else {
            return Ok(());
        };
        if Path::new(program).is_dir() {
            programs::open("explorer.exe", &format!("\"{program}\""), false);
            return Ok(());
        }
        let arguments: Vec<String> = files.iter().map(|f| format!("\"{f}\"")).collect();
        programs::open(program, &arguments.join(" "), false);
        self.starting
            .borrow_mut()
            .insert(e.key().into(), Instant::now());
        self.draw_marks()
    }

    fn take_drop(&self, x: f32, y: f32, what: Dropped) -> Result<()> {
        match self.drop_at(x, y, &what) {
            Drop::Nothing => Ok(()),
            Drop::Bin => {
                shell::recycle_bin::delete(&what.files);
                self.update_bin(true)
            }
            Drop::OpenWith(i) => self.open_with(i, &what.files),
            Drop::Pin if !what.files.is_empty() => self.pin_paths(&what.files),
            Drop::Pin => match what.text.as_deref().and_then(web_address) {
                Some(url) => self.pin_web(&url),
                None => Ok(()),
            },
        }
    }
}

/// A program file that is there, or a folder (`ExePath` exists, or `IsFolder`).
fn opens_files(program: &str) -> bool {
    !program.starts_with("shell:") && Path::new(program).exists()
}

impl DropHandler for Dock {
    fn over(&self, x: f32, y: f32, what: &Dropped) -> (DropEffect, Option<String>) {
        match self.drop_at(x, y, what) {
            Drop::Nothing => (DropEffect::None, None),
            Drop::Bin => (DropEffect::Move, None),
            Drop::OpenWith(i) => {
                let look = self.look();
                let e = &look.entries[i];
                let folder = e.program.as_deref().is_some_and(|p| Path::new(p).is_dir());
                let caption = if folder {
                    t1("Open {0}", &e.name)
                } else {
                    e.name.clone()
                };
                (DropEffect::Copy, Some(caption))
            }
            Drop::Pin => (DropEffect::Link, Some(t("Pin to taskbar").into())),
        }
    }

    fn leave(&self) {}

    fn dropped(&self, x: f32, y: f32, what: Dropped) {
        if let Err(e) = self.take_drop(x, y, what) {
            crate::diag::error("drop", &e.to_string());
        }
    }
}

/// The icon named by the page, otherwise `/favicon.ico`, saved next to the shortcut (`SiteIcon`).
fn site_icon(url: &str, file: &str) -> Option<String> {
    let html = system::web::get_text(url).unwrap_or_default();
    let base = file.strip_suffix(".url").unwrap_or(file);
    web_pin::icon_addresses(url, &html)
        .into_iter()
        .find_map(|u| {
            let bytes = system::web::get_bytes(&u).ok()?;
            let kind = web_pin::picture_kind(&bytes)?;
            let path = format!("{base}.{kind}");
            std::fs::write(&path, bytes).ok()?;
            Some(path)
        })
}
