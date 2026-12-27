use std::{
    collections::HashMap,
    ptr::{null, null_mut},
};
use windows_sys::Win32::System::{Performance::*, Power::*};

// pdh.h: preserve process time across cores and above-nominal CPU performance.
const PDH_FMT_NOCAP100: PDH_FMT = 0x8000;

#[derive(Default)]
pub struct Counters {
    query: PDH_HQUERY,
    buffer: CounterBuffer,
    idle: PDH_HCOUNTER,
    read: PDH_HCOUNTER,
    write: PDH_HCOUNTER,
    engine: PDH_HCOUNTER,
    dedicated: PDH_HCOUNTER,
    shared: PDH_HCOUNTER,
    committed: PDH_HCOUNTER,
    process_dedicated: PDH_HCOUNTER,
    process_shared: PDH_HCOUNTER,
    process_committed: PDH_HCOUNTER,
    queue: PDH_HCOUNTER,
    iops: PDH_HCOUNTER,
    latency: PDH_HCOUNTER,
    faults: PDH_HCOUNTER,
    pages: PDH_HCOUNTER,
    pages_out: PDH_HCOUNTER,
    compressed: PDH_HCOUNTER,
    commit_load: PDH_HCOUNTER,
    paging_file: PDH_HCOUNTER,
    process_stats: [PDH_HCOUNTER; 11],
    drive_busy: PDH_HCOUNTER,
    drive_read: PDH_HCOUNTER,
    drive_write: PDH_HCOUNTER,
    drive_iops: PDH_HCOUNTER,
    drive_latency: PDH_HCOUNTER,
    drive_queue: PDH_HCOUNTER,
    drive_reads: PDH_HCOUNTER,
    drive_writes: PDH_HCOUNTER,
    drive_read_time: PDH_HCOUNTER,
    drive_write_time: PDH_HCOUNTER,
    frequency: PDH_HCOUNTER,
    performance: PDH_HCOUNTER,
    user_time: PDH_HCOUNTER,
    kernel_time: PDH_HCOUNTER,
    dpc_time: PDH_HCOUNTER,
    utility: PDH_HCOUNTER,
    interrupts: PDH_HCOUNTER,
    context_switches: PDH_HCOUNTER,
    system_queue: PDH_HCOUNTER,
    standby: [PDH_HCOUNTER; 3],
    modified: PDH_HCOUNTER,
    free: PDH_HCOUNTER,
    energy: PDH_HCOUNTER,
    power_meter: PDH_HCOUNTER,
    thermal: PDH_HCOUNTER,
    idle_states: [PDH_HCOUNTER; 4],
}
pub type DriveReadings = std::collections::BTreeMap<String, [Option<f32>; 10]>;

#[derive(Default, Clone, Copy, Debug)]
pub struct ProcessStats {
    pub private_ws: Option<f32>,
    pub peak_ws: Option<f32>,
    pub handles: Option<u32>,
    pub priority: Option<u32>,
    pub faults: Option<f32>,
    pub working_set: Option<f32>,
    pub commit: Option<f32>,
    pub cpu: Option<f32>,
    pub kernel: Option<f32>,
    pub read: Option<f32>,
    pub write: Option<f32>,
}

#[derive(Default)]
pub struct GpuClient {
    pub memory: [Option<f32>; 3],
    pub usage: Option<f32>,
    pub engine: Option<String>,
}

#[derive(Default)]
pub struct Reading {
    pub busy: Option<f32>,
    pub read: Option<f32>,
    pub write: Option<f32>,
    pub gpu: Option<f32>,
    pub clients: HashMap<String, HashMap<u32, GpuClient>>,
    pub engine_users: HashMap<String, Vec<(u32, f32)>>,
    pub engines: std::collections::BTreeMap<String, f32>,
    pub graphics_memory: std::collections::BTreeMap<String, [Option<f32>; 3]>,
    pub queue: Option<f32>,
    pub iops: Option<f32>,
    pub latency: Option<f32>,
    pub faults: Option<f32>,
    pub pages: Option<f32>,
    pub pages_out: Option<f32>,
    pub compressed: Option<f32>,
    pub commit_load: Option<f32>,
    pub paging_file: Option<f32>,
    pub process_stats: HashMap<u32, ProcessStats>,
    pub drives: DriveReadings,
    pub frequency: Option<f32>,
    pub performance: Option<f32>,
    pub cpu_modes: HashMap<usize, [Option<f32>; 2]>,
    pub user_time: Option<f32>,
    pub kernel_time: Option<f32>,
    pub dpc_time: Option<f32>,
    pub utility: Option<f32>,
    pub interrupts: Option<f32>,
    pub context_switches: Option<f32>,
    pub system_queue: Option<f32>,
    pub standby: Option<f32>,
    pub modified: Option<f32>,
    pub free: Option<f32>,
    pub meters: crate::power::Readings,
    pub thermal: Vec<(String, f32)>,
    pub idle_states: [Option<f32>; 4],
}

// PDH and D3DKMT can disagree on hex casing. Preserve the physical node and
// engine suffix, but use the same exact LUID for hardware, counters and history.
fn gpu_instance<'a>(instance: &'a str, boards: &[crate::gpu::Board]) -> Option<(String, &'a str)> {
    let mut parts = instance.splitn(4, '_');
    if !parts.next()?.eq_ignore_ascii_case("luid") {
        return None;
    }
    let hex = |v: &str| {
        u32::from_str_radix(v.strip_prefix("0x").or_else(|| v.strip_prefix("0X"))?, 16).ok()
    };
    let key = crate::gpu::key(hex(parts.next()?)?, hex(parts.next()?)?);
    let suffix = parts.next().unwrap_or_default();
    if !suffix.is_empty() && !suffix.starts_with("phys_") {
        return None;
    }
    (boards.is_empty() || boards.iter().any(|b| b.key == key)).then_some((key, suffix))
}

impl Reading {
    fn client(&mut self, key: String, pid: u32) -> &mut GpuClient {
        self.clients.entry(key).or_default().entry(pid).or_default()
    }

    fn add_engine(&mut self, key: String, suffix: &str, pid: u32, v: f32) {
        let id = format!("{key}_{suffix}");
        let total = self.engines.entry(id.clone()).or_default();
        *total = (*total + v).min(100.);
        let v = v.min(100.);
        if v > 0. {
            self.engine_users.entry(id).or_default().push((pid, v));
        }
        let client = self.client(key, pid);
        if client.usage.is_none_or(|old| v > old) {
            client.usage = Some(v);
            if v > 0. {
                client.engine = suffix
                    .split_once("_engtype_")
                    .map(|(_, name)| name.to_owned());
            }
        }
    }

    pub fn process_gpu(&self, pid: u32, boards: &[crate::gpu::Board]) -> GpuClient {
        let mut combined = GpuClient::default();
        for (key, clients) in &self.clients {
            let Some(client) = clients.get(&pid) else {
                continue;
            };
            for (total, quantity) in combined.memory.iter_mut().zip(client.memory) {
                if let Some(n) = quantity {
                    *total.get_or_insert(0.) += n;
                }
            }
            if client.usage > combined.usage {
                combined.usage = client.usage;
                combined.engine = client.engine.as_ref().map(|kind| {
                    boards
                        .iter()
                        .position(|b| b.key == *key)
                        .map_or_else(|| kind.clone(), |id| format!("GPU {id} / {kind}"))
                });
            }
        }
        combined
    }

    fn add_gpu_memory(&mut self, boards: &[crate::gpu::Board], name: &str, i: usize, bytes: f32) {
        if let Some((key, _)) = gpu_instance(name, boards) {
            *self.graphics_memory.entry(key).or_default()[i].get_or_insert(0.) += bytes;
        }
    }
    fn add_process(&mut self, instance: &[u16], column: usize, v: f32) {
        // Process V2 appends the PID, even when several tasks share the same image.
        let Some(pid) = process_id(instance) else {
            return;
        };
        let p = self.process_stats.entry(pid).or_default();
        match column {
            0 => p.private_ws = Some(v),
            1 => p.peak_ws = Some(v),
            2 => p.handles = Some(v as u32),
            3 => p.priority = Some(v as u32),
            4 => p.faults = Some(v),
            5 => p.working_set = Some(v),
            6 => p.commit = Some(v),
            7 => p.cpu = Some(v),
            8 => p.kernel = Some(v),
            9 => p.read = Some(v),
            10 => p.write = Some(v),
            _ => unreachable!(),
        }
    }
}

fn process_id(instance: &[u16]) -> Option<u32> {
    let colon = instance.iter().rposition(|&unit| unit == u16::from(b':'))?;
    let digits = &instance[colon + 1..];
    if !(1..=10).contains(&digits.len()) {
        return None;
    }
    digits.iter().try_fold(0u32, |pid, &unit| {
        let digit = unit.checked_sub(u16::from(b'0'))?;
        if digit > 9 {
            return None;
        }
        pid.checked_mul(10)?.checked_add(u32::from(digit))
    })
}

impl Counters {
    pub fn new() -> Self {
        let mut c = Self::default();
        unsafe {
            if PdhOpenQueryW(null(), 0, &mut c.query) != 0 {
                return Self::default();
            }
            let add = |path: &str| {
                let mut h = null_mut();
                let wide: Vec<_> = path.encode_utf16().chain([0]).collect();
                if PdhAddEnglishCounterW(c.query, wide.as_ptr(), 0, &mut h) == 0 {
                    h
                } else {
                    null_mut()
                }
            };
            c.idle = add(r"\PhysicalDisk(_Total)\% Idle Time");
            c.read = add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec");
            c.write = add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec");
            c.engine = add(r"\GPU Engine(*)\Utilization Percentage");
            c.dedicated = add(r"\GPU Adapter Memory(*)\Dedicated Usage");
            c.shared = add(r"\GPU Adapter Memory(*)\Shared Usage");
            c.committed = add(r"\GPU Adapter Memory(*)\Total Committed");
            c.process_dedicated = add(r"\GPU Process Memory(*)\Dedicated Usage");
            c.process_shared = add(r"\GPU Process Memory(*)\Shared Usage");
            c.process_committed = add(r"\GPU Process Memory(*)\Total Committed");
            c.queue = add(r"\PhysicalDisk(_Total)\Current Disk Queue Length");
            c.iops = add(r"\PhysicalDisk(_Total)\Disk Transfers/sec");
            c.latency = add(r"\PhysicalDisk(_Total)\Avg. Disk sec/Transfer");
            c.faults = add(r"\Memory\Page Faults/sec");
            c.pages = add(r"\Memory\Pages Input/sec");
            c.pages_out = add(r"\Memory\Pages Output/sec");
            c.compressed = add(r"\Process(Memory Compression)\Working Set - Private");
            c.commit_load = add(r"\Memory\% Committed Bytes In Use");
            c.paging_file = add(r"\Paging File(_Total)\% Usage");
            c.process_stats = [
                "Working Set - Private",
                "Working Set Peak",
                "Handle Count",
                "Priority Base",
                "Page Faults/sec",
                "Working Set",
                "Private Bytes",
                "% Processor Time",
                "% Privileged Time",
                "IO Read Bytes/sec",
                "IO Write Bytes/sec",
            ]
            .map(|name| add(&format!(r"\Process V2(*)\{name}")));
            c.drive_busy = add(r"\PhysicalDisk(*)\% Idle Time");
            c.drive_read = add(r"\PhysicalDisk(*)\Disk Read Bytes/sec");
            c.drive_write = add(r"\PhysicalDisk(*)\Disk Write Bytes/sec");
            c.drive_iops = add(r"\PhysicalDisk(*)\Disk Transfers/sec");
            c.drive_latency = add(r"\PhysicalDisk(*)\Avg. Disk sec/Transfer");
            c.drive_queue = add(r"\PhysicalDisk(*)\Current Disk Queue Length");
            c.drive_reads = add(r"\PhysicalDisk(*)\Disk Reads/sec");
            c.drive_writes = add(r"\PhysicalDisk(*)\Disk Writes/sec");
            c.drive_read_time = add(r"\PhysicalDisk(*)\Avg. Disk sec/Read");
            c.drive_write_time = add(r"\PhysicalDisk(*)\Avg. Disk sec/Write");
            c.frequency = add(r"\Processor Information(_Total)\Processor Frequency");
            c.performance = add(r"\Processor Information(_Total)\% Processor Performance");
            c.user_time = add(r"\Processor(*)\% User Time");
            c.kernel_time = add(r"\Processor(*)\% Privileged Time");
            c.dpc_time = add(r"\Processor Information(_Total)\% DPC Time");
            c.utility = add(r"\Processor Information(_Total)\% Processor Utility");
            c.interrupts = add(r"\Processor(_Total)\Interrupts/sec");
            c.context_switches = add(r"\System\Context Switches/sec");
            c.system_queue = add(r"\System\Processor Queue Length");
            c.standby = [
                add(r"\Memory\Standby Cache Core Bytes"),
                add(r"\Memory\Standby Cache Normal Priority Bytes"),
                add(r"\Memory\Standby Cache Reserve Bytes"),
            ];
            c.modified = add(r"\Memory\Modified Page List Bytes");
            c.free = add(r"\Memory\Free & Zero Page List Bytes");
            c.energy = add(r"\Energy Meter(*)\Power");
            c.power_meter = add(r"\Power Meter(*)\Power");
            c.thermal = add(r"\Thermal Zone Information(*)\High Precision Temperature");
            c.idle_states = ["Idle", "C1", "C2", "C3"]
                .map(|state| add(&format!(r"\Processor Information(_Total)\% {state} Time")));
            PdhCollectQueryData(c.query);
        }
        c
    }
    pub fn sample(&mut self, boards: &[crate::gpu::Board]) -> Reading {
        if self.query.is_null() || unsafe { PdhCollectQueryData(self.query) } != 0 {
            return Reading::default();
        }
        let mut r = Reading {
            meters: crate::power::windows_readings(
                self.buffer.array(self.energy),
                self.buffer.array(self.power_meter),
            ),
            idle_states: self
                .idle_states
                .map(|h| value(h).filter(|n| (0.0..=100.).contains(n))),
            thermal: self
                .buffer
                .array(self.thermal)
                .into_iter()
                .filter_map(|(name, raw)| {
                    let celsius = raw * 0.1 - 273.15;
                    ((-50.0..=180.).contains(&celsius) && !name.eq_ignore_ascii_case("_total"))
                        .then_some((name, celsius))
                })
                .collect(),
            frequency: value(self.frequency),
            performance: value(self.performance),
            dpc_time: value(self.dpc_time),
            utility: value(self.utility),
            interrupts: value(self.interrupts),
            context_switches: value(self.context_switches),
            system_queue: value(self.system_queue),
            standby: self.standby.iter().map(|h| value(*h)).sum(),
            modified: value(self.modified),
            free: value(self.free),
            busy: value(self.idle).map(|v| (100. - v).clamp(0., 100.)),
            read: value(self.read),
            write: value(self.write),
            queue: value(self.queue),
            iops: value(self.iops),
            latency: value(self.latency).map(|v| 1000. * v),
            faults: value(self.faults),
            pages: value(self.pages),
            pages_out: value(self.pages_out),
            compressed: value(self.compressed),
            commit_load: value(self.commit_load),
            paging_file: value(self.paging_file),
            ..Default::default()
        };
        for (i, h) in self.process_stats.into_iter().enumerate() {
            self.buffer.visit(h, |name, v| r.add_process(name, i, v));
        }
        for (i, h) in [self.user_time, self.kernel_time].into_iter().enumerate() {
            for (name, v) in self.buffer.array(h) {
                let v = Some(v.min(100.));
                if let Ok(id) = name.parse::<usize>() {
                    r.cpu_modes.entry(id).or_default()[i] = v;
                } else if name.eq_ignore_ascii_case("_Total") {
                    if i == 0 {
                        r.user_time = v;
                    } else {
                        r.kernel_time = v;
                    }
                }
            }
        }
        for (i, h) in [self.dedicated, self.shared, self.committed]
            .into_iter()
            .enumerate()
        {
            for (name, v) in self.buffer.array(h) {
                r.add_gpu_memory(boards, &name, i, v);
            }
        }
        for (i, h) in [
            self.drive_busy,
            self.drive_read,
            self.drive_write,
            self.drive_iops,
            self.drive_latency,
            self.drive_queue,
            self.drive_reads,
            self.drive_writes,
            self.drive_read_time,
            self.drive_write_time,
        ]
        .into_iter()
        .enumerate()
        {
            for (name, v) in self.buffer.array(h) {
                if !name.eq_ignore_ascii_case("_Total") {
                    r.drives.entry(name).or_default()[i] = Some(if i == 0 {
                        (100. - v).clamp(0., 100.)
                    } else if matches!(i, 4 | 8 | 9) {
                        v * 1000.
                    } else {
                        v
                    })
                }
            }
        }
        for (i, h) in [
            self.process_dedicated,
            self.process_shared,
            self.process_committed,
        ]
        .into_iter()
        .enumerate()
        {
            for (name, v) in self.buffer.array(h) {
                if let Some((id, engine)) =
                    name.strip_prefix("pid_").and_then(|n| n.split_once('_'))
                    && let Some((key, _)) = gpu_instance(engine, boards)
                    && let Ok(pid) = id.parse::<u32>()
                {
                    *r.client(key, pid).memory[i].get_or_insert(0.) += v;
                }
            }
        }
        for (name, v) in self.buffer.array(self.engine) {
            if let Some((pid, engine)) = name.strip_prefix("pid_").and_then(|n| n.split_once('_'))
                && let Some((key, suffix)) = gpu_instance(engine, boards)
                && let Ok(pid) = pid.parse::<u32>()
            {
                r.add_engine(key, suffix, pid, v);
            }
        }
        r.gpu = r.engines.values().copied().reduce(f32::max);
        r
    }
}

#[derive(Default)]
struct CounterBuffer(Vec<u64>);

impl CounterBuffer {
    fn array(&mut self, handle: PDH_HCOUNTER) -> Vec<(String, f32)> {
        let mut values = Vec::new();
        self.visit(handle, |name, value| {
            values.push((String::from_utf16_lossy(name), value))
        });
        values
    }

    fn visit(&mut self, handle: PDH_HCOUNTER, mut visit: impl FnMut(&[u16], f32)) {
        if handle.is_null() {
            return;
        }
        let (mut bytes, mut count) = (0, 0);
        unsafe {
            let format = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
            if PdhGetFormattedCounterArrayW(handle, format, &mut bytes, &mut count, null_mut())
                != PDH_MORE_DATA
                || bytes == 0
            {
                return;
            }
            // PDH writes an aligned item array followed by its UTF-16 instance names.
            let needed = (bytes as usize).div_ceil(8);
            if self.0.len() < needed {
                self.0.resize(needed, 0);
            }
            let ptr = self.0.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(handle, format, &mut bytes, &mut count, ptr) != 0
                || count as usize > needed * 8 / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>()
            {
                return;
            }
            for item in std::slice::from_raw_parts(ptr, count as usize) {
                if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                    continue;
                }
                let v = item.FmtValue.Anonymous.doubleValue as f32;
                if !v.is_finite() || v < 0. {
                    continue;
                }
                let mut len = 0;
                while *item.szName.add(len) != 0 {
                    len += 1
                }
                visit(std::slice::from_raw_parts(item.szName, len), v);
            }
        }
    }
}

fn value(h: PDH_HCOUNTER) -> Option<f32> {
    let mut v = PDH_FMT_COUNTERVALUE::default();
    unsafe {
        if h.is_null()
            || PdhGetFormattedCounterValue(h, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, null_mut(), &mut v)
                != 0
            || v.CStatus > 1
        {
            return None;
        }
        let n = v.Anonymous.doubleValue as f32;
        n.is_finite().then_some(n)
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        if !self.query.is_null() {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}

pub fn topology(count: usize) -> Vec<Vec<usize>> {
    use windows_sys::Win32::System::SystemInformation::*;
    if count == 0 || count > usize::BITS as usize {
        return Vec::new();
    }
    let mut bytes = 0;
    unsafe {
        GetLogicalProcessorInformation(null_mut(), &mut bytes);
    }
    let mut records = vec![
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default();
        bytes as usize / size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>()
    ];
    if records.is_empty()
        || unsafe { GetLogicalProcessorInformation(records.as_mut_ptr(), &mut bytes) } == 0
    {
        return Vec::new();
    }
    let mut groups: Vec<Vec<_>> = records
        .iter()
        .filter(|r| r.Relationship == RelationProcessorCore)
        .map(|r| {
            (0..count)
                .filter(|i| r.ProcessorMask & (1usize << i) != 0)
                .collect()
        })
        .collect();
    let mut ids: Vec<_> = groups.iter().flatten().copied().collect();
    ids.sort_unstable();
    if groups.iter().any(Vec::is_empty) || ids != (0..count).collect::<Vec<_>>() {
        return Vec::new();
    }
    groups.sort_by_key(|g| g[0]);
    groups
}

pub fn battery() -> (Option<String>, Option<f32>) {
    let mut b = SYSTEM_BATTERY_STATE::default();
    if unsafe {
        CallNtPowerInformation(
            SystemBatteryState,
            null(),
            0,
            (&raw mut b).cast(),
            size_of_val(&b) as u32,
        )
    } != 0
    {
        return (Some("Power data unavailable".into()), None);
    }
    if !b.BatteryPresent {
        return (None, None);
    }
    let level = if b.MaxCapacity > 0
        && b.MaxCapacity != BATTERY_UNKNOWN_CAPACITY
        && b.RemainingCapacity <= b.MaxCapacity
    {
        format!(
            "{:.0}%",
            100. * b.RemainingCapacity as f64 / b.MaxCapacity as f64
        )
    } else {
        "Unknown charge".into()
    };
    let state = if b.Charging {
        "Charging"
    } else if b.Discharging {
        "Discharging"
    } else if b.AcOnLine {
        "Plugged in"
    } else {
        "On battery"
    };
    let watts = discharge_watts(b.Discharging, b.Rate);
    (Some(format!("{level}   {state}")), watts)
}

fn discharge_watts(discharging: bool, rate: u32) -> Option<f32> {
    (discharging && !matches!(rate, 0 | u32::MAX | BATTERY_UNKNOWN_RATE))
        .then_some((rate as i32).unsigned_abs() as f32 / 1000.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_process_uses_busiest_queue_but_sums_its_memory_across_adapters() {
        let mut frame = Reading::default();
        let boards = ["a", "b"].map(|k| crate::gpu::Board {
            key: k.into(),
            ..Default::default()
        });
        frame.add_engine("a".into(), "phys_0_eng_0_engtype_3D", 25, 18.);
        frame.add_engine("a".into(), "phys_0_eng_0_engtype_3D", 27, 6.);
        frame.add_engine("b".into(), "phys_0_eng_1_engtype_Copy", 25, 31.);
        frame.add_engine("b".into(), "phys_0_eng_2_engtype_Copy", 25, 0.);
        frame.client("a".into(), 25).memory = [Some(10.), None, Some(30.)];
        frame.client("b".into(), 25).memory = [Some(40.), None, Some(60.)];
        let usage = frame.process_gpu(25, &boards);
        assert_eq!(usage.memory, [Some(50.), None, Some(90.)]);
        assert_eq!(usage.engine.as_deref(), Some("GPU 1 / Copy"));
        assert_eq!(usage.usage, Some(31.));
        assert_eq!(frame.engines["a_phys_0_eng_0_engtype_3D"], 24.);
        assert_eq!(
            frame.engine_users["b_phys_0_eng_1_engtype_Copy"],
            [(25, 31.)]
        );
        assert_eq!(frame.process_gpu(100, &boards).usage, None);
    }

    #[test]
    fn ignores_unknown_or_charging_battery_rates() {
        assert_eq!(discharge_watts(true, BATTERY_UNKNOWN_RATE), None);
        assert_eq!(discharge_watts(false, 13600), None);
        assert_eq!(discharge_watts(true, (-13600i32) as u32), Some(13.6));
    }

    #[test]
    fn separates_process_instances_without_capping_multi_core_time() {
        let mut sample = Reading::default();
        let mut add = |name: &str, usage| {
            sample.add_process(&name.encode_utf16().collect::<Vec<_>>(), 7, usage)
        };
        add("browser:512", 320.);
        add("\u{4f8b}:editor:517", 8.);
        for invalid in [
            "_Total",
            "512",
            "name:",
            "name:1x",
            "name:4294967296",
            "name:00-1",
        ] {
            add(invalid, 1600.);
        }
        assert_eq!(sample.process_stats.len(), 2);
        assert_eq!(sample.process_stats[&512].cpu, Some(320.));
        assert_eq!(sample.process_stats[&517].cpu, Some(8.));
    }

    #[test]
    fn joins_physical_nodes_by_exact_luid_and_excludes_software() {
        let boards = [crate::gpu::Board {
            key: crate::gpu::key(0, 0xA76F68),
            ..Default::default()
        }];
        let mut reading = Reading::default();
        for (name, amount) in [
            ("luid_0x00000000_0x0001be2b_phys_0", 8192.),
            ("luid_0x00000000_0x00a76f68_phys_0", 2_147_483_648.),
            ("luid_0x0_0xA76F68_phys_1", 1_073_741_824.),
            ("luid_0x0_0x00A76F689_phys_1", 65536.),
        ] {
            reading.add_gpu_memory(&boards, name, 0, amount);
        }
        assert_eq!(reading.graphics_memory.len(), 1);
        assert_eq!(
            reading.graphics_memory[&boards[0].key],
            [Some(3_221_225_472.), None, None]
        );
        let (key, suffix) =
            gpu_instance("luid_0x0_0x00a76f68_phys_1_eng_3_engtype_3D", &boards).unwrap();
        assert_eq!(key, boards[0].key);
        assert_eq!(suffix, "phys_1_eng_3_engtype_3D");
    }
}
