#[path = "archive.rs"]
mod archive;
#[path = "inspect.rs"]
mod inspect;
#[path = "timeline.rs"]
mod timeline;
#[path = "traces.rs"]
mod traces;
#[path = "usage.rs"]
mod usage;

use anyhow::{Result, bail, ensure};
use rusty_pulse_engine::{
    activity::Activity,
    awake::KeepAwake,
    counters::{self, Counters},
    desktop, gpu,
    history::{self, Snapshot},
    monitor::{self, Data, Frame, Task},
    network, power, system,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Instant,
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Default)]
pub struct Engine {
    sampler: Option<Sampler>,
    history: VecDeque<Arc<Snapshot>>,
    trend: VecDeque<Arc<Snapshot>>,
    activity: Activity,
    archive: archive::Archive,
    data: Data,
    scan: inspect::Scan,
    awake: KeepAwake,
    notebook: usage::Notebook,
}

struct Sampler {
    system: System,
    pdh: Counters,
    network: network::Tracker,
    power: power::Settings,
    amd: gpu::amd::Provider,
    previous: HashMap<(u32, u64), (u64, u64)>,
    traces: traces::Traces,
    physical: Vec<Vec<usize>>,
    installed: Option<u64>,
    last: Instant,
}

fn refresh(system: &mut System) {
    system.refresh_cpu_usage();
    system.refresh_memory();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cpu()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_memory(),
    );
}

impl Sampler {
    fn start() -> Self {
        let mut system = System::new();
        let mut network = network::Tracker::default();
        let mut kib = 0;
        let installed = (unsafe {
            windows_sys::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory(
                &mut kib,
            )
        } != 0)
            .then(|| kib.checked_mul(1024))
            .flatten();
        refresh(&mut system);
        network.sample(1.);
        Self {
            pdh: Counters::new(),
            traces: traces::Traces::default(),
            physical: counters::topology(system.cpus().len()),
            installed,
            previous: system
                .processes()
                .iter()
                .map(|(pid, p)| {
                    let io = p.disk_usage();
                    (
                        (pid.as_u32(), p.start_time()),
                        (io.total_read_bytes, io.total_written_bytes),
                    )
                })
                .collect(),
            system,
            network,
            power: power::Settings::default(),
            amd: gpu::amd::Provider::default(),
            last: Instant::now(),
        }
    }

    fn read(&mut self) -> Result<(Frame, Value)> {
        refresh(&mut self.system);
        let elapsed = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        let system = &self.system;
        let total = system.total_memory();
        let cores: Vec<_> = system.cpus().iter().map(|c| c.cpu_usage()).collect();
        ensure!(
            total != 0 && !cores.is_empty(),
            "Windows didn't report processor or memory capacity. Try resuming sampling."
        );
        let capacity = cores.len() as f32;
        let adapters = self.network.sample(elapsed);
        let traffic = |i: usize| {
            adapters
                .iter()
                .filter(|a| a.connected)
                .filter_map(|a| a.rate[i])
                .reduce(|a, b| a + b)
        };
        let mut boards = gpu::boards();
        let mut c = self.pdh.sample(&boards);
        self.amd.sample(&mut boards, &mut c.meters);
        let mut tasks = Vec::with_capacity(system.processes().len());
        let mut next = HashMap::with_capacity(system.processes().len());
        let threads = system::thread_counts();
        for (pid, p) in system.processes() {
            let pid = pid.as_u32();
            if pid == 0 {
                continue;
            }
            let started = p.start_time();
            let io = p.disk_usage();
            let totals = (io.total_read_bytes, io.total_written_bytes);
            next.insert((pid, started), totals);
            let mut stats = c.process_stats.get(&pid).copied().unwrap_or_default();
            stats.kernel = stats.kernel.map(|n| (n / capacity).min(100.));
            let graphics = c.process_gpu(pid, &boards);
            let fallback = io_rate(self.previous.get(&(pid, started)).copied(), totals, elapsed);
            if fallback.is_some() {
                stats.read = stats.read.or(Some(io.read_bytes as f32 / elapsed));
                stats.write = stats.write.or(Some(io.written_bytes as f32 / elapsed));
            }
            tasks.push(Task {
                name: p.name().to_string_lossy().into_owned(),
                pid,
                started,
                parent: p.parent().map(|id| id.as_u32()),
                session: p.session_id().map(|id| id.as_u32()),
                state: p.status().to_string(),
                path: p
                    .exe()
                    .map(|file| file.display().to_string())
                    .unwrap_or_default(),
                threads: threads.get(&pid).copied(),
                commit: stats
                    .commit
                    .map_or_else(|| p.virtual_memory(), |n| n as u64),
                count: 1,
                cpu: (stats.cpu.unwrap_or_else(|| p.cpu_usage()) / capacity).clamp(0., 100.),
                ram: stats.working_set.unwrap_or_else(|| p.memory() as f32),
                gpu: graphics.usage,
                io: stats
                    .read
                    .zip(stats.write)
                    .map(|(a, b)| a + b)
                    .or(fallback)
                    .unwrap_or_default(),
                cpu_ms: p.accumulated_cpu_time(),
                read: totals.0,
                written: totals.1,
                gpu_engine: graphics.engine,
                vram: graphics.memory,
                stats,
            });
        }
        self.previous = next;
        let busiest = c
            .drives
            .iter()
            .filter_map(|(k, v)| v[0].map(|n| (k, n)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let (battery, watts) = counters::battery();
        let sample = Arc::new(Snapshot {
            at: chrono::Local::now().timestamp(),
            cpu: system.global_cpu_usage().clamp(0., 100.),
            memory: 100. * system.used_memory() as f32 / total as f32,
            disk: busiest.map(|(_, n)| n).or(c.busy),
            busiest_disk: busiest.map(|(k, _)| format!("Disk {k}")),
            disk_average: c.busy,
            disk_read: c.read,
            disk_write: c.write,
            gpu: c.gpu,
            gpu_temperature: boards.iter().filter_map(|b| b.temperature).reduce(f32::max),
            gpu_dedicated: c
                .graphics_memory
                .values()
                .filter_map(|v| v[0])
                .reduce(|a, b| a + b),
            rx: traffic(0),
            tx: traffic(1),
            kernel: c.kernel_time,
            commit_load: c.commit_load,
            compressed: c.compressed,
            top: leaders(&tasks),
            watts,
            meters: std::mem::take(&mut c.meters),
        });
        self.traces.observe(&sample, &c, &cores, &boards, &adapters);
        let processes: HashMap<_, _> = tasks.iter().map(|t| (t.pid, t)).collect();
        let engines = c
            .engines
            .iter()
            .map(|(id, usage)| {
                let mut users = c.engine_users.get(id).cloned().unwrap_or_default();
                users.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
                let users = users.iter().filter_map(|(pid, value)| {
                    let process = processes.get(pid)?;
                    Some(json!({"pid":pid,"name":process.name,"started":process.started,"load":value}))
                }).collect::<Vec<_>>();
                json!({"id":id,"usage":usage,"clients":users})
            })
            .collect::<Vec<_>>();
        let mut devices = json!({
            "cores": cores, "processor": system.cpus()[0].brand().trim(),
            "uptime": System::uptime(), "frequency": c.frequency, "user": c.user_time,
            "queue": c.system_queue, "physical": total, "available": system.available_memory(), "installed": self.installed,
            "faults": c.faults, "pages": c.pages, "pages_out": c.pages_out,
            "logical": (0..cores.len()).map(|id|self.traces.processors(&[id])).collect::<Vec<_>>(),
            "physical_cores": self.physical.iter().map(|row|self.traces.processors(row)).collect::<Vec<_>>(),
            "memory_stats":monitor::memory(system),"standby":c.standby,"modified":c.modified,
            "thermal":c.thermal,"interrupts":c.interrupts,"switches":c.context_switches,
            "dpc":c.dpc_time,"utility":c.utility,"paging":c.paging_file,
            "drives": c.drives, "engines": engines,
            "power": self.power.read(), "battery": battery,
            "subtotal": power::subtotal(&sample.meters)
        });
        devices["traces"] = self.traces.graphs();
        devices["idle"] = json!(c.idle_states);
        devices["performance"] = json!(c.performance);
        devices["free"] = json!(c.free);
        devices["disk_stats"] = json!([c.iops, c.latency, c.queue]);
        devices["adapters"]=json!(adapters.iter().map(|a| json!({
                "id":a.id, "name": a.name, "type": a.kind, "connected": a.connected, "hardware":a.hardware, "rate": a.rate,
                "errors": a.errors, "wireless": a.wireless.as_ref().map(|w| &w.detail),
                "description":a.description,"link":a.link,"packets":a.packets,"packet_rate":a.packet_rate,
                "totals":a.totals,"discarded":a.discarded,"mtu":a.mtu,"addresses":a.addresses
            })).collect::<Vec<_>>());
        devices["boards"] = inspect::graphics(&boards, &c, &processes);
        Ok((
            Frame {
                sample,
                cores,
                adapters,
                physical_bytes: total,
                apps: monitor::group(&tasks),
                tasks,
                ..Default::default()
            },
            devices,
        ))
    }
}

fn io_rate(previous: Option<(u64, u64)>, now: (u64, u64), seconds: f32) -> Option<f32> {
    let (read, written) = previous?;
    let delta = now
        .0
        .checked_sub(read)?
        .checked_add(now.1.checked_sub(written)?)?;
    (seconds > 0.).then_some(delta as f32 / seconds)
}

fn metric(t: &Task, i: usize) -> Option<f32> {
    [Some(t.cpu), Some(t.ram), Some(t.io), t.gpu][i]
}

fn leaders(tasks: &[Task]) -> Vec<(String, String)> {
    (0..4)
        .map(|i| {
            let top = tasks
                .iter()
                .filter_map(|t| Some((t, metric(t, i)?)))
                .filter(|(_, n)| *n > 0.)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let Some((t, n)) = top else {
                return ("Not attributed".into(), "N/A".into());
            };
            let value = match i {
                1 => format!("{:.1} MiB", n / 1_048_576.),
                2 => format!("{:.1} KiB/s", n / 1024.),
                _ => format!("{n:.1}%"),
            };
            (t.name.clone(), value)
        })
        .collect()
}

fn energy(samples: &VecDeque<Arc<Snapshot>>, now: i64, meter: &power::Sensor) -> Option<f32> {
    let mut previous = None;
    let mut result = None;
    let start = samples.partition_point(|s| s.at < now - 3600);
    for sample in samples.range(start..) {
        let current = power::reading(&sample.meters, meter);
        if let (Some((last, watts)), Some(value)) = (previous, current) {
            let elapsed = sample.at - last;
            if (1..history::INTERVAL * 2).contains(&elapsed) {
                *result.get_or_insert(0.) += (watts + value) * 0.5 * elapsed as f32 / 3600.;
            }
        }
        previous = current.map(|v| (sample.at, v));
    }
    result
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        match request["op"].as_str() {
            Some("usage") => self
                .notebook
                .handle(&crate::data_dir()?.join("subscriptions-v1.json"), request),
            Some("windows") => self.scan.run(request, &self.data.frame.tasks),
            Some("volumes") => inspect::volumes(request),
            Some("calls") => Ok(inspect::calls(
                &self.data,
                if request["minutes"] == 15 { 15 } else { 2 },
            )),
            Some("task") => self.control(request),
            Some("power_request") => {
                self.awake.refresh();
                Ok(json!(self.awake.target()))
            }
            Some("remember") => {
                ensure!(
                    request["confirmed"] == true,
                    "Review the history storage change first"
                );
                let Some(enabled) = request["enabled"].as_bool() else {
                    bail!("Choose a history preference");
                };
                self.archive.configure(
                    &crate::data_dir()?,
                    enabled,
                    &self.history,
                    &self.activity,
                )?;
                if !enabled {
                    self.history.clear();
                    self.activity = Activity::default();
                }
                Ok(json!(enabled))
            }
            Some("sample") => self.sample(request.get("watch")),
            Some("pause") => {
                self.pause(chrono::Local::now().timestamp());
                Ok(json!(true))
            }
            Some("history") => self.rewind(request),
            _ => bail!("Unknown Pulse operation"),
        }
    }

    fn control(&mut self, request: &Value) -> Result<Value> {
        self.awake.refresh();
        if request["action"] == "off" {
            self.awake.stop();
            return Ok(json!(null));
        }
        let row = inspect::task(&self.data.frame.tasks, request)?;
        match request["action"].as_str() {
            Some("location") => Ok(json!(inspect::local_folder(&row.path)?)),
            Some("properties") => {
                let file = if inspect::local_folder(&row.path).is_ok() {
                    desktop::file_info(&row.path)
                } else {
                    desktop::FileInfo::default()
                };
                Ok(
                    json!({"company":file.company,"version":file.version,"description":file.description,
                        "watch":inspect::watch(&self.data, request)}),
                )
            }
            Some("end") => {
                desktop::end_task(row).map_err(anyhow::Error::msg)?;
                Ok(json!(true))
            }
            Some("awake") => {
                ensure!(
                    self.awake.target().is_none(),
                    "Turn off the current power request first."
                );
                self.awake.start(row);
                if let Some(Err(error)) = &self.awake.notice {
                    bail!("{error}")
                }
                Ok(json!(self.awake.target()))
            }
            _ => bail!("Unknown process command"),
        }
    }

    fn pause(&mut self, at: i64) {
        self.sampler = None;
        self.trend.clear();
        self.data.calls = Default::default();
        self.data.demand.clear();
        self.data.task_history.clear();
        // Start fresh process baselines without losing already observed usage.
        self.activity.record(at, &[], &[]);
    }

    fn sample(&mut self, watch: Option<&Value>) -> Result<Value> {
        if self.sampler.is_none()
            && let Err(error) = crate::data_dir().and_then(|dir| {
                self.archive.restore(
                    dir,
                    chrono::Local::now().timestamp(),
                    &mut self.history,
                    &mut self.activity,
                )
            })
        {
            self.archive.issue = Some(format!(
                "Saved history unavailable. Continuing in memory. {error:#}"
            ));
        }
        let sampler = self.sampler.get_or_insert_with(Sampler::start);
        if sampler.last.elapsed().as_secs_f32() < 0.5 {
            return Ok(json!({"ready":false}));
        }
        let (frame, devices) = sampler.read()?;
        Ok(self.accept(frame, devices, watch))
    }

    fn accept(&mut self, frame: Frame, mut devices: Value, watch: Option<&Value>) -> Value {
        let sample = frame.sample.clone();
        let at = sample.at;
        if self
            .trend
            .back()
            .is_some_and(|s| at - s.at > 5 || at <= s.at)
        {
            self.trend.clear();
            self.data.demand.clear();
            self.data.task_history.clear();
            self.activity.record(at, &[], &[]);
        }
        self.activity.record(at, &frame.tasks, &frame.apps);
        monitor::observe(&mut self.data, frame);
        if self
            .history
            .back()
            .is_none_or(|s| s.at > at || at - s.at >= history::INTERVAL)
        {
            history::append(&mut self.history, sample.clone());
            self.archive.record(&self.history, &self.activity);
        }
        self.trend.push_back(sample.clone());
        if self.trend.len() > 60 {
            self.trend.pop_front();
        }
        devices["meters"] = json!(
            sample
                .meters
                .iter()
                .map(|(s, _)| {
                    let points = self
                        .trend
                        .iter()
                        .map(|p| power::reading(&p.meters, s))
                        .collect::<Vec<_>>();
                    (s.name(), s.source(), points, energy(&self.history, at, s))
                })
                .collect::<Vec<_>>()
        );
        self.awake.refresh();
        let mut peaks = timeline::Peaks::default();
        let trend: Vec<_> = self.trend.iter().map(|s| peaks.observe(s)).collect();
        let host = inspect::host(&self.data.frame.tasks);
        let rows = |tasks: &[Task]| {
            tasks
                .iter()
                .map(|t| inspect::process(t, &self.data, host))
                .collect::<Vec<_>>()
        };
        json!({
            "ready": true, "sample": sample.as_ref(), "diagnosis": history::diagnosis(&sample),
            "watch":watch.filter(|w|w.is_object()).and_then(|w|inspect::watch(&self.data,w)),
            "trend": trend, "peaks": peaks,
            "hardware": devices, "tasks": rows(&self.data.frame.tasks), "apps": rows(&self.data.frame.apps), "usage": self.activity.report(),
            "awake":self.awake.target(),"archive_error":self.archive.issue,"remember":self.archive.enabled()
        })
    }

    fn rewind(&self, request: &Value) -> Result<Value> {
        let sort = request["sort"].as_str().unwrap_or("recent");
        let filter = request["filter"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let mut offset = request["offset"].as_u64().unwrap_or_default() as usize;
        let minutes = request["minutes"]
            .as_i64()
            .unwrap_or_else(|| request["hours"].as_i64().unwrap_or(24).clamp(1, 24) * 60)
            .clamp(1, 1440);
        let newest = self.history.back().map_or(0, |s| s.at);
        let until = request["until"]
            .as_i64()
            .filter(|&n| n <= newest && self.history.front().is_some_and(|s| n >= s.at))
            .unwrap_or(newest);
        let mut matches: Vec<_> = self
            .history
            .iter()
            .rev()
            .skip_while(|s| s.at > until)
            .take_while(|s| s.at >= until - minutes * 60)
            .collect();
        let timeline = timeline::Timeline::new(&matches, until, 240);
        matches.retain(|s| {
            filter.is_empty()
                || s.top
                    .iter()
                    .any(|(name, _)| name.to_lowercase().contains(&filter))
        });
        let key: fn(&Snapshot) -> Option<f32> = match sort {
            "recent" => |_| None,
            "cpu" => |s| Some(s.cpu),
            "memory" => |s| Some(s.memory),
            "disk" => |s| s.disk,
            "gpu" => |s| s.gpu,
            "tx" => |s| s.tx,
            "rx" => |s| s.rx,
            "disk_read" => |s| s.disk_read,
            "disk_write" => |s| s.disk_write,
            "watts" => |s| s.watts,
            "gpu_temperature" => |s| s.gpu_temperature,
            _ => bail!("Choose a history metric"),
        };
        if sort != "recent" {
            matches.retain(|s| key(s).is_some());
            matches.sort_by(|a, b| {
                key(b)
                    .partial_cmp(&key(a))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        let focus = request["focus"]
            .as_i64()
            .and_then(|at| matches.iter().position(|s| s.at == at));
        if let Some(index) = focus {
            offset = index / 100 * 100;
        } else if offset >= matches.len() {
            offset = 0;
        }
        let rows = matches
            .iter()
            .skip(offset)
            .take(100)
            .map(|s| json!({"sample":s.as_ref(), "diagnosis":history::diagnosis(s),
                "gap_until":timeline.gaps.get(&s.at),
                "meters":s.meters.iter().map(|(meter,value)|(meter.name(),value)).collect::<Vec<_>>()}))
            .collect::<Vec<_>>();
        Ok(
            json!({"total":matches.len(), "rows":rows,"remember":self.archive.enabled(),"issue":self.archive.issue,
                "offset":offset,"focus":focus.map(|i| i - offset),"graph":timeline.graph}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_baselines_and_reset_counters_never_turn_into_io_spikes() {
        assert_eq!(io_rate(None, (30, 50), 2.), None);
        assert_eq!(io_rate(Some((31, 1)), (30, 50), 2.), None);
        assert_eq!(io_rate(Some((20, 10)), (30, 50), 2.), Some(25.));
    }

    #[test]
    fn resuming_ignores_work_done_during_a_pause() {
        let mut engine = Engine::default();
        let mut tasks = [Task {
            name: "Example".into(),
            cpu_ms: 10,
            ..Task::default()
        }];
        engine.activity.record(1, &tasks, &tasks);
        tasks[0].cpu_ms = 30;
        engine.activity.record(2, &tasks, &tasks);
        engine.pause(3);
        tasks[0].cpu_ms = 100;
        engine.activity.record(4, &tasks, &tasks);
        assert_eq!(engine.activity.report()[0].cpu_ms, 20);
    }

    #[test]
    fn sensor_energy_stops_at_missing_values_and_pauses() {
        let sensor = power::Sensor::Package(0);
        let series = [
            (0, Some(360.)),
            (10, Some(720.)),
            (20, None),
            (30, Some(20.)),
            (60, Some(100.)),
        ]
        .into_iter()
        .map(|(at, w)| {
            Arc::new(Snapshot {
                at,
                meters: vec![(sensor.clone(), w)],
                ..Default::default()
            })
        })
        .collect();
        assert_eq!(energy(&series, 60, &sensor), Some(1.5));
        assert_eq!(energy(&series, 3700, &sensor), None);
    }

    #[test]
    fn dashboard_peaks_follow_the_visible_window_and_skip_missing_counters() {
        let mut engine = Engine::default();
        let mut read = |at, disk| {
            let frame = Frame {
                sample: Arc::new(Snapshot {
                    at,
                    disk,
                    ..Default::default()
                }),
                ..Default::default()
            };
            engine.accept(frame, json!({}), None)
        };
        read(100, Some(98.));
        for at in 101..=159 {
            read(at, Some(20.));
        }
        let data = read(160, None);
        assert_eq!(data["peaks"][2], json!([159, 20.]));
        assert!(data["trend"][59][2].is_null());
        assert!(data["peaks"][3].is_null());
        let after_gap = read(170, Some(0.));
        assert_eq!(after_gap["peaks"][2], json!([170, 0.]));
    }

    #[test]
    fn monitored_samples_link_usage_process_and_meter_trends_until_a_gap() {
        let watch = json!({"pid":18,"started":12,"name":"Demo"});
        let frame = |at, cpu_ms, watts| {
            let tasks = vec![Task {
                name: "Demo".into(),
                pid: 18,
                started: 12,
                cpu: 50.,
                cpu_ms,
                ..Default::default()
            }];
            Frame {
                sample: Arc::new(Snapshot {
                    at,
                    cpu: 50.,
                    top: leaders(&tasks),
                    meters: vec![(power::Sensor::Package(0), watts)],
                    ..Default::default()
                }),
                apps: monitor::group(&tasks),
                tasks,
                ..Default::default()
            }
        };
        let mut engine = Engine::default();
        engine.accept(frame(100, 100, Some(12.)), json!({}), None);
        let data = engine.accept(frame(102, 200, None), json!({}), Some(&watch));
        assert_eq!(data["usage"][0]["cpu_ms"], 100);
        assert_eq!(data["hardware"]["meters"][0][2], json!([12., null]));
        assert_eq!(data["watch"]["trend"][1], json!([50., 0., null, null]));
        assert_eq!(data["tasks"][0]["observed"], 2);
        assert!(data["apps"][0]["io"].is_null());
        let data = engine.accept(frame(130, 900, Some(30.)), json!({}), Some(&watch));
        assert_eq!(data["usage"][0]["cpu_ms"], 100);
        assert_eq!(data["watch"]["trend"].as_array().unwrap().len(), 1);
        assert_eq!(data["hardware"]["meters"][0][2], json!([30.]));
        assert!(data["hardware"]["meters"][0][3].is_null());
        let history = engine.rewind(&json!({"filter":"Demo"})).unwrap();
        assert_eq!(history["graph"]["gaps"], 1);
        assert_eq!(history["rows"][0]["meters"][0][1], 30.);
    }

    #[test]
    fn stale_process_and_unconfirmed_actions_fail_before_touching_windows() {
        let mut engine = Engine::default();
        engine.data.frame = Arc::new(Frame {
            tasks: vec![Task {
                pid: 934,
                started: 18,
                name: "demo".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        for (started, confirmed) in [(17, true), (18, false)] {
            assert!(engine.handle(&json!({"op":"task","action":"end","pid":934,"name":"demo","started":started,"confirmed":confirmed})).is_err());
        }
    }

    #[test]
    fn rewind_filters_leaders_preserves_ties_and_excludes_missing_gpu() {
        let mut engine = Engine::default();
        for (at, gpu, name) in [
            (1, Some(95.), "Render"),
            (2, None, "Render"),
            (3, Some(95.), "Render"),
            (4, Some(98.), "Other"),
        ] {
            engine.history.push_back(Arc::new(Snapshot {
                at,
                gpu,
                top: vec![(name.into(), "10%".into())],
                ..Default::default()
            }));
        }
        let result = engine
            .handle(&json!({"op":"history","sort":"gpu","filter":"rend"}))
            .unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["rows"][0]["sample"]["at"], 3);
        assert_eq!(result["rows"][0]["diagnosis"][0], "GPU is busy");
    }

    #[test]
    fn rewinding_holds_the_page_anchor_and_locates_a_peak_on_an_older_page() {
        let mut engine = Engine::default();
        for at in (1..=1251).step_by(10) {
            engine.history.push_back(Arc::new(Snapshot {
                at,
                cpu: if at == 61 { 93. } else { 1. },
                ..Default::default()
            }));
        }
        let report = engine
            .rewind(&json!({"minutes":20,"until":1201,"focus":61}))
            .unwrap();
        assert_eq!(report["total"], 121);
        assert_eq!(report["offset"], 100);
        assert_eq!(report["focus"], 14);
        assert_eq!(report["graph"]["peaks"][0][0], 61);
        assert_eq!(report["rows"][14]["sample"]["at"], 61);
        let filtered = engine.rewind(&json!({"minutes":10,"until":1201})).unwrap();
        assert_eq!(filtered["total"], 61);
        assert_eq!(filtered["rows"][0]["sample"]["at"], 1201);
    }
}
