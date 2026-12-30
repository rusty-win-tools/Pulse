use crate::{monitor::Frame, network::Link};
use std::collections::{HashMap, VecDeque};

const SECONDS: i64 = 15 * 60;
const MAX_INTERVAL: i64 = 5;

#[derive(Clone, Copy)]
pub struct Point {
    pub at: i64,
    pub link: Link,
    pub cpu: Option<f32>,
    pub memory: Option<f32>,
}

impl Point {
    pub fn pressure(self) -> Option<&'static str> {
        match (
            self.cpu.is_some_and(|v| v >= 85.),
            self.memory.is_some_and(|v| v >= 90.),
        ) {
            (true, true) => Some("CPU + memory"),
            (true, false) => Some("CPU"),
            (false, true) => Some("Memory"),
            _ => None,
        }
    }

    pub fn drop_from(self, previous: Self) -> Option<u8> {
        if !(1..=MAX_INTERVAL).contains(&self.at.saturating_sub(previous.at)) {
            return None;
        }
        let before = previous.link.percent()?;
        match self.link {
            Link::Signal(now) if before.saturating_sub(now) >= 15 => Some(before),
            Link::Disconnected => Some(before),
            _ => None,
        }
    }
}

// Never persist link measurements or interface identifiers in the 24-hour history.
#[derive(Default)]
pub struct History(HashMap<u64, VecDeque<Point>>);

impl History {
    pub fn record(&mut self, frame: &Frame) {
        self.0
            .retain(|id, _| frame.adapters.iter().any(|a| a.id == *id));
        let sample = &frame.sample;
        for adapter in &frame.adapters {
            let Some(wifi) = &adapter.wireless else {
                continue;
            };
            if wifi.link.percent().is_none() && !self.0.contains_key(&adapter.id) {
                continue;
            }
            let points = self.0.entry(adapter.id).or_default();
            if points.back().is_some_and(|p| p.at >= sample.at) {
                points.clear();
            }
            while points.front().is_some_and(|p| p.at < sample.at - SECONDS) || points.len() >= 450
            {
                points.pop_front();
            }
            points.push_back(Point {
                at: sample.at,
                link: wifi.link,
                cpu: (!frame.cores.is_empty()).then_some(sample.cpu),
                memory: (frame.physical_bytes != 0).then_some(sample.memory),
            });
        }
    }

    pub fn recent(&self, id: u64, minutes: i64) -> Vec<Point> {
        let Some(points) = self.0.get(&id) else {
            return Vec::new();
        };
        let Some(last) = points.back() else {
            return Vec::new();
        };
        let from = last.at - minutes * 60;
        let mut visible = Vec::<Point>::new();
        for &p in points.iter().filter(|p| p.at >= from) {
            // Break all three traces after a sampling gap. Never compare across a pause.
            if visible
                .last()
                .is_some_and(|prev| p.at - prev.at > MAX_INTERVAL)
            {
                visible.push(Point {
                    at: p.at - 1,
                    link: Link::Unavailable,
                    cpu: None,
                    memory: None,
                });
            }
            visible.push(p);
        }
        visible
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history::Snapshot,
        network::{Adapter, Wireless},
    };

    fn frame(at: i64, link: Link) -> Frame {
        let wifi = |id, link| Adapter {
            id,
            wireless: Some(Wireless {
                link,
                detail: String::new(),
            }),
            ..Default::default()
        };
        Frame {
            adapters: vec![wifi(1, link), wifi(2, Link::Signal(70))],
            physical_bytes: 1024,
            cores: vec![10.],
            sample: Snapshot {
                at,
                cpu: if at == 4 { 85. } else { 2. },
                memory: if at == 4 { 92. } else { 60. },
                ..Default::default()
            }
            .into(),
            ..Default::default()
        }
    }

    #[test]
    fn drops_and_load_are_from_one_adapter_and_the_same_sample() {
        let mut history = History::default();
        for (at, value) in [(0, 94), (2, 85), (4, 70), (6, 50)] {
            history.record(&frame(at, Link::Signal(value)));
        }
        let overlaps = |id| {
            history
                .recent(id, 2)
                .windows(2)
                .filter_map(|p| Some((p[1].at, p[1].drop_from(p[0])?, p[1].pressure())))
                .collect::<Vec<_>>()
        };
        assert_eq!(overlaps(1), [(4, 85, Some("CPU + memory")), (6, 70, None)]);
        assert!(overlaps(2).is_empty());
    }

    #[test]
    fn unknowns_and_pauses_are_gaps_not_drops_but_disconnection_is_explicit() {
        let mut history = History::default();
        for (at, link) in [
            (0, Link::Signal(95)),
            (2, Link::Unavailable),
            (4, Link::Signal(55)),
            (20, Link::Signal(30)),
            (22, Link::Disconnected),
            (24, Link::Disconnected),
        ] {
            history.record(&frame(at, link));
        }
        let points = history.recent(1, 15);
        let events = points
            .windows(2)
            .filter_map(|p| p[1].drop_from(p[0]))
            .collect::<Vec<_>>();
        assert_eq!(events, [30]);
        assert!(points.iter().any(|p| p.cpu.is_none() && p.memory.is_none()));
        history.record(&frame(1000, Link::Signal(70)));
        assert_eq!(history.recent(1, 15).len(), 1);
    }
}
