use crate::monitor::Task;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs, io,
};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub name: String,
    pub cpu_ms: u64,
    pub read: u64,
    pub written: u64,
    pub peak_ram: f32,
    pub peak_gpu: Option<f32>,
    pub peak_cpu: f32,
    pub seen: i64,
}
impl Usage {
    fn merge(&mut self, other: &Self) {
        if self.name.is_empty() {
            self.name = other.name.clone();
        }
        self.cpu_ms = self.cpu_ms.saturating_add(other.cpu_ms);
        self.read = self.read.saturating_add(other.read);
        self.written = self.written.saturating_add(other.written);
        self.observe(other.peak_ram, other.peak_gpu, other.peak_cpu, other.seen);
    }
    fn observe(&mut self, ram: f32, gpu: Option<f32>, cpu: f32, at: i64) {
        self.peak_ram = self.peak_ram.max(ram);
        self.peak_gpu = self.peak_gpu.into_iter().chain(gpu).reduce(f32::max);
        self.peak_cpu = self.peak_cpu.max(cpu);
        self.seen = self.seen.max(at);
    }
}
type Bucket = HashMap<String, Usage>;
#[derive(Default)]
pub struct Activity {
    hourly: BTreeMap<i64, Bucket>,
    completed: Option<Bucket>,
    previous: HashMap<(u32, u64), (u64, u64, u64)>,
}
impl Activity {
    pub fn load() -> Self {
        let path = crate::history::directory().join("activity.json");
        let hourly = fs::read(path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            hourly,
            ..Default::default()
        }
    }
    pub fn save(&self) -> io::Result<()> {
        let dir = crate::history::directory();
        let temp = dir.join("activity.tmp");
        fs::write(&temp, serde_json::to_vec(&self.hourly)?)?;
        fs::rename(temp, dir.join("activity.json"))
    }
    pub fn record(&mut self, at: i64, tasks: &[Task], apps: &[Task]) {
        let hour = at / 3600;
        if self.completed.is_none() || self.hourly.keys().next_back() != Some(&hour) {
            self.hourly.retain(|&k, _| (hour - 23..=hour).contains(&k));
            self.completed = None;
        }
        let bucket = self.hourly.entry(hour).or_default();
        for app in apps {
            bucket
                .entry(app.name.to_lowercase())
                .or_insert_with(|| Usage {
                    name: app.name.clone(),
                    ..Default::default()
                })
                .observe(app.ram, app.gpu, app.cpu, at);
        }
        // Only charge deltas between observed samples of the same process lifetime.
        let mut updated = HashMap::with_capacity(tasks.len());
        for p in tasks {
            let key = (p.pid, p.started);
            if let Some((cpu, read, written)) = self.previous.get(&key)
                && let Some(u) = bucket.get_mut(&p.name.to_lowercase())
            {
                u.cpu_ms = u.cpu_ms.saturating_add(p.cpu_ms.saturating_sub(*cpu));
                u.read = u.read.saturating_add(p.read.saturating_sub(*read));
                u.written = u.written.saturating_add(p.written.saturating_sub(*written));
            }
            updated.insert(key, (p.cpu_ms, p.read, p.written));
        }
        self.previous = updated;
    }
    pub fn report(&mut self) -> Vec<Usage> {
        let Some((&hour, current)) = self.hourly.last_key_value() else {
            return Vec::new();
        };
        // Closed hours do not change between samples. Only merge in the live hour.
        let completed = self.completed.get_or_insert_with(|| {
            let mut total = Bucket::new();
            for (_, bucket) in self.hourly.range(..hour) {
                for (key, usage) in bucket {
                    total.entry(key.clone()).or_default().merge(usage);
                }
            }
            total
        });
        let mut rows = Vec::with_capacity(current.len().max(completed.len()));
        for (key, prior) in completed.iter() {
            let mut usage = prior.clone();
            if let Some(live) = current.get(key) {
                usage.merge(live);
            }
            rows.push(usage);
        }
        rows.extend(
            current
                .iter()
                .filter(|(key, _)| !completed.contains_key(*key))
                .map(|(_, usage)| usage.clone()),
        );
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reused_pid_is_not_billed_for_old_or_preexisting_work() {
        let mut a = Activity::default();
        for (at, started, cpu_ms, read) in
            [(3599, 1, 200, 10), (3601, 1, 260, 70), (3602, 2, 800, 1200)]
        {
            let task = Task {
                pid: 4,
                name: "App".into(),
                started,
                cpu_ms,
                read,
                ..Default::default()
            };
            let slice = std::slice::from_ref(&task);
            a.record(at, slice, slice);
        }
        let rows = a.report();
        assert_eq!((rows[0].cpu_ms, rows[0].read), (60, 60));
        a.record(26 * 3600, &[], &[]);
        assert!(a.report().is_empty());
    }

    #[test]
    fn completed_hours_merge_once_and_expire_with_their_peaks() {
        let mut activity = Activity::default();
        for (at, cpu_ms, gpu) in [
            (0, 0, Some(90.)),
            (120, 20, None),
            (3600, 30, Some(7.)),
            (3700, 45, None),
        ] {
            let task = Task {
                pid: 101,
                started: 1,
                name: "Editor.exe".into(),
                cpu_ms,
                gpu,
                ..Default::default()
            };
            let tasks = std::slice::from_ref(&task);
            activity.record(at, tasks, tasks);
            let rows = activity.report();
            assert_eq!(
                (rows.len(), rows[0].cpu_ms, rows[0].peak_gpu),
                (1, cpu_ms, Some(90.))
            );
        }
        activity.record(24 * 3600, &[], &[]);
        let rows = activity.report();
        assert_eq!((rows[0].cpu_ms, rows[0].peak_gpu), (25, Some(7.)));
        activity.record(25 * 3600, &[], &[]);
        assert!(activity.report().is_empty());
    }
}
