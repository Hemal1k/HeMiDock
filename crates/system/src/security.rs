//! Windows Security for the shield among the status icons (`SecurityStatus` of the original): is Microsoft Defender
//! the active antivirus (Security Center), and what the badge of its icon in the notification area says.

use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::System::Variant::{VARIANT, VariantToStringAlloc, VariantToUInt32};
use windows::core::w;

/// The antivirus programs that are on: Defender among them, or none at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Antivirus {
    pub defender: bool,
    pub none: bool,
}

static LAST: Mutex<Option<(Instant, Option<Antivirus>)>> = Mutex::new(None);

/// Asks the Security Center at most once a minute; None when it cannot be asked. Slow: not on the thread of the windows.
pub fn antivirus() -> Option<Antivirus> {
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, known)) = *last
        && at.elapsed() < Duration::from_secs(60)
    {
        return known;
    }
    let now = read();
    *last = Some((Instant::now(), now));
    now
}

fn read() -> Option<Antivirus> {
    let server = crate::brightness::wmi_at(r"root\SecurityCenter2").ok()?;
    let rows = crate::brightness::query(
        &server,
        "SELECT displayName, productState FROM AntivirusProduct",
    )
    .ok()?;
    let mut on = vec![];
    for row in rows {
        let (mut name, mut state) = (VARIANT::default(), VARIANT::default());
        // SAFETY: COM calls on a live object with local variants.
        unsafe {
            if row
                .Get(w!("productState"), 0, &mut state, None, None)
                .is_err()
            {
                continue;
            }
            let Ok(state) = VariantToUInt32(&state) else {
                continue;
            };
            // 0x1000: on
            if (state >> 12) & 0xF != 1 {
                continue;
            }
            let _ = row.Get(w!("displayName"), 0, &mut name, None, None);
            let text = VariantToStringAlloc(&name).ok().map(|p| {
                let s = p.to_string().unwrap_or_default();
                windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
                s
            });
            on.push(text.unwrap_or_default());
        }
    }
    Some(Antivirus {
        defender: on.iter().any(|n| n.to_lowercase().contains("defender")),
        none: on.is_empty(),
    })
}

/// By the badge of the icon of Windows Security (BGRA, premultiplied): 0 nothing to do, 1 an action recommended
/// (yellow), 2 an action needed (red); the same in every language.
pub fn state_of(bgra: &[u8], w: u32, h: u32) -> u8 {
    let (mut yellow, mut red) = (0u32, 0u32);
    for px in bgra.as_chunks::<4>().0 {
        let a = u32::from(px[3]);
        if a < 160 {
            continue;
        }
        let (b, g, r) = (
            u32::from(px[0]) * 255 / a,
            u32::from(px[1]) * 255 / a,
            u32::from(px[2]) * 255 / a,
        );
        if r > 170 && g < 110 && b < 110 {
            red += 1;
        } else if r > 180 && g > 130 && b < 100 && r.abs_diff(g) < 90 {
            yellow += 1;
        }
    }
    // a few pixels of a badge, not a stray one
    let least = (w * h / 200).max(4);
    if red >= least {
        2
    } else if yellow >= least {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_badge_tells_the_state() {
        let fill = |bgra: [u8; 4]| -> Vec<u8> { bgra.repeat(16 * 16) };
        assert_eq!(state_of(&fill([200, 120, 0, 255]), 16, 16), 0);
        assert_eq!(state_of(&fill([30, 30, 220, 255]), 16, 16), 2);
        assert_eq!(state_of(&fill([20, 200, 240, 255]), 16, 16), 1);
        assert_eq!(state_of(&fill([30, 30, 220, 100]), 16, 16), 0);
        // asks the real Security Center (only reads), on a thread with COM as the watch has it
        // SAFETY: COM for this thread of the test.
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            )
        };
        eprintln!("antivirus: {:?}", antivirus());
    }
}
