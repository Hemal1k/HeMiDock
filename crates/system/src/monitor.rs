//! The system monitor (SystemMonitor of the original): processor and memory in %, the graphics card (its 3D engines, as
//! Task Manager) and its memory, and the network speed down and up.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{HSTRING, PCWSTR, w};

/// One reading.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub cpu: f64,
    pub ram: f64,
    /// None when it cannot be read (or is not asked for).
    pub gpu: Option<f64>,
    /// Video memory in use (bytes) and the size of the card (0 unknown).
    pub vram: Option<(f64, u64)>,
    /// Bytes per second.
    pub down: f64,
    pub up: f64,
}

/// Keeps what a rate needs: the previous reading.
#[derive(Default)]
pub struct Monitor {
    idle: u64,
    total: u64,
    received: u64,
    sent: u64,
    at: Option<std::time::Instant>,
    last: Sample,
    gpu: Option<Gpu>,
    gpu_failed: bool,
    vram_total: Option<u64>,
}

struct Gpu {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    memory: Option<PDH_HCOUNTER>,
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: an own query.
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn value(t: FILETIME) -> u64 {
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

impl Monitor {
    /// A reading at most every half a second (several bars ask): `gpu` also reads the graphics card.
    pub fn sample(&mut self, gpu: bool) -> Sample {
        let now = std::time::Instant::now();
        if let Some(at) = self.at
            && now - at < std::time::Duration::from_millis(500)
        {
            return self.last;
        }
        let mut s = Sample {
            cpu: self.last.cpu,
            ram: self.last.ram,
            ..Sample::default()
        };
        if gpu {
            s.gpu = self.read_gpu(&mut s.vram);
        }
        let (mut idle, mut kernel, mut user) = Default::default();
        // SAFETY: local out values.
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_ok() {
            // the kernel time includes the idle time
            let total = value(kernel) + value(user);
            let idle = value(idle);
            if self.total != 0 && total > self.total {
                let busy = (idle - self.idle.min(idle)) as f64 / (total - self.total) as f64;
                s.cpu = 100.0 * (1.0 - busy);
            }
            self.idle = idle;
            self.total = total;
        }
        let mut memory = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: a local struct with its size.
        if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() {
            s.ram = f64::from(memory.dwMemoryLoad);
        }
        if let Some((rx, tx)) = network_bytes() {
            if let Some(at) = self.at {
                let seconds = (now - at).as_secs_f64().max(0.5);
                s.down = rx.saturating_sub(self.received) as f64 / seconds;
                s.up = tx.saturating_sub(self.sent) as f64 / seconds;
            }
            (self.received, self.sent) = (rx, tx);
        }
        s.cpu = s.cpu.clamp(0.0, 100.0);
        self.at = Some(now);
        self.last = s;
        s
    }

    /// The sum of the 3D engines of all processes in %, and the video memory of the card that uses the most.
    fn read_gpu(&mut self, vram: &mut Option<(f64, u64)>) -> Option<f64> {
        if self.gpu_failed {
            return None;
        }
        let Some(gpu) = &self.gpu else {
            self.gpu = open_gpu();
            self.gpu_failed = self.gpu.is_none();
            // a rate needs two samples: the first value comes a second later
            return Some(0.0);
        };
        // SAFETY: an own query.
        if unsafe { PdhCollectQueryData(gpu.query) } != 0 {
            return None;
        }
        if let Some(memory) = gpu.memory
            && let Some(used) = read_array(memory, true)
        {
            let total = *self.vram_total.get_or_insert_with(vram_total);
            *vram = Some((used, total));
        }
        read_array(gpu.engines, false).map(|sum| sum.clamp(0.0, 100.0))
    }
}

fn open_gpu() -> Option<Gpu> {
    let mut query = PDH_HQUERY::default();
    // SAFETY: local out values; the counter paths are static texts.
    unsafe {
        if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
            return None;
        }
        let mut engines = PDH_HCOUNTER::default();
        let path = w!(r"\GPU Engine(*engtype_3D)\Utilization Percentage");
        if PdhAddEnglishCounterW(query, path, 0, &mut engines) != 0 {
            PdhCloseQuery(query);
            return None;
        }
        // video memory in use: the graphics card that uses the most (a laptop also has the one in the processor)
        let mut memory = PDH_HCOUNTER::default();
        let path = w!(r"\GPU Adapter Memory(*)\Dedicated Usage");
        let memory = (PdhAddEnglishCounterW(query, path, 0, &mut memory) == 0).then_some(memory);
        PdhCollectQueryData(query);
        Some(Gpu {
            query,
            engines,
            memory,
        })
    }
}

/// The sum of a counter over its instances (the largest one with `max`).
fn read_array(counter: PDH_HCOUNTER, max: bool) -> Option<f64> {
    // PDH_FMT_NOCAP100: more than 100 % of an engine stays
    let format = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
    let (mut size, mut count) = (0u32, 0u32);
    // SAFETY: first the size, then a buffer of that size; the items lie at its start.
    unsafe {
        PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None);
        if size == 0 {
            return Some(0.0);
        }
        let item = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(item.div_ceil(8))];
        let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, Some(items)) != 0 {
            return None;
        }
        let list = std::slice::from_raw_parts(items, count as usize);
        let values = list
            .iter()
            .filter(|i| i.FmtValue.CStatus == 0)
            .map(|i| i.FmtValue.Anonymous.doubleValue);
        Some(if max {
            values.fold(0.0, f64::max)
        } else {
            values.sum()
        })
    }
}

/// The dedicated memory of the largest graphics card, from its driver entry.
fn vram_total() -> u64 {
    let class = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut best = 0;
    for n in 0..32 {
        let key = HSTRING::from(format!(r"{class}\{n:04}"));
        let mut size = 8u32;
        let mut v = 0u64;
        // SAFETY: a local value with its size.
        let read = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &key,
                w!("HardwareInformation.qwMemorySize"),
                RRF_RT_REG_QWORD | RRF_RT_REG_BINARY,
                None,
                Some((&raw mut v).cast()),
                Some(&mut size),
            )
        };
        if read.is_ok() {
            best = best.max(v);
        }
    }
    best
}

/// Bytes received and sent by the connected adapters (not the loopback).
fn network_bytes() -> Option<(u64, u64)> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: Windows allocates the table, it is freed below.
    unsafe {
        GetIfTable2(&mut table).ok().ok()?;
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let (mut rx, mut tx) = (0, 0);
        for r in rows {
            // 24: the software loopback; the filters of an adapter (bit 2) would count it again
            if r.OperStatus != IfOperStatusUp
                || r.Type == 24
                || r.InterfaceAndOperStatusFlags._bitfield & 2 != 0
            {
                continue;
            }
            rx += r.InOctets;
            tx += r.OutOctets;
        }
        FreeMibTable(table.cast());
        Some((rx, tx))
    }
}

/// Bytes per second as "350 kB/s" or "1,2 MB/s" (`comma`: the decimal comma of the region).
pub fn speed(bytes: f64, comma: bool) -> String {
    let text = if bytes >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes / (1024.0 * 1024.0))
    } else {
        format!("{:.0} kB/s", bytes / 1024.0)
    };
    if comma { text.replace('.', ",") } else { text }
}

/// Video memory in use: "VRAM 35 %" with the size known, else "VRAM 2,1 GB"; "VRAM –" when unknown.
pub fn vram_text(vram: Option<(f64, u64)>, comma: bool) -> String {
    match vram {
        None => "VRAM –".into(),
        Some((used, total)) if total > 0 => {
            format!("VRAM {:.0} %", (used * 100.0 / total as f64).min(100.0))
        }
        Some((used, _)) => {
            let text = format!("VRAM {:.1} GB", used / (1024.0 * 1024.0 * 1024.0));
            if comma { text.replace('.', ",") } else { text }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        assert_eq!(speed(350.0 * 1024.0, true), "350 kB/s");
        assert_eq!(speed(1.25 * 1024.0 * 1024.0, true), "1,2 MB/s");
        assert_eq!(vram_text(Some((512.0, 1024)), true), "VRAM 50 %");
        assert_eq!(vram_text(None, false), "VRAM –");
        assert_eq!(
            vram_text(Some((2.0 * 1073741824.0, 0)), false),
            "VRAM 2.0 GB"
        );
    }
}
