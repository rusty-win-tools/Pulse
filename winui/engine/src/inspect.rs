use anyhow::{Context, Result, bail, ensure};
use rusty_pulse_engine::{
    awake, counters, desktop, gpu,
    monitor::{self, Data, Shared, Task},
    network::Link,
    system,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    os::windows::fs::MetadataExt,
    path::{Component, Path},
    ptr::null_mut,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW,
};

pub fn process(row: &Task, data: &Data, host: Option<u32>) -> Value {
    let stats = row.stats;
    let demand = data.demand.get(&(row.pid, row.started));
    let restricted = host
        .is_none_or(|id| id == row.pid)
        .then_some("Choose a process other than Pulse");
    json!({
        "name":row.name,"pid":row.pid,"started":row.started,"path":row.path,
        "count":row.count,"state":row.state,"parent":row.parent,"session":row.session,
        "cpu":row.cpu,"cpu_ms":row.cpu_ms, "threads":row.threads,"kernel":stats.kernel,
        "read":row.read,"written":row.written,"read_rate":stats.read,"write_rate":stats.write,
        "io":(stats.read.is_some() && stats.write.is_some()).then_some(row.io),
        "ram":row.ram,"private":stats.private_ws,"peak":stats.peak_ws,"commit":row.commit,
        "gpu":row.gpu,"engine":row.gpu_engine,"dedicated":row.vram[0],"shared":row.vram[1],"gpu_commit":row.vram[2],
        "priority":stats.priority, "handles":stats.handles, "faults":stats.faults,
        "avg_cpu": demand.and_then(|d|d.average(0)), "avg_gpu":demand.and_then(|d|d.average(1)),
        "observed":demand.map(|d|d.samples()), "hint":row.explanation(),
        "end_reason":restricted.or_else(||row.end_restriction()),"awake_reason":restricted.or_else(||awake::restriction(row))
    })
}

pub fn host(rows: &[Task]) -> Option<u32> {
    // The classic checks protect the engine's own PID. Also protect its WinUI parent.
    rows.iter()
        .find(|t| t.pid == std::process::id())
        .and_then(|t| t.parent)
}

fn matching<'a>(rows: &'a [Task], request: &Value) -> Option<&'a Task> {
    rows.iter().find(|r| {
        r.pid > 0
            && request["pid"] == r.pid
            && request["started"] == r.started
            && request["name"] == r.name
    })
}

pub fn watch(data: &Data, request: &Value) -> Option<Value> {
    let row = matching(&data.frame.tasks, request)?;
    let trend = data
        .task_history
        .iter()
        .map(|s| s.get(&(row.pid, row.started)))
        .collect::<Vec<_>>();
    Some(json!({"trend":trend,"links":relatives(&data.frame.tasks, row)}))
}

pub fn task<'a>(rows: &'a [Task], request: &Value) -> Result<&'a Task> {
    let row = matching(rows, request).context(
        "The selected process exited or changed. Resume monitoring and select it again.",
    )?;
    ensure!(
        matches!(request["action"].as_str(), Some("properties" | "location"))
            || (host(rows).is_some_and(|id| id != row.pid) && request["confirmed"] == true),
        "Choose another process and confirm this action."
    );
    Ok(row)
}

pub fn relatives(rows: &[Task], row: &Task) -> Value {
    let is_parent = |a: &Task, b: &Task| {
        a.pid != b.pid && b.parent == Some(a.pid) && a.started > 0 && a.started <= b.started
    };
    let summary = |p: &Task| json!({"name":p.name, "pid":p.pid, "started":p.started});
    let parent = rows.iter().find(|p| is_parent(p, row)).map(summary);
    let children = rows
        .iter()
        .filter(|p| is_parent(row, p))
        .map(summary)
        .collect::<Vec<_>>();
    json!({"parent":parent,"children":children})
}

pub fn local_folder(image: &str) -> Result<&Path> {
    let file = Path::new(image);
    ensure!(
        crate::store::local(file),
        "The image is not on a local drive."
    );
    let root = [image.as_bytes()[0] as u16, b':' as u16, b'\\' as u16, 0];
    ensure!(
        matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 3 | 6),
        "Choose an image on a local fixed drive."
    );
    let mut current = file
        .ancestors()
        .last()
        .context("No local folder available.")?
        .to_owned();
    for part in file.components().skip(2) {
        let Component::Normal(name) = part else {
            bail!("Choose a direct local path.")
        };
        current.push(name);
        let info = std::fs::symlink_metadata(&current)?;
        ensure!(
            info.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) == 0,
            "Offline images and links cannot be opened."
        );
    }
    ensure!(file.is_file(), "The image is no longer available.");
    file.parent().context("No containing folder.")
}

fn volume(letter: char, name: String, filesystem: String, total: u64, free: u64) -> Value {
    let percent = total
        .checked_sub(free)
        .filter(|_| total > 0)
        .map(|used| used as f64 * 100. / total as f64);
    json!({"letter":format!("{letter}:"),"name":name,"filesystem":filesystem,
        "total":total,"free":free,"used":percent})
}

pub fn volumes(request: &Value) -> Result<Value> {
    ensure!(
        request["requested"] == true,
        "Choose to read local volumes first."
    );
    let drives = unsafe { GetLogicalDrives() };
    ensure!(drives != 0, "Windows did not list any mounted drives.");
    let mut result = Vec::new();
    for n in 0..26 {
        if drives & (1 << n) == 0 {
            continue;
        }
        let letter = (b'A' + n) as char;
        let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
        if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 3 | 6) {
            continue;
        }
        let (mut total, mut free) = (0, 0);
        if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut()) } == 0 {
            continue;
        }
        let mut name = [0; 261];
        let mut filesystem = [0; 64];
        let text = |s: &[u16]| {
            String::from_utf16_lossy(s)
                .trim_end_matches('\0')
                .to_owned()
        };
        let status = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                null_mut(),
                null_mut(),
                null_mut(),
                filesystem.as_mut_ptr(),
                filesystem.len() as u32,
            )
        };
        let (label, fs) = if status == 0 {
            (String::new(), String::new())
        } else {
            (text(&name), text(&filesystem))
        };
        result.push(volume(letter, label, fs, total, free));
    }
    Ok(Value::Array(result))
}

pub fn graphics(
    boards: &[gpu::Board],
    c: &counters::Reading,
    tasks: &HashMap<u32, &Task>,
) -> Value {
    let mut keys: Vec<_> = boards.iter().map(|b| b.key.as_str()).collect();
    let mut extras: Vec<_> = c
        .graphics_memory
        .keys()
        .map(String::as_str)
        .chain(
            c.engines
                .keys()
                .filter_map(|k| k.split_once("_phys_").map(|(prefix, _)| prefix)),
        )
        .filter(|key| !keys.contains(key))
        .collect();
    extras.sort_unstable();
    extras.dedup();
    keys.extend(extras);
    let rows = keys.into_iter().map(|key| {
        let board = boards.iter().find(|b| b.key == key);
        let mut clients = c.clients.get(key).into_iter().flat_map(|g| g.iter()).collect::<Vec<_>>();
        clients.sort_unstable_by(|(pa,a),(pb,b)| b.usage.partial_cmp(&a.usage)
            .unwrap_or(std::cmp::Ordering::Equal).then_with(|| pa.cmp(pb)));
        let clients = clients.into_iter().filter_map(|(pid, p)| {
            let task = tasks.get(pid)?;
            Some(json!({"name":task.name,"pid":pid,"started":task.started,"memory":p.memory,"usage":p.usage,"engine":p.engine}))
        }).collect::<Vec<_>>();
        json!({
            "key":key, "name":board.map(|b| &b.name),
            "temperature":board.and_then(|b| b.temperature), "clock":board.and_then(|b| b.clock),
            "capacity":board.map(|b| b.dedicated).filter(|n| *n > 0), "memory":c.graphics_memory.get(key),
            "driver":board.and_then(|b| b.driver_model.as_ref()), "fan":board.and_then(|b| b.fan),
            "architecture":board.map(|b| &b.architecture), "location":board.and_then(|b| b.location.as_ref()),
            "bios":board.map(|b| &b.bios), "voltage":board.and_then(|b| b.voltage),
            "power":board.and_then(|b| b.power), "memory_clock":board.and_then(|b| b.memory_clock),
            "hotspot":board.and_then(|b| b.hotspot), "memory_temp":board.and_then(|b| b.memory_temp),
            "bandwidth":board.and_then(|b| b.max_bandwidth), "pcie":board.and_then(|b| b.max_pcie),
            "non_budget":board.and_then(|b| b.non_budget),
            "shared":board.map(|b| b.shared).filter(|n| *n > 0), "max_clock":board.and_then(|b| b.max_clock),
            "max_memory_clock":board.and_then(|b| b.max_memory_clock),"clients":clients
        })
    }).collect();
    Value::Array(rows)
}

pub fn calls(data: &Data, minutes: i64) -> Value {
    let adapters=data.frame.adapters.iter().filter_map(|a| {
        let wifi=a.wireless.as_ref()?;
        let points=data.calls.recent(a.id,minutes);
        let timeline=points.iter().enumerate().map(|(i,p)| {
            let before=if i>0 { p.drop_from(points[i-1]) } else { None };
            json!({"at":p.at,"signal":p.link.percent(),"disconnected":matches!(p.link,Link::Disconnected),
                "cpu":p.cpu,"memory":p.memory,"before":before,"pressure":p.pressure()})
        }).collect::<Vec<_>>();
        Some(json!({"id":a.id,"name":a.name,"description":wifi.detail,"points":timeline}))
    }).collect::<Vec<_>>();
    json!(adapters)
}

fn row(title: &str, state: &str, body: String, pid: Option<u32>, session: Option<u32>) -> Value {
    json!({"name":title,"state":state,"body":body,"pid":pid,"session":session})
}

fn properties(title: &str, state: &str, fields: &[(&str, String)]) -> Value {
    let search = fields
        .iter()
        .map(|(key, value)| format!("{key}: {value}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut item = row(title, state, search, None, None);
    item["fields"] = json!(fields);
    item
}

fn inventory(data: &Data, scan: &desktop::Inventory) -> Vec<Value> {
    let mut rows = Vec::new();
    for (kind, name, text) in &scan.facts {
        let group = match kind {
            4 => "Battery",
            5 => "Processor",
            6 => "Memory",
            7 => "Graphics",
            9 => "Network",
            _ => "Hardware",
        };
        rows.push(row(name, group, text.clone(), None, None));
    }
    for m in &scan.modules {
        rows.push(properties(
            &m.slot,
            "Memory",
            &[
                ("Capacity", monitor::bytes(m.capacity as f32)),
                ("Type", m.kind.clone()),
                ("Speed", m.speed.clone()),
                ("Manufacturer", m.manufacturer.clone()),
                ("Part number", m.part.clone()),
            ],
        ));
    }
    for p in &scan.page_files {
        rows.push(properties(
            &p.name,
            "Page file",
            &[
                ("In use", format!("{} MiB", p.used)),
                ("Peak", format!("{} MiB", p.peak)),
                ("Capacity", format!("{} MiB", p.capacity)),
            ],
        ));
    }
    for d in &scan.displays {
        rows.push(properties(
            &d.name,
            "Display",
            &[
                ("Display mode", d.mode.clone()),
                ("Refresh rate", d.refresh.clone()),
                ("Driver", d.driver.clone()),
                ("Driver date", d.date.clone()),
            ],
        ));
    }
    for (key, details) in &data.gpu_details {
        rows.push(properties(
            key,
            "DirectX",
            &details
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone()))
                .collect::<Vec<_>>(),
        ));
    }
    for n in &scan.adapters {
        rows.push(properties(
            &n.name,
            "Network",
            &[
                ("Description", n.description.clone()),
                ("Status", n.status.clone()),
                ("Link", n.link.clone()),
            ],
        ));
    }
    for d in data.devices.values() {
        let capacity = |v| monitor::bytes(v as f32);
        let reported = |v| {
            if v == 0 {
                "N/A".to_owned()
            } else {
                capacity(v)
            }
        };
        let mut entry = properties(
            &format!("Disk {}   {}", d.number, d.model),
            "Storage",
            &[
                ("Capacity", reported(d.size)),
                ("Bus", d.bus.clone()),
                ("Media", d.media.clone()),
                ("Partition style", d.style.clone()),
                ("Health", d.health.clone()),
                ("State", d.state.clone()),
                ("Roles", d.roles.clone()),
                ("Firmware", d.firmware.clone()),
                ("Sectors", d.sectors.clone()),
                ("Reliability", d.reliability.clone()),
            ],
        );
        let mut partitions = Vec::new();
        let mut body = entry["body"].as_str().unwrap_or_default().to_owned();
        for p in &d.layout {
            let title = format!("Partition {}   {}", p.number, p.letter);
            let item = properties(
                title.trim(),
                "Partition",
                &[
                    ("Type", p.kind.clone()),
                    ("Filesystem", p.filesystem.clone()),
                    ("Size", capacity(p.size)),
                    ("Offset", capacity(p.offset)),
                    ("Formatted", reported(p.formatted)),
                    (
                        "Free",
                        if p.formatted == 0 {
                            "N/A".into()
                        } else {
                            capacity(p.free)
                        },
                    ),
                ],
            );
            body.push_str(&format!(
                "\n{title}\n{}",
                item["body"].as_str().unwrap_or_default()
            ));
            partitions.push(item);
        }
        entry["body"] = Value::String(body);
        entry["partitions"] = Value::Array(partitions);
        entry["disk"] = json!(d.number);
        entry["letters"] = json!(
            d.layout
                .iter()
                .map(|p| &p.letter)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        );
        rows.push(entry);
    }
    rows
}

#[derive(Default)]
pub struct Scan {
    inventory: Option<Shared>,
    startup: Option<Shared>,
}

impl Scan {
    pub fn run(&mut self, request: &Value, tasks: &[Task]) -> Result<Value> {
        let section = request["section"]
            .as_str()
            .context("Choose a Windows category")?;
        let rows: Vec<_> = match section {
            "users" => system::list_sessions()
                .into_iter()
                .map(|s| {
                    let session = tasks
                        .iter()
                        .filter(|t| t.session == Some(s.id))
                        .collect::<Vec<_>>();
                    let cpu: f32 = session.iter().map(|t| t.cpu).sum();
                    let memory: f32 = session.iter().map(|t| t.ram).sum();
                    let io: Option<f32> = session
                        .iter()
                        .map(|t| t.stats.read.zip(t.stats.write).map(|_| t.io))
                        .sum();
                    let mut user = properties(
                        &s.name,
                        s.state,
                        &[
                            ("Session", s.id.to_string()),
                            ("Processes", session.len().to_string()),
                            ("CPU", format!("{cpu:.1}%")),
                            ("Combined working sets", monitor::bytes(memory)),
                            ("I/O", io.map_or_else(|| "N/A".into(), monitor::rate)),
                        ],
                    );
                    user["session"] = json!(s.id);
                    user
                })
                .collect(),
            "services" => system::list_services()?
                .iter()
                .map(|s| {
                    let pid = (s.pid != 0).then_some(s.pid);
                    let host = tasks.iter().find(|t| t.pid == s.pid);
                    let name = host.map_or("Unavailable", |t| &t.name);
                    let mut service = properties(
                        &s.display,
                        s.state,
                        &[
                            ("Service", s.name.clone()),
                            (
                                "Host process",
                                pid.map_or("No current host", |_| name).into(),
                            ),
                            ("PID", pid.map_or_else(|| "N/A".into(), |id| id.to_string())),
                        ],
                    );
                    service["pid"] = json!(pid);
                    service["service"] = json!(s.name);
                    service["started"] = json!(host.map(|t| t.started));
                    service
                })
                .collect(),
            "startup" | "inventory" => {
                let pending = if section == "startup" {
                    &mut self.startup
                } else {
                    &mut self.inventory
                };
                if request["start"] == true && pending.is_none() {
                    let shared = Shared::default();
                    if section == "startup" {
                        desktop::startup(shared.clone());
                    } else {
                        desktop::inventory(shared.clone());
                    }
                    *pending = Some(shared);
                }
                let shared = pending.as_ref().context("Start the scan first")?;
                let data = shared
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Windows provider stopped"))?;
                if data.scanning_startup || (section == "inventory" && data.inventory.is_none()) {
                    return Ok(json!({"pending":true}));
                }
                let result = if let Some(scan) = &data.inventory {
                    inventory(&data, scan)
                } else {
                    let mut result = Vec::new();
                    if let Some(ms) = data.firmware_ms {
                        let mut firmware = row(
                            "Firmware startup",
                            "BIOS",
                            format!("POST took {ms} ms"),
                            None,
                            None,
                        );
                        firmware["firmware_ms"] = json!(ms);
                        result.push(firmware);
                    }
                    for item in &data.startup {
                        let delay = item.delay(&data.impact);
                        let mut entry = properties(
                            &item.name,
                            item.status(),
                            &[
                                ("Source", item.source.clone()),
                                ("Executable", item.image.clone()),
                                ("Publisher", item.company.clone()),
                                (
                                    "Latest matching delay",
                                    delay.unwrap_or("No matching delay").into(),
                                ),
                            ],
                        );
                        entry["image"] = json!(item.image);
                        entry["source"] = json!(item.source);
                        entry["delay"] = json!(delay);
                        result.push(entry);
                    }

                    for (name, time) in &data.impact {
                        result.push(row(name, "Event 101", time.clone(), None, None));
                    }
                    result
                };
                drop(data);
                *pending = None;
                result
            }
            _ => bail!("Unknown Windows category"),
        };
        Ok(json!({"pending":false,"rows":rows}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_keeps_partition_details_searchable_without_guessing_free_space() {
        let mut data = Data::default();
        data.devices.insert(
            2,
            monitor::Device {
                number: 2,
                model: "Drive".into(),
                size: 1 << 30,
                bus: "USB".into(),
                media: "SSD".into(),
                health: String::new(),
                state: String::new(),
                style: "GPT".into(),
                roles: String::new(),
                sectors: String::new(),
                reliability: String::new(),
                firmware: String::new(),
                layout: vec![monitor::Partition {
                    number: 1,
                    letter: String::new(),
                    kind: "Recovery".into(),
                    size: 1 << 20,
                    offset: 0,
                    filesystem: String::new(),
                    formatted: 0,
                    free: 0,
                }],
            },
        );
        let rows = inventory(&data, &desktop::Inventory::default());
        assert!(rows[0]["body"].as_str().unwrap().contains("Recovery"));
        assert!(
            rows[0]["partitions"][0]["fields"]
                .as_array()
                .unwrap()
                .contains(&json!(["Free", "N/A"]))
        );
    }

    #[test]
    fn parent_and_child_links_reject_reused_or_unknown_lifetimes() {
        let task = |pid, started, parent| Task {
            pid,
            started,
            parent,
            ..Task::default()
        };
        let row = task(10, 200, Some(2));
        let tasks = [
            task(2, 201, None),
            task(11, 0, Some(10)),
            task(12, 199, Some(10)),
            task(13, 205, Some(10)),
        ];
        let links = relatives(&tasks, &row);
        assert!(links["parent"].is_null());
        assert_eq!(links["children"].as_array().unwrap().len(), 1);
        assert_eq!(links["children"][0]["pid"], 13);
    }

    #[test]
    fn watching_a_process_preserves_gaps_and_stops_on_pid_reuse() {
        let mut data = Data::default();
        let watched = json!({"name":"Demo","pid":18,"started":2});
        let frame = |started| monitor::Frame {
            tasks: vec![Task {
                name: "Demo".into(),
                pid: 18,
                started,
                cpu: 7.,
                ..Task::default()
            }],
            ..monitor::Frame::default()
        };
        monitor::observe(&mut data, frame(1));
        monitor::observe(&mut data, frame(2));
        assert_eq!(
            watch(&data, &watched).unwrap()["trend"],
            json!([null, [7., 0., null, null]])
        );
        monitor::observe(&mut data, frame(3));
        assert!(watch(&data, &watched).is_none());
    }

    #[test]
    fn groups_sum_measured_io_but_preserve_incomplete_readings() {
        let mut tasks = ["Demo", "DEMO"].map(|name| Task {
            name: name.into(),
            ..Task::default()
        });
        let sample = |tasks: &[Task]| process(&monitor::group(tasks)[0], &Data::default(), None);
        tasks[0].stats.read = Some(0.);
        tasks[0].stats.write = Some(0.);
        assert_eq!(sample(&tasks)["count"], 2);
        assert!(sample(&tasks)["io"].is_null());
        tasks[1].stats.read = Some(0.);
        tasks[1].stats.write = Some(0.);
        assert_eq!(sample(&tasks)["io"], 0.);
        tasks[1].io = 50.;
        tasks[1].stats.write = Some(50.);
        assert_eq!(sample(&tasks)["io"], 50.);
    }

    #[test]
    fn volume_usage_distinguishes_no_data_from_zero_use_and_requires_opt_in() {
        assert!(volumes(&json!({})).is_err());
        let used =
            |size, free| volume('Z', String::new(), String::new(), size, free)["used"].clone();
        assert_eq!(used(100, 100), 0.);
        assert_eq!(used(100, 25), 75.);
        assert!(used(0, 0).is_null());
        assert!(used(100, 101).is_null());
    }

    #[test]
    fn counter_only_gpu_is_visible_without_inventing_capacity_or_temperature() {
        let mut counters = counters::Reading::default();
        counters
            .graphics_memory
            .insert("card".into(), [Some(1024.), None, None]);
        counters
            .engines
            .insert("card_phys_0_eng_0_engtype_3D".into(), 30.);
        let boards = graphics(&[], &counters, &HashMap::new());
        assert_eq!(boards.as_array().unwrap().len(), 1);
        assert_eq!(boards[0]["memory"][0], 1024.);
        assert!(boards[0]["temperature"].is_null() && boards[0]["capacity"].is_null());
        let known = gpu::Board {
            key: "known".into(),
            ..Default::default()
        };
        let mixed = graphics(&[known], &counters, &HashMap::new());
        assert_eq!(mixed[0]["key"], "known");
        assert_eq!(mixed[1]["key"], "card");
    }
}
