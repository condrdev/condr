//! The performance counters Task Manager reads its GPU load from. They cover every vendor,
//! by engine and process, and name no GPU.
// The PDH API has no safe wrapper here.
#![allow(unsafe_code)]

use crate::protocol::GpuStatus;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};

/// The GPU that is busiest now, as Task Manager counts it; `None` without a GPU.
pub(super) fn busiest() -> Option<GpuStatus> {
    let loads = engine_loads()?;
    Some(GpuStatus {
        percent: busiest_engine(&loads)?.round().clamp(0., 100.) as u32,
        ..GpuStatus::default()
    })
}

/// A GPU is as busy as its busiest engine, and an engine as all its processes together.
/// Counters are named `pid_4_luid_0x0_0xD3B5_phys_0_eng_1_engtype_3D`.
fn busiest_engine(loads: &[(String, f64)]) -> Option<f64> {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (name, load) in loads {
        let engine = name.find("luid_").map_or(&**name, |at| &name[at..]);
        *engines.entry(engine).or_default() += load;
    }
    engines.into_values().reduce(f64::max)
}

struct Query(isize);

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query is open, and closed only here.
        unsafe { PdhCloseQuery(self.0) };
    }
}

fn engine_loads() -> Option<Vec<(String, f64)>> {
    let path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage\0"
        .encode_utf16()
        .collect();
    let mut query = 0;
    // SAFETY: a null source is the live counters, and `query` outlives the call.
    ok(unsafe { PdhOpenQueryW(null(), 0, &mut query) })?;
    let query = Query(query);
    let mut counter = 0;
    // SAFETY: the query is open, `path` ends in a null and `counter` outlives the call.
    ok(unsafe { PdhAddEnglishCounterW(query.0, path.as_ptr(), 0, &mut counter) })?;
    // A load is what happened between two readings.
    // SAFETY: the query is open.
    ok(unsafe { PdhCollectQueryData(query.0) })?;
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    // SAFETY: the query is open.
    ok(unsafe { PdhCollectQueryData(query.0) })?;

    let (mut bytes, mut count) = (0, 0);
    // SAFETY: a zero size asks how much room the values take.
    let asked = unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, null_mut())
    };
    if asked != PDH_MORE_DATA {
        return None;
    }
    // The names follow the items in the same buffer, whose type keeps the items aligned.
    let items = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
    let mut buffer: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity(items);
    // SAFETY: `buffer` has room for the `bytes` the call may write.
    ok(unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut bytes,
            &mut count,
            buffer.as_mut_ptr(),
        )
    })?;
    // SAFETY: the call wrote `count` items at the start of `buffer`.
    let items = unsafe { std::slice::from_raw_parts(buffer.as_ptr(), count as usize) };
    Some(
        items
            .iter()
            // 0 and 1 are the good statuses: valid, and valid since the last reading.
            .filter(|item| item.FmtValue.CStatus <= 1)
            .map(|item| {
                // SAFETY: the name is a null-terminated string inside `buffer`, and the
                // value is the double that was asked for.
                unsafe {
                    let length = (0..).take_while(|&at| *item.szName.add(at) != 0).count();
                    let name = std::slice::from_raw_parts(item.szName, length);
                    (
                        String::from_utf16_lossy(name),
                        item.FmtValue.Anonymous.doubleValue,
                    )
                }
            })
            .collect(),
    )
}

fn ok(status: u32) -> Option<()> {
    (status == 0).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpu_is_as_busy_as_its_busiest_engine_over_every_process() {
        let load = |name: &str, percent| (name.to_owned(), percent);
        assert_eq!(
            busiest_engine(&[
                load("pid_4_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 20.),
                load("pid_9_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 15.),
                load("pid_9_luid_0x0_0xA_phys_0_eng_1_engtype_Copy", 30.),
                load("pid_9_luid_0x0_0xB_phys_0_eng_0_engtype_3D", 5.),
            ]),
            Some(35.)
        );
        assert_eq!(busiest_engine(&[]), None);
    }

    /// Every Windows with a display driver has the counters; one without says `None`.
    #[test]
    fn the_counters_answer_or_say_there_is_no_gpu() {
        if let Some(gpu) = busiest() {
            assert!(gpu.percent <= 100, "{gpu:?}");
        }
    }
}
