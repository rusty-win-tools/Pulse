//! Reuse the Windows providers as a library, without starting the GPUI workers
//! or loading/saving classic Pulse history.
#[path = r"..\..\..\src"]
mod classic {
    pub mod allowance;
    pub mod awake;
    pub mod calls;
    pub mod counters;
    pub mod desktop;
    pub mod gpu;
    pub mod history;
    pub mod network;
    pub mod power;
}
pub use classic::*;

// Only expose the in-memory hourly buckets, never the classic profile paths.
pub mod activity {
    pub type Hours = BTreeMap<i64, Bucket>;

    impl Activity {
        pub fn hours(&self) -> &Hours {
            &self.hourly
        }
        pub fn from_hours(hourly: Hours) -> Self {
            Self {
                hourly,
                ..Self::default()
            }
        }
    }
    include!(r"..\..\..\src\activity.rs");
}

pub mod monitor {
    pub fn memory(system: &System) -> Vec<(String, String)> {
        memory_stats(system)
    }

    pub fn group(tasks: &[Task]) -> Vec<Task> {
        let mut apps = group_apps(tasks);
        let mut rates = std::collections::HashMap::new();
        for task in tasks {
            let entry = rates
                .entry(task.name.to_lowercase())
                .or_insert(Some((0., 0.)));
            *entry = entry
                .zip(task.stats.read.zip(task.stats.write))
                .map(|((read, write), (r, w))| (read + r, write + w));
        }
        // Never display a partial group total as a measured zero.
        for app in &mut apps {
            if let Some((read, write)) = rates.remove(&app.name.to_lowercase()).flatten() {
                app.stats.read = Some(read);
                app.stats.write = Some(write);
            }
        }
        apps
    }

    pub fn observe(data: &mut Data, frame: Frame) {
        data.calls.record(&frame);
        data.record_tasks(
            frame
                .tasks
                .iter()
                .map(|t| {
                    (
                        (t.pid, t.started),
                        [
                            Some(t.cpu),
                            Some(t.ram),
                            (t.stats.read.is_some() && t.stats.write.is_some()).then_some(t.io),
                            t.gpu,
                        ],
                    )
                })
                .collect(),
        );
        data.frame = Arc::new(frame);
    }
    include!(r"..\..\..\src\monitor.rs");
}

pub mod system {
    pub fn list_services() -> std::io::Result<Vec<Service>> {
        services()
    }
    pub fn list_sessions() -> Vec<Session> {
        sessions()
    }
    include!(r"..\..\..\src\system.rs");
}
