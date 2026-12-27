use super::Board;
use crate::power::{Readings, Sensor};
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use std::{ffi::c_void, ptr::null_mut};

type Handle = *mut c_void;
type Alloc = unsafe extern "system" fn(i32) -> Handle;
type Create = unsafe extern "C" fn(Alloc, i32, *mut Handle) -> i32;
type Destroy = unsafe extern "C" fn(Handle) -> i32;
type Count = unsafe extern "C" fn(Handle, *mut i32) -> i32;
type Info = unsafe extern "C" fn(Handle, *mut Adapter, i32) -> i32;
type Family = unsafe extern "C" fn(Handle, i32, *mut i32, *mut i32) -> i32;
type Query = unsafe extern "C" fn(Handle, i32, *mut Log) -> i32;

// AMD ADL SDK AdapterInfo and ADLPMLogDataOutput, Windows ABI.
#[repr(C)]
#[derive(Clone, Copy)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    address: [i32; 3],
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exists: i32,
    paths: [u8; 768],
    os_index: i32,
}

#[repr(C)]
struct Log {
    size: i32,
    sensors: [[i32; 2]; 256],
}

impl Log {
    fn value(&self, id: usize, range: std::ops::RangeInclusive<i32>) -> Option<u32> {
        let [supported, v] = self.sensors[id];
        (supported != 0 && range.contains(&v)).then_some(v as u32)
    }
}

unsafe extern "system" fn alloc(size: i32) -> Handle {
    if size <= 0 {
        null_mut()
    } else {
        unsafe { libc::malloc(size as usize) }
    }
}

struct Driver {
    _library: Library,
    handle: Handle,
    destroy: Destroy,
    query: Query,
    adapters: Vec<([u32; 3], i32)>,
}

impl Drop for Driver {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.handle);
        }
    }
}

impl Driver {
    fn open() -> Option<Self> {
        unsafe {
            let lib =
                Library::load_with_flags("atiadlxx.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let create = *lib.get::<Create>(b"ADL2_Main_Control_Create").ok()?;
            let destroy = *lib.get::<Destroy>(b"ADL2_Main_Control_Destroy").ok()?;
            let count = *lib
                .get::<Count>(b"ADL2_Adapter_NumberOfAdapters_Get")
                .ok()?;
            let info = *lib.get::<Info>(b"ADL2_Adapter_AdapterInfo_Get").ok()?;
            let family = *lib.get::<Family>(b"ADL2_Adapter_ASICFamilyType_Get").ok()?;
            let query = *lib.get::<Query>(b"ADL2_New_QueryPMLogData_Get").ok()?;
            let mut handle = null_mut();
            if create(alloc, 1, &mut handle) != 0 || handle.is_null() {
                return None;
            }
            let mut driver = Self {
                _library: lib,
                handle,
                destroy,
                query,
                adapters: Vec::new(),
            };
            let mut n = 0;
            if count(handle, &mut n) != 0 || !(1..=256).contains(&n) {
                return None;
            }
            let blank = Adapter {
                size: size_of::<Adapter>() as i32,
                ..std::mem::zeroed()
            };
            let mut rows = vec![blank; n as usize];
            if info(handle, rows.as_mut_ptr(), n * blank.size) != 0 {
                return None;
            }
            for row in rows {
                if row.present == 0
                    || !matches!(row.vendor, 1002 | 0x1002)
                    || row.address.iter().any(|&x| x < 0)
                {
                    continue;
                }
                let address = row.address.map(|v| v as u32);
                // ADL enumerates outputs, not physical boards. Never sum duplicates
                // or include the integrated GPU in the CPU + GPU subtotal.
                if driver.adapters.iter().any(|(bus, _)| *bus == address) {
                    continue;
                }
                let (mut flags, mut mask) = (0, 0);
                if family(handle, row.index, &mut flags, &mut mask) == 0 && flags & mask & 1 != 0 {
                    driver.adapters.push((address, row.index));
                }
            }
            Some(driver)
        }
    }
}

#[derive(Default)]
pub struct Provider {
    driver: Option<Driver>,
    topology: Vec<String>,
}

impl Provider {
    pub fn sample(&mut self, boards: &mut [Board], meters: &mut Readings) {
        if !self
            .topology
            .iter()
            .map(String::as_str)
            .eq(boards.iter().map(|b| b.key.as_str()))
        {
            self.topology = boards.iter().map(|b| b.key.clone()).collect();
            self.driver = boards
                .iter()
                .any(|b| b.amd_pci.is_some())
                .then(Driver::open)
                .flatten();
        }
        let Some(driver) = &self.driver else { return };
        for &(bus, index) in &driver.adapters {
            let mut matching = boards
                .iter_mut()
                .enumerate()
                .filter(|(_, b)| b.amd_pci == Some(bus));
            let Some((id, board)) = matching.next() else {
                continue;
            };
            if matching.next().is_some() {
                continue;
            }
            let mut log = Log {
                size: size_of::<Log>() as i32,
                sensors: [[0; 2]; 256],
            };
            if unsafe { (driver.query)(driver.handle, index, &mut log) } != 0 {
                continue;
            }
            for (sensor, slot) in [
                (Sensor::GpuBoard(id, bus), 73),
                (Sensor::GpuChip(id, bus), 23),
            ] {
                if let Some(watts) = log.value(slot, 1..=5000) {
                    meters.push((sensor, Some(watts as f32)));
                }
            }
            board.hotspot = log.value(27, 1..=150).map(|t| t as f32);
            board.memory_temp = log.value(9, 1..=150).map(|t| t as f32);
            board.fan = board.fan.or_else(|| log.value(14, 0..=50000));
            board.voltage = board.voltage.or_else(|| log.value(21, 1..=5000));
        }
    }
}
