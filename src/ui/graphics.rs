use super::*;
use monitor::{bytes, percent, rate};

fn engine_label(key: &str) -> (u32, String) {
    let Some((number, name)) = key
        .split_once("_eng_")
        .and_then(|(_, s)| s.split_once("_engtype_"))
    else {
        return (u32::MAX, "Other engine".to_owned());
    };
    (number.parse().unwrap_or(u32::MAX), name.to_string())
}

fn memory_label(usage: Option<f32>, capacity: u64) -> String {
    let used = usage.map_or("N/A".into(), bytes);
    if capacity == 0 {
        used
    } else {
        format!("{used} / {}", bytes(capacity as f32))
    }
}

impl Dashboard {
    pub(super) fn graphics(
        &self,
        d: &monitor::Data,
        f: &Frame,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = &f.sensors;
        let mut keys: Vec<_> = f.boards.iter().map(|b| b.key.as_str()).collect();
        if keys.is_empty() {
            keys.extend(c.graphics_memory.keys().map(String::as_str));
            keys.extend(
                c.engines
                    .keys()
                    .filter_map(|k| k.split_once("_phys_").map(|(prefix, _)| prefix)),
            );
            keys.sort_unstable();
            keys.dedup();
        }
        let mut root = t.stack();
        if keys.is_empty() {
            return root.child(t.empty("Windows did not report any GPU counters."));
        }
        let selected = self.gpu.as_deref().filter(|id| keys.contains(id));
        if keys.len() > 1 {
            let mut tabs = t.segmented().child(
                t.segment("all-gpus", "All GPUs", selected.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.gpu = None;
                        this.engine = None;
                        this.to_top();
                        cx.notify()
                    })),
            );
            for (i, &key) in keys.iter().enumerate() {
                let id = key.to_owned();
                tabs = tabs.child(
                    t.segment(("gpu", i), format!("GPU {i}"), selected == Some(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.gpu = Some(id.clone());
                            this.engine = None;
                            this.to_top();
                            cx.notify()
                        })),
                );
            }
            root = root.child(row().child(tabs));
        }
        for (index, key) in keys.into_iter().enumerate() {
            if selected.is_some_and(|v| v != key) {
                continue;
            }
            let board = f.boards.iter().find(|b| b.key == key);
            let usage = c.graphics_memory.get(key).copied().unwrap_or_default();
            let caps = board.map_or([0, 0], |b| [b.dedicated, b.shared]);
            let mut engines: Vec<_> = c
                .engines
                .iter()
                .filter(|(id, _)| {
                    id.split_once("_phys_")
                        .is_some_and(|(prefix, _)| prefix == key)
                })
                .map(|(id, v)| (engine_label(id), id, *v))
                .collect();
            engines.sort_by_key(|((ordinal, _), _, _)| *ordinal);
            let busiest = engines.iter().max_by(|a, b| a.2.total_cmp(&b.2));
            let mut heading = row().flex_wrap().child(title(format!(
                "GPU {index}   /   {}",
                board
                    .map(|b| b.name.as_str())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("Graphics adapter")
            )));
            heading = heading.child(div().flex_1());
            if let Some(((_, name), _, value)) = busiest {
                heading = heading
                    .child(t.dim(if *value > 0. {
                        format!("Busiest: {name}")
                    } else {
                        "Idle".into()
                    }))
                    .child(title(percent(Some(*value))));
            }
            if let Some(temp) = board.and_then(|b| b.temperature) {
                heading = heading.child(
                    title(format!("{temp:.1} °C")).text_color(rgb(if temp >= 85. {
                        t.warning
                    } else {
                        t.accent
                    })),
                );
            }
            root = root.child(heading);
            if let Some(board) = board {
                let mut meta = Vec::new();
                if let Some(model) = &board.driver_model {
                    meta.push(model.clone());
                }
                if let Some(address) = &board.location {
                    meta.push(address.clone());
                }
                if let Some(rpm) = board.fan {
                    meta.push(format!("Fan {rpm} RPM"))
                }
                if let Some(mv) = board.voltage {
                    meta.push(format!("{mv} mV"));
                }
                if let Some(power) = board.power {
                    meta.push(format!("Power {power:.1}%"));
                }
                if !meta.is_empty() {
                    root = root.child(t.dim(meta.join("     /     ")))
                }
            }
            let memory = ["Dedicated GPU memory", "Shared GPU memory"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    let series: Vec<_> = d
                        .gpu_history
                        .iter()
                        .map(|s| s.memory.get(key).and_then(|v| v[i]))
                        .collect();
                    let peak = series.iter().flatten().copied().fold(1., f32::max);
                    let color = t.series([3, 1][i]);
                    let note = if caps[i] > 0 {
                        format!("Capacity   {}", bytes(caps[i] as f32))
                    } else {
                        "Capacity not reported".into()
                    };
                    t.metric(
                        name,
                        Trend::new(series, color, Unit::Bytes)
                            .scale((caps[i] as f32).max(peak))
                            .note(note),
                    )
                });
            root = root.child(t.grid(2, memory));
            let total = usage[0].zip(usage[1]).map(|(a, b)| a + b);
            root = root.child(t.properties(
                2,
                [
                    t.stat(
                        "Total GPU memory",
                        memory_label(total, caps[0].saturating_add(caps[1])),
                    ),
                    t.stat("Committed", usage[2].map_or("N/A".into(), bytes)),
                ],
            ));
            let mut tools = t
                .section("Engines", engines.len())
                .child(t.dim("60 readings"))
                .child(div().flex_1());
            if engines.len() > 4 {
                let mut modes = t.segmented();
                for (all, caption) in [(false, "Highlights"), (true, "All engines")] {
                    modes = modes.child(
                        t.segment(
                            ("engines", index * 2 + all as usize),
                            caption,
                            self.all_engines == all && self.engine.is_none(),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.all_engines = all;
                            this.engine = None;
                            cx.notify()
                        })),
                    );
                }
                tools = tools.child(modes);
            }
            root = root.child(tools);
            let focus = engines
                .iter()
                .position(|(_, id, _)| self.engine.as_ref() == Some(*id));
            if let Some(pos) = focus {
                engines = vec![engines.remove(pos)];
            } else if !self.all_engines && engines.len() > 4 {
                // Keep the default queues stable; include every other recently active queue.
                let mut n = 0;
                engines.retain(|(_, id, _)| {
                    n += 1;
                    n <= 4
                        || d.gpu_history
                            .iter()
                            .any(|s| s.engines.get(*id).is_some_and(|v| *v >= 0.1))
                });
            }
            let columns = self.layout.columns(252., 4).min(engines.len().max(1));
            let tiles = engines
                .iter()
                .enumerate()
                .map(|(slot, ((ordinal, name), id, v))| {
                    let series: Vec<_> = d
                        .gpu_history
                        .iter()
                        .map(|s| s.engines.get(*id).copied())
                        .collect();
                    let color = if *v > 85. { t.warning } else { t.series(3) };
                    let target = (*id).clone();
                    let focused = focus.is_some();
                    let label = if focused {
                        format!("{name}   /   Engine {ordinal}   /   Click to collapse")
                    } else {
                        format!("{name}   /   {ordinal}")
                    };
                    t.activity_tile(
                        label,
                        Trend::new(series, color, Unit::Percent).height(if focused {
                            160.
                        } else {
                            tokens::PLOT
                        }),
                    )
                    .id(("queue", index * 10000 + slot))
                    .cursor_pointer()
                    .hover(move |s| s.border_color(rgb(color)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.engine = (!focused).then(|| target.clone());
                        cx.notify()
                    }))
                });
            root = root.child(t.grid(columns, tiles));
            if let Some(board) = board {
                let mut signals = Vec::new();
                for (i, label) in ["Temperature", "Core clock", "Memory clock"]
                    .into_iter()
                    .enumerate()
                {
                    let series: Vec<_> = d
                        .gpu_history
                        .iter()
                        .map(|s| s.telemetry.get(key).and_then(|v| v[i]))
                        .collect();
                    let Some(peak) = series.iter().flatten().copied().reduce(f32::max) else {
                        continue;
                    };
                    let unit = if i == 0 { " °C" } else { " MHz" };
                    let scale = [Some(100), board.max_clock, board.max_memory_clock][i]
                        .unwrap_or_default() as f32;
                    let color = t.series([2, 0, 1][i]);
                    signals.push(t.metric(
                        label,
                        Trend::new(series, color, Unit::Number(unit)).scale(peak.max(scale)),
                    ));
                }
                if !signals.is_empty() {
                    root = root.child(t.grid(signals.len(), signals))
                }
                let fields = [
                    ("GPU architecture", board.architecture.clone()),
                    ("Video BIOS", board.bios.clone()),
                    (
                        "Max core clock",
                        board
                            .max_clock
                            .map(|v| format!("{v} MHz"))
                            .unwrap_or_default(),
                    ),
                    (
                        "Max memory clock",
                        board
                            .max_memory_clock
                            .map(|v| format!("{v} MHz"))
                            .unwrap_or_default(),
                    ),
                    (
                        "Max memory bandwidth",
                        board
                            .max_bandwidth
                            .map(|v| rate(v as f32))
                            .unwrap_or_default(),
                    ),
                    (
                        "Max PCIe bandwidth",
                        board.max_pcie.map(|v| rate(v as f32)).unwrap_or_default(),
                    ),
                    (
                        "Non-budgeted memory",
                        board
                            .non_budget
                            .map(|v| bytes(v as f32))
                            .unwrap_or_default(),
                    ),
                ];
                let capabilities = d.gpu_details.get(key);
                if capabilities.is_some() || fields.iter().any(|(_, v)| !v.is_empty()) {
                    let mut facts = Vec::new();
                    for (label, value) in capabilities.into_iter().flatten() {
                        facts.push(t.stat(label, value));
                    }
                    for (label, value) in fields {
                        if !value.is_empty() {
                            facts.push(t.stat(label, value));
                        }
                    }
                    root = root.child(
                        t.panel()
                            .child(title("Adapter capabilities"))
                            .child(t.properties(self.layout.columns(460., 2), facts)),
                    );
                }
            }
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{engine_label, memory_label};
    #[test]
    fn displays_gibibytes_and_distinguishes_unavailable_from_zero() {
        assert_eq!(
            memory_label(Some(3_221_225_472.), 16 << 30),
            "3.0 GiB / 16.0 GiB"
        );
        assert_eq!(memory_label(None, 16 << 30), "N/A / 16.0 GiB");
        assert_eq!(memory_label(Some(0.), 0), "0.0 B");
    }
    #[test]
    fn keeps_separate_queues_of_the_same_type() {
        let a = engine_label("luid_0x00000000_0x00000ABC_phys_0_eng_1_engtype_Compute");
        let b = engine_label("luid_0x00000000_0x00000ABC_phys_0_eng_12_engtype_Compute");
        assert_ne!(a.0, b.0);
        assert_eq!(a.1, b.1);
    }
}
