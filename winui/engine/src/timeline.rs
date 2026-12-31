use rusty_pulse_engine::history::{INTERVAL, Snapshot};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default, serde::Serialize)]
pub struct Peaks([Option<(i64, f32)>; 4]);

impl Peaks {
    pub fn observe(&mut self, sample: &Snapshot) -> [Option<f32>; 4] {
        let values = [
            Some(sample.cpu),
            Some(sample.memory),
            sample.disk,
            sample.gpu,
        ];
        for (peak, value) in self.0.iter_mut().zip(values) {
            if let Some(n) = value
                && peak.is_none_or(|(at, high)| n > high || (n == high && sample.at > at))
            {
                *peak = Some((sample.at, n));
            }
        }
        values
    }
}

pub struct Timeline {
    pub graph: Value,
    pub gaps: BTreeMap<i64, i64>,
}

impl Timeline {
    pub fn new(samples: &[&Arc<Snapshot>], until: i64, columns: usize) -> Self {
        let oldest = samples.last().map_or(until, |s| s.at);
        let span = (until - oldest).max(0) as usize;
        let width = span.div_ceil(columns.max(1)).max(INTERVAL as usize);
        let last = span / width;
        let mut gaps = BTreeMap::new();
        let mut peaks = Peaks::default();
        let mut lines = vec![[None; 4]; last + 1];
        let mut next = None;
        for sample in samples {
            if let Some(end) = next
                && end - sample.at >= INTERVAL * 2
            {
                gaps.insert(sample.at, end);
            }
            next = Some(sample.at);
            // Bucket by elapsed time, preserving spikes and breaking traces over gaps.
            let column = last.saturating_sub((until - sample.at).max(0) as usize / width);
            for (i, value) in peaks.observe(sample).into_iter().enumerate() {
                let Some(value) = value else { continue };
                let point = &mut lines[column][i];
                *point = Some(point.map_or(value, |n| f32::max(n, value)));
            }
        }
        Self {
            graph: json!({"until":until, "oldest":oldest, "lines":lines, "peaks":peaks, "gaps":gaps.len()}),
            gaps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_remain_empty_and_downsampling_keeps_the_latest_peak() {
        let samples = [(60, 3.), (50, 91.), (40, 91.), (10, 10.)].map(|(at, cpu)| {
            Arc::new(Snapshot {
                at,
                cpu,
                ..Default::default()
            })
        });
        let samples = samples.iter().collect::<Vec<_>>();
        let full = Timeline::new(&samples, 60, 100);
        assert_eq!(full.gaps[&10], 40);
        assert!(full.graph["lines"][1][0].is_null());
        assert!(full.graph["peaks"][3].is_null());
        let narrow = Timeline::new(&samples, 60, 1);
        assert_eq!(narrow.graph["peaks"][0], json!([50, 91.]));
        assert_eq!(narrow.graph["lines"][1][0], 91.);
    }
}
