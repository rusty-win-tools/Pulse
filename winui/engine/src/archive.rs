use anyhow::{Context, Result, ensure};
use rusty_pulse_engine::{
    activity::{Activity, Hours},
    history::{self, Snapshot},
};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

const ENABLED: &str = "remember-v1";
const SAMPLES: &str = "readings-v1.jsonl";
const APPS: &str = "applications-v1.json";
const MAX_SIZE: u64 = 32 * 1024 * 1024;

#[derive(Default)]
pub struct Archive {
    directory: Option<PathBuf>,
    lock: Option<File>,
    compact_at: i64,
    pub issue: Option<String>,
}

fn replace(path: &Path, write: impl FnOnce(&mut BufWriter<&File>) -> Result<()>) -> Result<()> {
    let pending = tempfile::NamedTempFile::new_in(path.parent().context("Missing profile")?)?;
    {
        let mut output = BufWriter::new(pending.as_file());
        write(&mut output)?;
        output.flush()?;
    }
    ensure!(
        pending.as_file().metadata()?.len() <= MAX_SIZE,
        "Pulse history exceeds 32 MiB"
    );
    pending.persist(path)?;
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    if path.try_exists()? {
        File::open(path)?
            .take(MAX_SIZE + 1)
            .read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 <= MAX_SIZE,
            "Pulse history exceeds 32 MiB"
        );
    }
    Ok(data)
}

fn acquire(dir: &Path) -> Result<File> {
    let guard = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("history.lock"))?;
    guard
        .try_lock()
        .context("Close other Pulse preview windows before changing history")?;
    Ok(guard)
}

impl Archive {
    pub fn enabled(&self) -> bool {
        self.lock.is_some()
    }

    pub fn restore(
        &mut self,
        dir: PathBuf,
        now: i64,
        history: &mut VecDeque<Arc<Snapshot>>,
        activity: &mut Activity,
    ) -> Result<()> {
        if self.directory.is_some() {
            return Ok(());
        }
        self.directory = Some(dir.clone());
        if !dir.join(ENABLED).try_exists()? {
            return Ok(());
        }
        let guard = acquire(&dir)?;
        if !dir.join(ENABLED).try_exists()? {
            return Ok(());
        }
        let mut loaded = VecDeque::new();
        let records = read(&dir.join(SAMPLES))?;
        for line in records
            .split(|&b| b == b'\n')
            .filter(|line| !line.is_empty())
        {
            // A partially appended final line must not invalidate earlier readings.
            if let Ok(sample) = serde_json::from_slice::<Snapshot>(line)
                && (now - 86_399..=now).contains(&sample.at)
                && sample.top.len() <= 4
            {
                history::append(&mut loaded, Arc::new(sample));
            }
        }
        let apps = read(&dir.join(APPS))?;
        let mut hours: Hours = if apps.is_empty() {
            Hours::new()
        } else {
            serde_json::from_slice(&apps)?
        };
        let hour = now / 3600;
        hours.retain(|k, bucket| {
            bucket.retain(|_, usage| usage.seen <= now && usage.seen / 3600 == *k);
            (hour - 23..=hour).contains(k)
        });
        *history = loaded;
        *activity = Activity::from_hours(hours);
        self.lock = Some(guard);
        Ok(())
    }

    pub fn configure(
        &mut self,
        dir: &Path,
        enabled: bool,
        history: &VecDeque<Arc<Snapshot>>,
        activity: &Activity,
    ) -> Result<()> {
        if enabled {
            ensure!(
                !self.enabled() && self.issue.is_none(),
                "Clear the previous history or restart Pulse first"
            );
            let guard = acquire(dir)?;
            ensure!(
                !dir.join(ENABLED).try_exists()?,
                "Pulse history changed; reopen the preview"
            );
            self.rewrite(dir, history, activity)?;
            File::create_new(dir.join(ENABLED))?;
            self.directory = Some(dir.to_owned());
            self.lock = Some(guard);
        } else {
            let _guard = if self.enabled() {
                None
            } else {
                Some(acquire(dir)?)
            };
            for name in [ENABLED, SAMPLES, APPS] {
                let file = dir.join(name);
                if file.try_exists()? {
                    fs::remove_file(file)?;
                }
                if name == ENABLED {
                    self.directory = Some(dir.to_owned());
                }
            }
            self.lock = None;
        }
        self.issue = None;
        Ok(())
    }

    fn rewrite(
        &mut self,
        dir: &Path,
        history: &VecDeque<Arc<Snapshot>>,
        activity: &Activity,
    ) -> Result<()> {
        self.compact_at = 0;
        replace(&dir.join(APPS), |out| {
            Ok(serde_json::to_writer(out, activity.hours())?)
        })?;
        replace(&dir.join(SAMPLES), |out| {
            for sample in history {
                serde_json::to_writer(&mut *out, sample)?;
                writeln!(out)?;
            }
            Ok(())
        })?;
        self.compact_at = history.back().map_or(0, |s| s.at + 300);
        Ok(())
    }

    pub fn record(&mut self, history: &VecDeque<Arc<Snapshot>>, activity: &Activity) {
        if !self.enabled() {
            return;
        }
        self.issue = self.save(history, activity).err().map(|e| {
            self.compact_at = 0;
            format!("History not saved: {e:#}")
        });
    }

    fn save(&mut self, history: &VecDeque<Arc<Snapshot>>, activity: &Activity) -> Result<()> {
        let dir = self.directory.clone().context("Missing history profile")?;
        ensure!(
            dir.join(ENABLED).try_exists()?,
            "Storage preference changed. Turn off history or restart Pulse."
        );
        let sample = history.back().context("Missing latest snapshot")?;
        if sample.at >= self.compact_at || sample.at < self.compact_at - 300 {
            return self.rewrite(&dir, history, activity);
        }
        replace(&dir.join(APPS), |out| {
            Ok(serde_json::to_writer(out, activity.hours())?)
        })?;
        let mut out = OpenOptions::new().append(true).open(dir.join(SAMPLES))?;
        let mut line = serde_json::to_vec(sample)?;
        line.push(b'\n');
        ensure!(
            out.metadata()?.len() + line.len() as u64 <= MAX_SIZE,
            "Pulse history exceeds 32 MiB"
        );
        out.write_all(&line)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_pulse_engine::monitor::Task;

    #[test]
    fn explicit_storage_reloads_only_recent_readings_and_never_writes_when_off() -> Result<()> {
        let fixture = tempfile::tempdir_in(".")?;
        let dir = fixture.path();
        let mut store = Archive::default();
        let mut samples = VecDeque::new();
        let mut apps = Activity::default();
        store.restore(dir.into(), 1, &mut samples, &mut apps)?;
        let t = [Task {
            name: "Demo".into(),
            ..Default::default()
        }];
        apps.record(1, &t, &t);
        samples.push_back(Arc::new(Snapshot {
            at: 1,
            ..Default::default()
        }));
        store.record(&samples, &apps);
        assert!(fs::read_dir(dir)?.next().is_none());
        store.configure(dir, true, &samples, &apps)?;
        samples.push_back(Arc::new(Snapshot {
            at: 11,
            ..Default::default()
        }));
        store.record(&samples, &apps);
        assert!(acquire(dir).is_err());
        drop(store);
        let mut reopened = Archive::default();
        reopened.restore(dir.into(), 86_401, &mut samples, &mut apps)?;
        assert!(reopened.enabled());
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].at, 11);
        assert!(apps.report().is_empty());
        reopened.configure(dir, false, &samples, &apps)?;
        reopened.record(&samples, &apps);
        for name in [SAMPLES, APPS, ENABLED] {
            assert!(!dir.join(name).exists());
        }
        Ok(())
    }
}
