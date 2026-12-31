use rusty_pulse_engine::{
    counters::Reading, gpu::Board, history::Snapshot, monitor::CoreSample, network::Adapter, power,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

type Series = BTreeMap<String, Vec<Option<f32>>>;

#[derive(Default)]
pub struct Traces {
    last: Option<i64>,
    cores: VecDeque<CoreSample>,
    frames: VecDeque<Series>,
}

impl Traces {
    pub fn observe(
        &mut self,
        sample: &Snapshot,
        c: &Reading,
        cores: &[f32],
        boards: &[Board],
        adapters: &[Adapter],
    ) {
        if self
            .last
            .is_some_and(|last| !(1..=5).contains(&(sample.at - last)))
        {
            self.frames.clear();
            self.cores.clear();
        }
        self.last = Some(sample.at);
        if self
            .cores
            .back()
            .is_some_and(|frame| frame.len() != cores.len())
        {
            self.cores.clear();
        }
        let modes = cores.len() <= 64 && c.cpu_modes.len() == cores.len();
        self.cores.push_back(
            cores
                .iter()
                .enumerate()
                .map(|(i, &total)| {
                    let [user, kernel] = c
                        .cpu_modes
                        .get(&i)
                        .copied()
                        .filter(|_| modes)
                        .unwrap_or_default();
                    [Some(total), user, kernel]
                })
                .collect(),
        );
        if self.cores.len() > 60 {
            self.cores.pop_front();
        }
        let mut frame = Series::new();
        frame.insert(
            "cpu".into(),
            vec![Some(sample.cpu), c.user_time, c.kernel_time],
        );
        frame.insert(
            "memory".into(),
            vec![
                Some(sample.memory),
                c.commit_load,
                c.compressed,
                c.pages,
                c.pages_out,
            ],
        );
        frame.insert("storage".into(), vec![sample.disk, c.read, c.write, c.busy]);
        frame.insert("network".into(), vec![sample.rx, sample.tx]);
        frame.insert(
            "power".into(),
            vec![power::subtotal(&sample.meters), sample.watts],
        );
        for (key, values) in &c.drives {
            frame.insert(format!("disk:{key}"), values.to_vec());
        }
        for (key, values) in &c.graphics_memory {
            frame.insert(format!("graphics:{key}"), values.to_vec());
        }
        for board in boards {
            frame.insert(
                format!("gpu:{}", board.key),
                vec![
                    board.temperature,
                    board.clock.map(|mhz| mhz as f32),
                    board.memory_clock.map(|mhz| mhz as f32),
                ],
            );
        }
        for (id, usage) in &c.engines {
            frame.insert(format!("engine:{id}"), vec![Some(*usage)]);
        }
        for adapter in adapters {
            frame.insert(format!("interface:{}", adapter.id), adapter.rate.to_vec());
        }
        self.frames.push_back(frame);
        if self.frames.len() > 60 {
            self.frames.pop_front();
        }
    }

    pub fn graphs(&self) -> Value {
        let Some(current) = self.frames.back() else {
            return json!({});
        };
        current
            .keys()
            .map(|key| {
                (
                    key.clone(),
                    Value::Array(self.frames.iter().map(|f| json!(f.get(key))).collect()),
                )
            })
            .collect()
    }

    pub fn processors(&self, ids: &[usize]) -> Value {
        let samples = self
            .cores
            .iter()
            .map(|frame| {
                [0, 1, 2].map(|i| {
                    if ids.is_empty() {
                        return None;
                    }
                    let sum = ids
                        .iter()
                        .map(|&id| frame.get(id)?[i])
                        .sum::<Option<f32>>()?;
                    Some(sum / ids.len() as f32)
                })
            })
            .collect::<Vec<_>>();
        json!({"ids":ids, "samples":samples})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_means_require_all_siblings_and_devices_track_identity_across_samples() {
        let mut traces = Traces::default();
        let mut counters = Reading::default();
        counters.cpu_modes.insert(0, [Some(8.), None]);
        counters.cpu_modes.insert(1, [Some(12.), Some(2.)]);
        for (at, id) in [(10, 7), (12, 8), (14, 7)] {
            traces.observe(
                &Snapshot {
                    at,
                    ..Default::default()
                },
                &counters,
                &[12., 16.],
                &[],
                &[Adapter {
                    id,
                    rate: [Some(at as f32), None],
                    ..Default::default()
                }],
            );
        }
        let cpu = traces.processors(&[0, 1]);
        assert_eq!(cpu["samples"][2], json!([14., 10., null]));
        assert_eq!(
            traces.graphs()["interface:7"],
            json!([[10., null], null, [14., null]])
        );
        traces.observe(
            &Snapshot {
                at: 21,
                ..Default::default()
            },
            &counters,
            &[3., 6.],
            &[],
            &[],
        );
        assert_eq!(
            traces.processors(&[0])["samples"].as_array().unwrap().len(),
            1
        );
        assert!(traces.graphs().get("interface:7").is_none());
    }
}
