use chrono::Local;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::Arc,
};

pub const INTERVAL: i64 = 10;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub at: i64,
    pub cpu: f32,
    pub memory: f32,
    pub gpu: Option<f32>,
    pub disk: Option<f32>,
    #[serde(default)]
    pub busiest_disk: Option<String>,
    #[serde(default)]
    pub disk_average: Option<f32>,
    pub rx: Option<f32>,
    pub tx: Option<f32>,
    pub watts: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meters: crate::power::Readings,
    pub commit_load: Option<f32>,
    pub compressed: Option<f32>,
    pub kernel: Option<f32>,
    pub gpu_temperature: Option<f32>,
    pub gpu_dedicated: Option<f32>,
    pub disk_read: Option<f32>,
    pub disk_write: Option<f32>,
    pub top: Vec<(String, String)>,
}

pub fn directory() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("LocalAppData unavailable")).join("Pulse")
}

pub fn load() -> VecDeque<Arc<Snapshot>> {
    let now = Local::now().timestamp();
    fs::read_to_string(directory().join("history.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Snapshot>(line).ok())
        .filter(|s| (now - 86400..=now).contains(&s.at))
        .map(Arc::new)
        .collect()
}

pub fn append(samples: &mut VecDeque<Arc<Snapshot>>, sample: Arc<Snapshot>) {
    while samples.front().is_some_and(|s| s.at <= sample.at - 86400) {
        samples.pop_front();
    }
    while samples.back().is_some_and(|s| s.at >= sample.at) {
        samples.pop_back();
    }
    samples.push_back(sample);
}

pub fn store(samples: &VecDeque<Arc<Snapshot>>, compact: bool) -> io::Result<()> {
    let dir = directory();
    fs::create_dir_all(&dir)?;
    let dest = dir.join("history.jsonl");
    if compact {
        let tmp = dir.join("history.tmp");
        let mut file = io::BufWriter::new(fs::File::create(&tmp)?);
        for s in samples {
            serde_json::to_writer(&mut file, s.as_ref())?;
            writeln!(file)?;
        }
        file.flush()?;
        drop(file);
        fs::rename(tmp, dest)
    } else if let Some(last) = samples.back() {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dest)?;
        writeln!(file, "{}", serde_json::to_string(last.as_ref())?)
    } else {
        Ok(())
    }
}

pub fn diagnosis(s: &Snapshot) -> (&'static str, String) {
    let lead = |i| {
        s.top
            .get(i)
            .map(|(n, v): &(String, String)| format!("{n} ({v})"))
            .unwrap_or_else(|| "unattributed activity".into())
    };
    if s.memory >= 90. {
        return (
            "Memory pressure",
            format!(
                "Largest working set: {}. Close unused applications or browser tabs before starting more work.",
                lead(1)
            ),
        );
    }
    if s.cpu >= 85. {
        return (
            "High CPU demand",
            format!(
                "Top CPU user: {}. Pause intensive work or wait for background tasks to finish.",
                lead(0)
            ),
        );
    }
    if s.disk.unwrap_or_default() >= 90. {
        return (
            "Storage is busy",
            format!(
                "{}     Leading process I/O: {}. Check for active downloads, backups or updates.",
                s.busiest_disk.as_deref().unwrap_or("Disk activity"),
                lead(2)
            ),
        );
    }
    if s.gpu.unwrap_or_default() >= 90. {
        return (
            "GPU is busy",
            format!(
                "Leading GPU user: {}. Reduce graphics settings or pause rendering work.",
                lead(3)
            ),
        );
    }
    (
        "No obvious bottleneck",
        "No high CPU, memory, disk or GPU load detected in the available readings.".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_handles_expiration_duplicates_and_a_clock_rollback() {
        let mut history = VecDeque::new();
        for at in [0, 10, 20, 86400, 86410, 86410, 86405] {
            append(
                &mut history,
                Arc::new(Snapshot {
                    at,
                    ..Default::default()
                }),
            );
        }
        assert_eq!(
            history.iter().map(|s| s.at).collect::<Vec<_>>(),
            [20, 86400, 86405]
        );
    }
    #[test]
    fn older_records_without_meters_still_load() {
        let old = serde_json::to_string(&Snapshot::default()).unwrap();
        assert!(!old.contains("\"meters\""));
        let mut restored: Snapshot = serde_json::from_str(&old).unwrap();
        restored
            .meters
            .push((crate::power::Sensor::Package(0), Some(50.)));
        let saved = serde_json::to_string(&restored).unwrap();
        assert_eq!(
            serde_json::from_str::<Snapshot>(&saved).unwrap().meters,
            restored.meters
        );
    }
    #[test]
    fn missing_counters_are_not_pressure() {
        let s = Snapshot::default();
        assert_eq!(diagnosis(&s).0, "No obvious bottleneck");
        assert_eq!(
            serde_json::from_str::<Snapshot>(&serde_json::to_string(&s).unwrap())
                .unwrap()
                .gpu,
            None
        );
    }
    #[test]
    fn prioritizes_memory_and_names_consumer() {
        let mut s = Snapshot {
            memory: 94.,
            cpu: 95.,
            ..Default::default()
        };
        s.top = vec![
            ("render".into(), "60%".into()),
            ("editor".into(), "8 GB".into()),
        ];
        assert!(diagnosis(&s).1.contains("editor"));
        s.memory = 30.;
        assert!(diagnosis(&s).1.contains("render"));
    }
}
