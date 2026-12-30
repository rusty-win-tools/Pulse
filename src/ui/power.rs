use super::*;
use crate::power::{self, Sensor};

const WATTS: Unit = Unit::Number(" W");

fn sampled_energy<'a>(samples: impl Iterator<Item = &'a Snapshot>, sensor: &Sensor) -> Option<f32> {
    let mut previous = None;
    let mut watt_seconds = None;
    for s in samples {
        let current = power::reading(&s.meters, sensor);
        if let (Some((at, watts)), Some(now)) = (previous, current) {
            let elapsed = s.at - at;
            if (1..history::INTERVAL * 2).contains(&elapsed) {
                *watt_seconds.get_or_insert(0.) += (watts + now) * 0.5 * elapsed as f32;
            }
        }
        previous = current.map(|v| (s.at, v));
    }
    watt_seconds.map(|ws| ws / 3600.)
}

fn stats(points: &[Option<f32>]) -> (Option<f32>, Option<f32>) {
    let (sum, n, peak) = points
        .iter()
        .flatten()
        .fold((0., 0, 0f32), |(sum, n, peak), &x| {
            (sum + x, n + 1, peak.max(x))
        });
    if n == 0 {
        (None, None)
    } else {
        (Some(sum / n as f32), Some(peak))
    }
}

impl Dashboard {
    pub(super) fn awake_panel(
        &self,
        task: Option<&Process>,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut heading = row().flex_wrap().child(title("Keep awake"));
        let mut panel = t.panel();
        if let Some(target) = self.awake.target() {
            heading = heading
                .child(t.tag("On", t.accent))
                .child(
                    text_cell(target)
                        .max_w_full()
                        .id("awake-job")
                        .tooltip(t.hint(target)),
                )
                .child(
                    t.button("awake-off", "Turn off", false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.awake.stop();
                            cx.notify();
                        })),
                );
            panel = panel.child(heading).child(t.dim(
                "Requesting no idle sleep until the selected process exits or you close the dashboard. The display can still turn off.",
            ));
        } else {
            heading = heading.child(t.tag("Off", t.sub)).child(div().flex_1());
            let hint = if let Some(task) = task {
                if let Some(reason) = crate::awake::restriction(task) {
                    reason
                } else {
                    let target = task.clone();
                    heading = heading.child(
                        t.button("awake-on", "Keep awake until exit", false)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.awake.start(&target);
                                cx.notify();
                            })),
                    );
                    "Request no idle sleep for the PC while this process runs. The display can turn off and Windows power policies still apply."
                }
            } else if self.selected.is_some() {
                "This process has exited."
            } else {
                heading = heading.child(t.button("pick-job", "Choose process", false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.navigate(1);
                        this.frozen = None;
                        this.grouped = false;
                        this.status = "Open a process to keep the PC awake.".into();
                        cx.notify();
                    }),
                ));
                "Open a running job in Processes to request no idle sleep until it exits. No power plan changes."
            };
            panel = panel.child(heading).child(t.dim(hint));
        }
        if let Some(notice) = &self.awake.notice {
            panel = panel.child(match notice {
                Ok(text) => t.dim(text),
                Err(text) => t.dim(text).text_color(rgb(t.danger)),
            });
        }
        panel
    }

    pub(super) fn power(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let d = self.data.lock().unwrap();
        let columns = self.layout.columns(610., 2);
        let show_source = self.layout.column_width(columns) >= 720.;
        let mut current = Vec::new();
        let mut plan = Vec::new();
        for (name, value) in &f.power_settings {
            if matches!(
                *name,
                "Power mode" | "Power source" | "Energy saver" | "Base power plan"
            ) {
                current.push(t.fact(name, value));
            } else {
                plan.push(t.stat(name, value));
            }
        }
        let mut root = t.stack().child(self.awake_panel(None, t, cx)).child(
            t.glow(t.accent)
                .child(t.grid(self.layout.resource_columns(), current)),
        );
        let mut cards = Vec::new();
        if power::subtotal(&f.sample.meters).is_some() {
            cards.push(
                t.metric(
                    "CPU + GPU subtotal",
                    Trend::new(
                        d.recent
                            .iter()
                            .map(|s| power::subtotal(&s.meters))
                            .collect(),
                        t.series(2),
                        WATTS,
                    )
                    .note("Measured components only, not wall power"),
                ),
            );
        }
        let mut meters = t.table(
            t.heading()
                .child(text_cell("Component"))
                .when(show_source, |h| h.child(cell("Source", 126.).text_left()))
                .child(cell("Now", 88.))
                .child(cell("Average", 88.))
                .child(cell("Peak", 88.))
                .child(cell("Energy", 96.)),
        );
        let start = d.history.partition_point(|s| s.at < f.sample.at - 3600);
        for (i, (sensor, now)) in f.sample.meters.iter().enumerate() {
            let points: Vec<_> = d
                .recent
                .iter()
                .map(|s| power::reading(&s.meters, sensor))
                .collect();
            let (average, peak) = stats(&points);
            let energy = sampled_energy(d.history.range(start..).map(AsRef::as_ref), sensor);
            let color = match sensor {
                Sensor::Package(_) => t.series(0),
                Sensor::GpuBoard(..) | Sensor::GpuChip(..) | Sensor::Integrated(_) => t.series(3),
                Sensor::Memory(_) | Sensor::Cores(_) => t.series(1),
                _ => t.series(4),
            };
            meters = meters.child(
                t.table_row(i)
                    .child(
                        text_cell(sensor.name())
                            .id(("meter", i))
                            .tooltip(t.hint(&format!(
                                "{}   /   {}",
                                sensor.name(),
                                sensor.source()
                            ))),
                    )
                    .when(show_source, |line| {
                        line.child(
                            cell(sensor.source(), 126.)
                                .text_left()
                                .text_color(rgb(t.sub)),
                        )
                    })
                    .child(
                        cell(WATTS.format(*now), 88.).text_color(rgb(if now.is_some() {
                            color
                        } else {
                            t.sub
                        })),
                    )
                    .child(cell(WATTS.format(average), 88.))
                    .child(cell(WATTS.format(peak), 88.))
                    .child(cell(Unit::Number(" Wh").format(energy), 96.)),
            );
            if peak.is_some() {
                let note = match sensor {
                    Sensor::Cores(_) | Sensor::Integrated(_) => "Included in CPU package".into(),
                    Sensor::GpuBoard(i, _) | Sensor::GpuChip(i, _) => f
                        .boards
                        .get(*i)
                        .map(|b| b.name.clone())
                        .unwrap_or_else(|| sensor.source().into()),
                    _ => format!("{}    /    Peak {}", sensor.source(), WATTS.format(peak)),
                };
                cards.push(t.metric(&sensor.name(), Trend::new(points, color, WATTS).note(note)));
            }
        }
        if f.sample.watts.is_some() {
            cards.push(
                t.metric(
                    "Battery discharge",
                    Trend::new(
                        d.recent.iter().map(|s| s.watts).collect(),
                        t.series(2),
                        WATTS,
                    )
                    .note(f.power.as_deref().unwrap_or("On battery")),
                ),
            );
        }
        if !cards.is_empty() {
            root = root.child(t.grid(self.layout.columns(276., 4), cards));
        }
        let mut readings = t.panel().child(title("Component power"));
        if f.sample.meters.is_empty() {
            readings = readings.child(
                t.dim("No component power meters reported by Windows or the graphics driver."),
            );
        } else {
            readings = readings.child(t.dim("Average and peak cover the last 60 readings. Energy integrates recorded samples from the last hour, excluding gaps."))
                .child(meters).child(t.dim("Overlapping sensors are not additive. N/A means no usable reading."));
        }
        let mut operating = vec![
            t.measurement(
                "CPU frequency",
                Unit::Number(" MHz").format(f.sensors.frequency),
            ),
            t.measurement(
                "Processor performance",
                monitor::percent(f.sensors.performance),
            ),
        ];
        for (name, value) in ["CPU idle", "C1 time", "C2 time", "C3 time"]
            .into_iter()
            .zip(f.sensors.idle_states)
        {
            if value.is_some() {
                operating.push(t.measurement(name, monitor::percent(value)));
            }
        }
        for (zone, value) in &f.sensors.thermal {
            operating.push(t.measurement(&format!("ACPI zone {zone}"), format!("{value:.1} °C")));
        }
        for (i, b) in f.boards.iter().enumerate() {
            for (label, value, unit) in [
                ("relative power", b.power, "%"),
                ("temperature", b.temperature, " °C"),
                ("hotspot", b.hotspot, " °C"),
                ("memory temperature", b.memory_temp, " °C"),
                ("voltage", b.voltage.map(|v| v as f32), " mV"),
                ("fan", b.fan.map(|v| v as f32), " RPM"),
            ] {
                if let Some(n) = value {
                    operating
                        .push(t.measurement(&format!("GPU {i} {label}"), format!("{n:.0}{unit}")));
                }
            }
        }
        let mut rows: Vec<_> = f
            .tasks
            .iter()
            .filter_map(|task| {
                let usage = d.demand.get(&(task.pid, task.started))?;
                let cpu = usage.average(0)?;
                (cpu > 0.).then_some((task, cpu, usage.average(1), usage.samples()))
            })
            .collect();
        let has_battery = d
            .inventory
            .as_ref()
            .is_some_and(|scan| scan.facts.iter().any(|(tab, _, _)| *tab == 4));
        drop(d);
        let top = rows.len().min(10);
        if rows.len() > top {
            rows.select_nth_unstable_by(top, |a, b| b.1.total_cmp(&a.1));
            rows.truncate(top);
        }
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut table = t.table(
            t.heading()
                .child(text_cell("Process"))
                .child(cell("PID", 70.))
                .child(cell("Samples", 84.))
                .child(cell("Avg GPU", 86.))
                .child(cell("Avg CPU", 86.)),
        );
        for (i, (task, cpu, gpu, count)) in rows.into_iter().enumerate() {
            let line = t
                .action_row(i, ("sustained", task.pid as usize))
                .child(text_cell(&task.name))
                .child(cell(task.pid.to_string(), 70.))
                .child(cell(count.to_string(), 84.))
                .child(t.heat_cell(
                    monitor::percent(gpu),
                    86.,
                    3,
                    gpu.unwrap_or_default() / 100.,
                ))
                .child(t.heat_cell(monitor::percent(Some(cpu)), 86., 0, cpu / 100.));
            table = table.child(self.bind_target(line, apps::Target::task(task), cx));
        }
        let demand = t.panel().child(title("Sustained CPU demand"))
            .child(t.dim("Average utilization over the last 60 readings, not watts. Select a process for details."))
            .child(table);
        let props = if self.layout.column_width(columns) >= 768. {
            2
        } else {
            1
        };
        let system = t
            .panel()
            .child(title("Processor and thermal sensors"))
            .child(t.properties(props, operating));
        let mut settings = t
            .panel()
            .child(title("Base plan settings"))
            .child(t.dim(
                "For the current power source. Windows power mode can override these defaults.",
            ))
            .child(t.properties(props, plan));
        if let Some(state) = &f.power {
            settings = settings.child(t.stat("Battery", state));
        }
        if columns == 2 {
            root = root.child(t.grid(
                2,
                [
                    t.stack().child(readings).child(system),
                    t.stack().child(demand).child(settings),
                ],
            ));
        } else {
            root = root
                .child(readings)
                .child(system)
                .child(demand)
                .child(settings);
        }
        if has_battery {
            root = root.child(self.hardware(t, 1, cx));
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{Sensor, Snapshot, sampled_energy};

    #[test]
    fn integrates_only_adjacent_valid_meter_samples() {
        let sensor = Sensor::Package(0);
        let samples = [
            (0, Some(60.)),
            (10, Some(120.)),
            (30, Some(90.)),
            (40, None),
            (50, Some(30.)),
        ]
        .map(|(at, value)| Snapshot {
            at,
            meters: vec![(sensor.clone(), value)],
            ..Default::default()
        });
        assert_eq!(sampled_energy(samples.iter(), &sensor), Some(0.25));
        assert_eq!(sampled_energy(samples.iter(), &Sensor::Memory(0)), None);
    }
}
