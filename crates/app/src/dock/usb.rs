//! The button of the removable drives (`UsbButton` of the original): shown while a USB stick, card or outer disk is
//! connected; its menu opens the volumes and ejects a device, as the icon of Windows does.

use super::{Dock, Part};
use logic::text::{is_czech, t, t1};
use shell::programs;
use system::drives::{self, Device};
use ui::{MenuItem, Rect};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_TOPMOST, MessageBoxW};
use windows::core::{HSTRING, Result};

/// The glyph of the button and its width (the glyph of 15 and 8 on each side).
pub(super) const GLYPH: char = '\u{E88E}';
const WIDTH: f32 = 31.0;

impl Dock {
    /// The width of the button, 0 while it is not shown.
    pub(super) fn usb_width(&self) -> f32 {
        let s = &self.look().settings;
        // the top bar has the system icons
        let on_bar = s.top_bar && s.dock_position != 3 && s.sys_icons_on_bar;
        if s.show_removable && !on_bar && !self.removable.borrow().is_empty() {
            WIDTH
        } else {
            0.0
        }
    }

    pub(super) fn draw_usb(&self) -> Result<()> {
        let Some(l) = self.layers() else {
            return Ok(());
        };
        let (Some(layer), Some(r)) = (&l.usb, l.places.usb) else {
            return Ok(());
        };
        let (ui, r) = (self.window.ui(), Rect::new(0.0, 0.0, r.w, r.h));
        let colors = ui.palette();
        layer.draw(ui, |p| {
            if self.hot.get() == Some(Part::Usb) {
                p.fill(r, 4.0, colors.hover);
            }
            p.glyph(GLYPH, r, 15.0, colors.text);
        })
    }

    /// Each device with its volumes to open, ejecting it, and the device settings.
    pub(super) fn drives_menu(&self) -> Vec<MenuItem> {
        let mut items = vec![];
        for device in drives::now() {
            items.push(MenuItem::heading(' ', device.name.clone()));
            for v in &device.volumes {
                let free = v
                    .free
                    .map(|f| format!("  ·  {}", t1("{0} free", drives::size(f, is_czech()))))
                    .unwrap_or_default();
                let root = v.root.clone();
                items.push(MenuItem::new(
                    '\u{E838}',
                    format!("{}{free}", t1("Open {0}", &v.label)),
                    move || programs::open(&root, "", false),
                ));
            }
            let me = self.me.get().cloned().unwrap_or_default();
            items.push(MenuItem::new('\u{F847}', t("Eject"), move || {
                drives::eject(&device);
                watch_eject(device.clone());
                if let Some(d) = me.upgrade() {
                    let _ = d.update_status();
                }
            }));
            items.push(MenuItem::line());
        }
        items.push(MenuItem::new('\u{E713}', t("Device settings"), || {
            programs::open("ms-settings:connecteddevices", "", false);
        }));
        items
    }
}

/// After 5 seconds: a device still connected is in use (a message of Windows, a dialog would not fit into the dock).
fn watch_eject(device: Device) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if drives::now().iter().any(|d| d.number == device.number) {
            let text = t1(
                "{0} is in use and cannot be ejected. Close the files and apps that use it and try again.",
                &device.name,
            );
            // SAFETY: a plain call on this thread.
            unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(text),
                    &HSTRING::from(t("Eject")),
                    MB_ICONINFORMATION | MB_TOPMOST,
                )
            };
        }
    });
}
