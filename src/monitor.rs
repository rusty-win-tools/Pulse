use crate::{
    counters::{self, Counters},
    history::{self, Snapshot},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Default)]
pub struct Task {
    pub stats: counters::ProcessStats,
    pub parent: Option<u32>,
    pub session: Option<u32>,
    pub cpu_ms: u64,
    pub read: u64,
    pub written: u64,
    pub commit: u64,
    pub state: String,
    pub name: String,
    pub path: String,
    pub pid: u32,
    pub started: u64,
    pub cpu: f32,
    pub ram: f32,
    pub io: f32,
    pub gpu: Option<f32>,
    pub vram: [Option<f32>; 3],
    pub threads: Option<u32>,
    pub gpu_engine: Option<String>,
    pub count: u32,
}
impl Task {
    pub fn end_restriction(&self) -> Option<&'static str> {
        if self.pid <= 4 {
            Some("Protected Windows process")
        } else if self.pid == std::process::id() {
            Some("Pulse cannot end itself")
        } else if self.started == 0 {
            Some("Start time unavailable")
        } else if self.path.is_empty() {
            Some("Executable path unavailable")
        } else {
            None
        }
    }

    pub fn metric(&self, col: usize) -> f32 {
        match col {
            0 => self.cpu,
            1 => self.ram,
            2 => self.io,
            6 => self.cpu_ms as f32,
            7 => self.commit as f32,
            8 => self.vram[0].unwrap_or(-1.),
            9 => self.threads.map_or(-1., |v| v as f32),
            10 => self.read as f32,
            11 => self.written as f32,
            12 => self.started as f32,
            13 => self.stats.private_ws.unwrap_or(-1.),
            14 => self.stats.peak_ws.unwrap_or(-1.),
            15 => self.stats.handles.map_or(-1., |n| n as f32),
            16 => self.stats.priority.map_or(-1., |n| n as f32),
            17 => self.stats.faults.unwrap_or(-1.),
            18 => self.stats.kernel.unwrap_or(-1.),
            19 => self.stats.read.unwrap_or(-1.),
            20 => self.stats.write.unwrap_or(-1.),
            21 => self.vram[1].unwrap_or(-1.),
            22 => self.session.map_or(-1., |n| n as f32),
            23 => self.parent.map_or(-1., |n| n as f32),
            25 => self.vram[2].unwrap_or(-1.),
            _ => self.gpu.unwrap_or(-1.),
        }
    }
    pub fn display(&self, col: usize) -> String {
        match col {
            0 => format!("{:.1}%", self.cpu),
            1 => bytes(self.ram),
            2 => rate(self.io),
            6 => duration(self.cpu_ms),
            7 => bytes(self.commit as f32),
            8 => self.vram[0].map_or("N/A".into(), bytes),
            9 => self.threads.map_or("N/A".into(), |n| n.to_string()),
            10 => bytes(self.read as f32),
            11 => bytes(self.written as f32),
            13 => self.stats.private_ws.map_or("N/A".into(), bytes),
            14 => self.stats.peak_ws.map_or("N/A".into(), bytes),
            15 => self.stats.handles.map_or("N/A".into(), |n| n.to_string()),
            16 => self.stats.priority.map_or("N/A".into(), |n| n.to_string()),
            17 => self
                .stats
                .faults
                .map_or("N/A".into(), |n| format!("{n:.1}")),
            18 => percent(self.stats.kernel),
            19 => self.stats.read.map_or("N/A".into(), rate),
            20 => self.stats.write.map_or("N/A".into(), rate),
            21 => self.vram[1].map_or("N/A".into(), bytes),
            22 => self.session.map_or("N/A".into(), |n| n.to_string()),
            23 => self.parent.map_or("N/A".into(), |n| n.to_string()),
            24 => self.gpu_engine.clone().unwrap_or_else(|| "N/A".into()),
            25 => self.vram[2].map_or("N/A".into(), bytes),
            _ => percent(self.gpu),
        }
    }
    pub fn explanation(&self) -> &'static str {
        match self.name.to_lowercase().as_str() {
            "svchost.exe" => "Hosts Windows background services. Multiple copies are normal.",
            "explorer.exe" => "Runs the desktop, taskbar and File Explorer windows.",
            "dwm.exe" => "Composes windows and visual effects using the GPU.",
            "msmpeng.exe" => "Microsoft Defender's background antivirus scanner.",
            "searchindexer.exe" => "Indexes files to speed up Windows Search.",
            "system" => "Windows kernel and driver activity.",
            "chrome.exe" | "msedge.exe" | "firefox.exe" => {
                "Browser task. Tabs, extensions and graphics often run separately."
            }
            "msedgewebview2.exe" => "Displays embedded web content inside desktop apps.",
            "runtimebroker.exe" => "Helps Windows apps access resources with permission.",
            "csrss.exe" | "wininit.exe" | "lsass.exe" | "services.exe" | "winlogon.exe" => {
                "Core Windows session, security or service infrastructure."
            }
            "audiodg.exe" => "Processes sound and audio effects.",
            "conhost.exe" | "openconsole.exe" => "Hosts command-line applications.",
            "taskhostw.exe" => "Runs background tasks for Windows.",
            "pulse.exe" => "Collects system readings and draws this dashboard.",
            _ => "No built-in description. Check the file location and publisher in Properties.",
        }
    }
}

pub fn duration(ms: u64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{:.1} s", ms as f64 / 1000.)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}

pub fn percent(v: Option<f32>) -> String {
    v.map_or_else(|| "N/A".into(), |n| format!("{n:.1}%"))
}
pub fn rate(v: f32) -> String {
    format!("{}/s", bytes(v))
}
pub fn throughput(v: Option<f32>) -> String {
    v.map_or_else(|| "N/A".into(), rate)
}
pub fn bytes(mut v: f32) -> String {
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if v < 1024. || unit == "TiB" {
            return format!("{v:.1} {unit}");
        }
        v /= 1024.;
    }
    unreachable!()
}

#[derive(Default)]
pub struct Frame {
    pub uptime: u64,
    pub physical_bytes: u64,
    pub installed_bytes: Option<u64>,
    pub activity: Vec<crate::activity::Usage>,
    pub boards: Vec<crate::gpu::Board>,
    pub sensors: counters::Reading,
    pub adapters: Vec<crate::network::Adapter>,
    pub mem_stats: Vec<(String, String)>,
    pub sample: Arc<Snapshot>,
    pub tasks: Vec<Task>,
    pub apps: Vec<Task>,
    pub power: Option<String>,
    pub power_settings: Vec<(&'static str, String)>,
    pub memory: String,
    pub processor: String,
    pub cores: Vec<f32>,
}

#[derive(serde::Deserialize)]
pub struct Partition {
    pub number: u32,
    pub kind: String,
    pub letter: String,
    pub size: u64,
    pub offset: u64,
    pub filesystem: String,
    pub formatted: u64,
    pub free: u64,
}
#[derive(serde::Deserialize)]
pub struct Device {
    pub number: u32,
    pub model: String,
    pub size: u64,
    pub bus: String,
    pub media: String,
    pub health: String,
    pub state: String,
    pub style: String,
    pub roles: String,
    pub layout: Vec<Partition>,
    pub sectors: String,
    pub reliability: String,
    pub firmware: String,
}
#[derive(Default)]
pub struct Data {
    pub network_history: VecDeque<crate::network::Traffic>,
    pub calls: crate::calls::History,
    pub task_history: VecDeque<TaskSample>,
    pub demand: std::collections::HashMap<(u32, u64), Demand>,
    pub sessions: Vec<crate::system::Session>,
    pub services: Option<Result<Vec<crate::system::Service>, String>>,
    pub gpu_history: VecDeque<GpuSample>,
    pub gpu_details: crate::gpu::Capabilities,
    pub devices: std::collections::BTreeMap<u32, Device>,
    pub disk_history: VecDeque<counters::DriveReadings>,
    pub inventory: Option<crate::desktop::Inventory>,
    pub volumes: Vec<(String, u64, u64)>,
    pub physical: Vec<Vec<usize>>,
    pub core_history: VecDeque<CoreSample>,
    pub memory_history: VecDeque<[Option<f32>; 4]>,
    pub frame: Arc<Frame>,
    pub recent: VecDeque<Arc<Snapshot>>,
    pub history: VecDeque<Arc<Snapshot>>,
    pub error: String,
    pub startup: Vec<crate::desktop::StartupItem>,
    pub firmware_ms: Option<u32>,
    pub scanning_startup: bool,
    pub impact: Vec<(String, String)>,
}
pub type Shared = Arc<Mutex<Data>>;
pub type CoreSample = Vec<[Option<f32>; 3]>;
pub type TaskSample = std::collections::HashMap<(u32, u64), [Option<f32>; 4]>;

#[derive(Default)]
pub struct Demand {
    total: [f64; 2],
    count: [usize; 2],
}

impl Demand {
    pub fn samples(&self) -> usize {
        self.count[0]
    }
    pub fn average(&self, i: usize) -> Option<f32> {
        (self.count[i] > 0).then(|| (self.total[i] / self.count[i] as f64) as f32)
    }
    fn adjust(&mut self, values: &[Option<f32>; 4], add: bool) {
        for (i, v) in [values[0], values[3]].into_iter().enumerate() {
            if let Some(v) = v {
                if add {
                    self.total[i] += v as f64;
                    self.count[i] += 1;
                } else {
                    self.total[i] -= v as f64;
                    self.count[i] -= 1;
                }
            }
        }
    }
}

impl Data {
    fn record_tasks(&mut self, sample: TaskSample) {
        if self.task_history.len() == 60
            && let Some(expired) = self.task_history.pop_front()
        {
            for (key, values) in expired {
                if let Some(demand) = self.demand.get_mut(&key) {
                    demand.adjust(&values, false);
                    if demand.samples() == 0 {
                        self.demand.remove(&key);
                    }
                }
            }
        }
        for (key, values) in &sample {
            self.demand.entry(*key).or_default().adjust(values, true);
        }
        self.task_history.push_back(sample);
    }
}
pub struct GpuSample {
    pub engines: std::collections::BTreeMap<String, f32>,
    pub memory: std::collections::BTreeMap<String, [Option<f32>; 3]>,
    pub telemetry: std::collections::HashMap<String, [Option<f32>; 4]>,
}

fn memory_stats(system: &System) -> Vec<(String, String)> {
    use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    let mut rows = vec![
        (
            "In use + modified".into(),
            bytes(system.used_memory() as f32),
        ),
        ("Available".into(), bytes(system.available_memory() as f32)),
        ("Physical total".into(), bytes(system.total_memory() as f32)),
    ];
    let mut info = PERFORMANCE_INFORMATION::default();
    if unsafe { GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32) } != 0 {
        for (name, n) in [
            ("Committed", info.CommitTotal),
            ("Commit limit", info.CommitLimit),
            (
                "Commit remaining",
                info.CommitLimit.saturating_sub(info.CommitTotal),
            ),
            ("Peak commit", info.CommitPeak),
            ("System cache", info.SystemCache),
            ("Paged pool", info.KernelPaged),
            ("Nonpaged pool", info.KernelNonpaged),
        ] {
            rows.push((name.into(), bytes((n * info.PageSize) as f32)));
        }
        rows.push((
            "Threads / handles".into(),
            format!("{} / {}", info.ThreadCount, info.HandleCount),
        ));
    }
    rows
}

pub(crate) fn group_apps(tasks: &[Task]) -> Vec<Task> {
    let mut groups = std::collections::BTreeMap::<String, Task>::new();
    for p in tasks {
        let group = groups.entry(p.name.to_lowercase()).or_insert_with(|| Task {
            name: p.name.clone(),
            ..Default::default()
        });
        group.cpu += p.cpu;
        group.ram += p.ram;
        group.io += p.io;
        group.count += 1;
        group.cpu_ms += p.cpu_ms;
        group.commit += p.commit;
        group.read += p.read;
        group.written += p.written;
        for i in 0..p.vram.len() {
            if let Some(v) = p.vram[i] {
                *group.vram[i].get_or_insert(0.) += v;
            }
        }
        if let Some(n) = p.threads {
            *group.threads.get_or_insert(0) += n;
        }
        group.gpu = group.gpu.into_iter().chain(p.gpu).reduce(f32::max);
    }
    groups.into_values().collect()
}

pub fn start() -> Shared {
    let shared = Shared::default();
    let disk_data = shared.clone();
    thread::spawn(move || {
        loop {
            let disks = sysinfo::Disks::new_with_refreshed_list();
            let volumes = disks
                .iter()
                .filter(|d| d.total_space() > 0)
                .map(|d| {
                    (
                        format!(
                            "{}   {}   {}",
                            d.mount_point().display(),
                            d.name().to_string_lossy(),
                            d.file_system().to_string_lossy()
                        ),
                        d.total_space(),
                        d.available_space(),
                    )
                })
                .collect();
            disk_data.lock().unwrap().volumes = volumes;
            thread::sleep(Duration::from_secs(15));
        }
    });
    let data = shared.clone();
    thread::spawn(move || {
        let mut history = history::load();
        let mut activity = crate::activity::Activity::load();
        data.lock().unwrap().history = history.clone();
        let mut system = System::new();
        let mut kib = 0;
        let installed_bytes = (unsafe {
            windows_sys::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory(
                &mut kib,
            )
        } != 0)
            .then_some(kib * 1024);
        let mut net = crate::network::Tracker::default();
        net.sample(1.);
        let mut pdh = Counters::new();
        let mut settings = crate::power::Settings::default();
        let mut amd = crate::gpu::amd::Provider::default();
        let refresh = ProcessRefreshKind::nothing()
            .with_cpu()
            .with_memory()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet);
        system.refresh_cpu_all();
        data.lock().unwrap().physical = counters::topology(system.cpus().len());
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
        let mut last = Instant::now();
        let mut next_save = 0;
        let mut next_compact = 0;
        loop {
            thread::sleep(Duration::from_secs(2));
            system.refresh_cpu_usage();
            system.refresh_memory();
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh);
            let elapsed = last.elapsed().as_secs_f32();
            last = Instant::now();
            let at = chrono::Local::now().timestamp();
            let adapters = net.sample(elapsed);
            let traffic = |i: usize| {
                adapters
                    .iter()
                    .filter(|a| a.connected)
                    .filter_map(|a| a.rate[i])
                    .reduce(|a, b| a + b)
            };
            let mut boards = crate::gpu::boards();
            let mut counters = pdh.sample(&boards);
            amd.sample(&mut boards, &mut counters.meters);
            let (power, watts) = counters::battery();
            let cores: Vec<_> = system.cpus().iter().map(|c| c.cpu_usage()).collect();
            let mut tasks = Vec::with_capacity(system.processes().len());
            let capacity = cores.len().max(1) as f32;
            let process_stats = std::mem::take(&mut counters.process_stats);
            let threads = crate::system::thread_counts();
            for (id, p) in system.processes() {
                let pid = id.as_u32();
                if pid == 0 {
                    continue;
                }
                let io = p.disk_usage();
                let graphics = counters.process_gpu(pid, &boards);
                let mut stats = process_stats.get(&pid).copied().unwrap_or_default();
                stats.kernel = stats.kernel.map(|v| (v / capacity).min(100.));
                let read = stats.read.unwrap_or(io.read_bytes as f32 / elapsed);
                let write = stats.write.unwrap_or(io.written_bytes as f32 / elapsed);
                tasks.push(Task {
                    stats,
                    parent: p.parent().map(|id| id.as_u32()),
                    session: p.session_id().map(|id| id.as_u32()),
                    cpu_ms: p.accumulated_cpu_time(),
                    read: io.total_read_bytes,
                    written: io.total_written_bytes,
                    commit: stats
                        .commit
                        .map_or_else(|| p.virtual_memory(), |n| n as u64),
                    state: p.status().to_string(),
                    name: p.name().to_string_lossy().into_owned(),
                    path: p.exe().map(|p| p.display().to_string()).unwrap_or_default(),
                    pid,
                    started: p.start_time(),
                    cpu: (stats.cpu.unwrap_or_else(|| p.cpu_usage()) / capacity).clamp(0., 100.),
                    ram: stats.working_set.unwrap_or_else(|| p.memory() as f32),
                    io: read + write,
                    gpu: graphics.usage,
                    threads: threads.get(&pid).copied(),
                    vram: graphics.memory,
                    gpu_engine: graphics.engine,
                    count: 1,
                });
            }
            tasks.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
            let top = (0..4)
                .map(|i| {
                    tasks
                        .iter()
                        .filter(|t| t.metric(i) > 0.)
                        .max_by(|a, b| a.metric(i).total_cmp(&b.metric(i)))
                        .map(|t| (t.name.clone(), t.display(i)))
                        .unwrap_or_else(|| ("Not attributed".into(), "N/A".into()))
                })
                .collect();
            let total = system.total_memory() as f32;
            let used = system.used_memory() as f32;
            let busiest = counters
                .drives
                .iter()
                .filter_map(|(id, v)| v[0].map(|n| (id, n)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let sample = Arc::new(Snapshot {
                at,
                cpu: system.global_cpu_usage().clamp(0., 100.),
                memory: 100. * used / total.max(1.),
                gpu: counters.gpu,
                disk: busiest.map(|(_, v)| v).or(counters.busy),
                busiest_disk: busiest.map(|(id, _)| format!("Disk {id}")),
                disk_average: counters.busy,
                rx: traffic(0),
                tx: traffic(1),
                watts,
                meters: std::mem::take(&mut counters.meters),
                commit_load: counters.commit_load,
                compressed: counters.compressed,
                kernel: counters.kernel_time,
                gpu_temperature: boards.iter().filter_map(|b| b.temperature).reduce(f32::max),
                gpu_dedicated: counters
                    .graphics_memory
                    .values()
                    .filter_map(|v| v[0])
                    .reduce(|a, b| a + b),
                disk_read: counters.read,
                disk_write: counters.write,
                top,
            });
            let apps = group_apps(&tasks);
            activity.record(at, &tasks, &apps);
            let frame = Frame {
                uptime: System::uptime(),
                physical_bytes: system.total_memory(),
                installed_bytes,
                activity: activity.report(),
                boards,
                mem_stats: memory_stats(&system),
                adapters,
                sample: sample.clone(),
                apps,
                tasks,
                power,
                power_settings: settings.read(),
                memory: format!("{} of {}", bytes(used), bytes(total)),
                processor: system
                    .cpus()
                    .first()
                    .map(|c| c.brand().trim().to_owned())
                    .unwrap_or_default(),
                cores,
                sensors: counters,
            };
            let save = at >= next_save || at + history::INTERVAL < next_save;
            let mut error = String::new();
            if save {
                history::append(&mut history, sample.clone());
                let compact = at >= next_compact || at + history::INTERVAL < next_save;
                if let Err(e) = history::store(&history, compact) {
                    error = format!("History not saved: {e}");
                    next_compact = 0
                } else if compact {
                    next_compact = at + 300
                }
                if let Err(e) = activity.save() {
                    error = format!("Could not save application history: {e}")
                }

                next_save = at + history::INTERVAL;
            }
            let activity = frame
                .tasks
                .iter()
                .map(|p| {
                    (
                        (p.pid, p.started),
                        [Some(p.cpu), Some(p.ram), Some(p.io), p.gpu],
                    )
                })
                .collect();
            let mut d = data.lock().unwrap();
            d.calls.record(&frame);
            d.network_history
                .push_back(frame.adapters.iter().map(|a| (a.id, a.rate)).collect());
            if d.network_history.len() > 60 {
                d.network_history.pop_front();
            }
            d.record_tasks(activity);
            d.gpu_history.push_back(GpuSample {
                engines: frame.sensors.engines.clone(),
                memory: frame.sensors.graphics_memory.clone(),
                telemetry: frame
                    .boards
                    .iter()
                    .map(|b| {
                        (
                            b.key.clone(),
                            [
                                b.temperature,
                                b.clock.map(|v| v as f32),
                                b.memory_clock.map(|v| v as f32),
                                b.power,
                            ],
                        )
                    })
                    .collect(),
            });
            if d.gpu_history.len() > 60 {
                d.gpu_history.pop_front();
            }
            d.disk_history.push_back(frame.sensors.drives.clone());
            if d.disk_history.len() > 60 {
                d.disk_history.pop_front();
            }
            d.core_history.push_back(
                frame
                    .cores
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        let [user, kernel] =
                            frame.sensors.cpu_modes.get(&i).copied().unwrap_or_default();
                        [Some(v), user, kernel]
                    })
                    .collect(),
            );
            if d.core_history.len() > 60 {
                d.core_history.pop_front();
            }
            let c = &frame.sensors;
            d.memory_history
                .push_back([c.commit_load, c.compressed, c.pages, c.pages_out]);
            if d.memory_history.len() > 60 {
                d.memory_history.pop_front();
            }
            d.frame = Arc::new(frame);
            d.recent.push_back(sample.clone());
            if d.recent.len() > 60 {
                d.recent.pop_front();
            }
            if save {
                history::append(&mut d.history, sample);
                d.error = error;
            }
        }
    });
    shared
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn demand_expires_old_samples_and_ignores_missing_gpu_data() {
        let mut data = Data::default();
        let sample =
            |start, cpu, gpu| TaskSample::from([((44, start), [Some(cpu), None, None, gpu])]);
        data.record_tasks(sample(1, 80., Some(90.)));
        for _ in 0..59 {
            data.record_tasks(sample(2, 4., None));
        }
        data.record_tasks(sample(2, 4., Some(30.)));
        assert!(!data.demand.contains_key(&(44, 1)));
        let current = &data.demand[&(44, 2)];
        assert_eq!(current.samples(), 60);
        assert_eq!(current.average(0), Some(4.));
        assert_eq!(current.average(1), Some(30.));
    }
    #[test]
    fn groups_names_without_making_an_actionable_pid() {
        let task = Task {
            name: "Browser.exe".into(),
            pid: 20,
            cpu: 7.,
            ram: 90.,
            gpu: Some(4.),
            ..Default::default()
        };
        let other = Task {
            name: "browser.EXE".into(),
            pid: 25,
            gpu: None,
            ..task.clone()
        };
        let apps = group_apps(&[task, other]);
        assert_eq!(apps.len(), 1);
        assert_eq!(
            (apps[0].cpu, apps[0].ram, apps[0].gpu, apps[0].pid),
            (14., 180., Some(4.), 0)
        );
    }
}
