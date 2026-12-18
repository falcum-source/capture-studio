//! Windows may expose zero or more ACPI thermal zones. A missing counter
//! means unknown, never a made-up CPU temperature. Poll off the encoder.
use windows::{core::w, Win32::System::Performance::*};

pub struct Thermal {
    query: isize,
    counter: isize,
}
impl Thermal {
    pub fn open() -> Option<Self> {
        let mut probe = Self {
            query: 0,
            counter: 0,
        };
        unsafe {
            if PdhOpenQueryW(None, 0, &mut probe.query) != 0
                || PdhAddEnglishCounterW(
                    probe.query,
                    w!("\\Thermal Zone Information(*)\\Temperature"),
                    0,
                    &mut probe.counter,
                ) != 0
            {
                return None;
            }
        }
        Some(probe)
    }
    pub fn hottest(&self) -> Option<i32> {
        unsafe {
            let mut rows = [PDH_FMT_COUNTERVALUE_ITEM_W::default(); 128];
            let mut size = std::mem::size_of_val(&rows) as u32;
            let mut count = 0;
            if PdhCollectQueryData(self.query) != 0
                || PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    Some(rows.as_mut_ptr()),
                ) != 0
            {
                return None;
            }
            rows.iter()
                .take(count as usize)
                .filter(|r| r.FmtValue.CStatus <= 1)
                .map(|r| (r.FmtValue.Anonymous.doubleValue - 273.15).round() as i32)
                .filter(|t| (0..=140).contains(t))
                .max()
        }
    }
}
impl Drop for Thermal {
    fn drop(&mut self) {
        unsafe {
            if self.query != 0 {
                PdhCloseQuery(self.query);
            }
        }
    }
}
