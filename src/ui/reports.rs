use super::*;
use std::ops::Range;

enum Reading {
    Sample(Arc<Snapshot>),
    Gap(i64, i64),
}

struct Timeline {
    rows: Vec<Reading>,
    peaks: [Option<(f32, usize)>; 4],
    plots: [Vec<Option<f32>>; 4],
}

impl Timeline {
    fn new(samples: Vec<Arc<Snapshot>>, width: usize) -> Self {
        let newest = samples.first().map_or(0, |s| s.at);
        let oldest = samples.last().map_or(newest, |s| s.at);
        let span = (newest - oldest).max(0) as usize;
        let step = span.div_ceil(width.max(1)).max(history::INTERVAL as usize);
        let last = span / step;
        let mut rows = Vec::with_capacity(samples.len());
        let mut peaks = [None; 4];
        let mut plots = std::array::from_fn(|_| vec![None; last + 1]);
        let mut next = newest;
        for s in samples {
            if next - s.at >= history::INTERVAL * 2 {
                rows.push(Reading::Gap(s.at, next));
            }
            next = s.at;
            // Use elapsed time, not record count. A narrow chart keeps each interval's peak.
            let slot = last.saturating_sub((newest - s.at).max(0) as usize / step);
            for (i, value) in values(&s).into_iter().take(4).enumerate() {
                if let Some(v) = value {
                    let point = &mut plots[i][slot];
                    *point = Some(point.map_or(v, |n| f32::max(n, v)));
                    if peaks[i].is_none_or(|(peak, _)| v > peak) {
                        peaks[i] = Some((v, rows.len()));
                    }
                }
            }
            rows.push(Reading::Sample(s));
        }
        Self { rows, peaks, plots }
    }
}

impl Dashboard {
    pub(super) fn history(&mut self, t: Theme, cx: &mut Context<Self>) -> Div {
        if let Some(s) = &self.history_detail {
            return self.snapshot_details(s, t, cx);
        }
        let d = self.data.lock().unwrap();
        let Some(latest) = d.history.back() else {
            return t.stack().child(t.empty("Waiting for the first snapshot."));
        };
        // Keep rows still while the user reads older data; resume following at the top.
        let at_top = self.scroll.0.borrow().base_handle.offset().y >= px(0.);
        let until = self
            .history_until
            .filter(|&at| {
                !at_top && at <= latest.at && d.history.front().is_some_and(|s| s.at <= at)
            })
            .unwrap_or(latest.at);
        self.history_until = Some(until);
        let samples: Vec<_> = d
            .history
            .iter()
            .rev()
            .skip_while(|s| s.at > until)
            .take_while(|s| s.at >= until - self.history_minutes as i64 * 60)
            .cloned()
            .collect();
        drop(d);
        let count = samples.len();
        let first = samples.last().map_or(until, |s| s.at);
        let battery = self.layout.body >= 830. && samples.iter().any(|s| s.watts.is_some());
        let width = self.layout.column_width(4) - tokens::GAP * 2.;
        let Timeline { rows, peaks, plots } = Timeline::new(samples, width as usize);
        let mut ranges = t.segmented();
        for (minutes, label) in [
            (10, "10m"),
            (20, "20m"),
            (30, "30m"),
            (60, "1h"),
            (180, "3h"),
            (360, "6h"),
            (720, "12h"),
            (1440, "24h"),
        ] {
            ranges = ranges.child(
                t.segment(("period", minutes), label, self.history_minutes == minutes)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.history_minutes = minutes;
                        this.history_until = None;
                        this.reset_scroll();
                        cx.notify();
                    })),
            );
        }
        let mut tools = row()
            .flex_wrap()
            .flex_shrink_0()
            .child(t.label("Last"))
            .child(ranges)
            .child(div().flex_1())
            .child(t.tag(format!("{count} records"), t.sub));
        if !at_top {
            tools = tools.child(
                t.button("latest-record", "Latest", false)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.reset_scroll();
                        cx.notify();
                    })),
            );
        }
        let trends = plots.into_iter().enumerate().map(|(i, points)| {
            let color = t.series(i);
            let peak = peaks[i];
            let mut chart = t
                .glow(color)
                .p(px(tokens::COLUMN_GAP))
                .gap(px(tokens::SPACE))
                .child(
                    t.series_heading(RESOURCES[i], color).child(
                        t.label(monitor::percent(peak.map(|(v, _)| v)))
                            .text_color(rgb(t.ink)),
                    ),
                )
                .child(t.plot(Trend::new(points, color, Unit::Percent).height(tokens::PLOT)))
                .id(("history-chart", i));
            if let Some((_, index)) = peak
                && let Reading::Sample(s) = &rows[index]
            {
                chart = chart
                    .cursor_pointer()
                    .hover(move |s| s.border_color(rgb(color)))
                    .tooltip(t.hint(&format!("Go to {} peak at {}", RESOURCES[i], time(s.at))))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scroll
                            .scroll_to_item_strict(index, ScrollStrategy::Top);
                        cx.notify();
                    }));
            }
            chart
        });
        let mut caption = row()
            .flex_shrink_0()
            .child(t.label("Peak usage"))
            .child(t.dim(format!("{}  -  {}", time(first), time(until))))
            .child(div().flex_1());
        if rows.len() > count {
            let n = rows.len() - count;
            caption = caption.child(t.tag(
                if n == 1 {
                    "1 gap".into()
                } else {
                    format!("{n} gaps")
                },
                t.warning,
            ));
        }
        let root = col()
            .min_w_0()
            .gap(px(tokens::GAP))
            .child(tools)
            .child(caption)
            .child(t.grid(4, trends));
        self.history_table(root, rows, battery, t, cx)
    }

    fn history_table(
        &self,
        root: Div,
        rows: Vec<Reading>,
        battery: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = self.layout.body;
        let (usage, rate, clock) = if t.large {
            ([84., 98., 84., 84.], 126., 162.)
        } else if body >= 720. {
            ([68., 78., 68., 68.], 106., 142.)
        } else {
            ([62., 70., 62., 62.], 100., 120.)
        };
        let fixed = 2. * tokens::ROW_INSET
            + usage.iter().sum::<f32>()
            + rate * 2.
            + clock
            + 20.
            + 7. * tokens::COLUMN_GAP
            + if battery {
                92. + tokens::COLUMN_GAP
            } else {
                0.
            };
        let leaders = (((body - fixed) / 184.) as usize).min(4);
        let timestamp = move |text: String| {
            if leaders == 0 {
                text_cell(text)
            } else {
                cell(text, clock).text_left()
            }
        };
        let mut header = t.heading().child(timestamp("Local time".into()));
        for (name, width) in RESOURCES.into_iter().zip(usage) {
            header = header.child(cell(name, width));
        }
        header = header
            .child(cell("Download", rate))
            .child(cell("Upload", rate));
        if battery {
            header = header.child(cell("Discharge", 92.));
        }
        for name in ["Top CPU", "Top memory", "Top I/O", "Top GPU"]
            .into_iter()
            .take(leaders)
        {
            header = header.child(text_cell(name));
        }
        let header = header.child(div().w(px(20.)).flex_shrink_0());
        let list = uniform_list(
            "history-records",
            rows.len(),
            cx.processor(move |_, range: Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let s = match &rows[i] {
                            Reading::Gap(from, to) => {
                                return t
                                    .table_row(i)
                                    .bg(rgb(tint(t.panel, t.warning, 0.05)))
                                    .child(t.tag("No readings", t.warning))
                                    .child(t.dim(format!("{}  -  {}", time(*from), time(*to))))
                                    .child(div().flex_1())
                                    .child(t.label(monitor::duration((to - from) as u64 * 1000)))
                                    .into_any_element();
                            }
                            Reading::Sample(s) => s,
                        };
                        let mut line = t
                            .action_row(i, ("snapshot", s.at as usize))
                            .child(timestamp(time(s.at)));
                        for (metric, (v, width)) in values(s).into_iter().zip(usage).enumerate() {
                            line = line.child(t.heat_cell(
                                monitor::percent(v),
                                width,
                                metric,
                                v.unwrap_or_default() / 100.,
                            ));
                        }
                        line = line
                            .child(cell(monitor::throughput(s.rx), rate))
                            .child(cell(monitor::throughput(s.tx), rate));
                        if battery {
                            line = line.child(cell(Unit::Number(" W").format(s.watts), 92.));
                        }
                        for metric in 0..leaders {
                            if let Some((name, value)) = s.top.get(metric) {
                                line = line.child(
                                    text_cell(name)
                                        .id(("leader", metric))
                                        .tooltip(t.hint(&format!("{name}   {value}"))),
                                );
                            } else {
                                line = line.child(text_cell("N/A").text_color(rgb(t.sub)));
                            }
                        }
                        let sample = s.clone();
                        line.child(icon("\u{e76c}").text_color(rgb(t.sub)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.history_detail = Some(sample.clone());
                                this.to_top();
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect::<Vec<_>>()
            }),
        );
        root.child(self.virtual_table(t, header, list))
    }

    fn snapshot_details(&self, s: &Snapshot, t: Theme, cx: &mut Context<Self>) -> Div {
        let (reason, detail) = history::diagnosis(s);
        let color = if reason == "No obvious bottleneck" {
            t.accent
        } else {
            t.warning
        };
        let tools = row()
            .child(
                t.control("close-snapshot", false)
                    .child(icon("\u{e72b}"))
                    .child("Back to history")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history_detail = None;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(title(time(s.at)));
        let mut table = t.table(
            t.heading()
                .child(cell("Resource", 126.).text_left())
                .child(cell("System", 110.))
                .child(text_cell("Leading process"))
                .child(cell("Process usage", 136.)),
        );
        for (i, name) in RESOURCES.iter().enumerate() {
            let (app, value) = s
                .top
                .get(i)
                .map_or(("Not attributed", "N/A"), |(n, v)| (n.as_str(), v.as_str()));
            table = table.child(
                t.table_row(i)
                    .child(
                        row()
                            .w(px(126.))
                            .flex_shrink_0()
                            .child(dot(t.series(i)))
                            .child(*name),
                    )
                    .child(cell(monitor::percent(values(s)[i]), 110.))
                    .child(
                        text_cell(app)
                            .id(("snapshot-leader", i))
                            .tooltip(t.hint(app)),
                    )
                    .child(cell(value, 136.)),
            );
        }
        let counters = [
            t.measurement("Kernel CPU", monitor::percent(s.kernel)),
            t.measurement("Commit load", monitor::percent(s.commit_load)),
            t.measurement("Compressed", Unit::Bytes.format(s.compressed)),
            t.measurement("Busiest disk", s.busiest_disk.as_deref().unwrap_or("N/A")),
            t.measurement("Average disk activity", monitor::percent(s.disk_average)),
            t.measurement("Disk read", monitor::throughput(s.disk_read)),
            t.measurement("Disk write", monitor::throughput(s.disk_write)),
            t.measurement("Download", monitor::throughput(s.rx)),
            t.measurement("Upload", monitor::throughput(s.tx)),
            t.measurement(
                "GPU temperature",
                Unit::Number(" °C").format(s.gpu_temperature),
            ),
            t.measurement("Dedicated GPU memory", Unit::Bytes.format(s.gpu_dedicated)),
            t.measurement("Battery discharge", Unit::Number(" W").format(s.watts)),
        ];
        let mut root = t.stack()
            .child(tools)
            .child(t.glow(color).child(title(reason).text_color(rgb(color))).child(t.dim(detail)))
            .child(t.panel().child(title("Resource usage")).child(table)
                .child(t.dim("Leading I/O includes non-disk traffic. Only the top process per resource was recorded.")))
            .child(t.panel().child(title("Recorded counters"))
                .child(t.properties(self.layout.columns(350., 3), counters)));
        if !s.meters.is_empty() {
            let rows = s.meters.iter().map(|(sensor, value)| {
                t.measurement(&sensor.name(), Unit::Number(" W").format(*value))
            });
            root = root.child(
                t.panel()
                    .child(title("Component power"))
                    .child(t.properties(self.layout.columns(350., 3), rows)),
            );
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Reading, Snapshot, Timeline};

    fn sample(at: i64, cpu: f32) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            at,
            cpu,
            ..Default::default()
        })
    }

    #[test]
    fn history_keeps_elapsed_gaps_and_links_peaks_to_record_rows() {
        let timeline = Timeline::new(vec![sample(60, 12.), sample(50, 2.), sample(10, 95.)], 100);
        assert!(matches!(timeline.rows[2], Reading::Gap(10, 50)));
        assert_eq!(
            timeline.plots[0],
            [Some(95.), None, None, None, Some(2.), Some(12.)]
        );
        assert_eq!(timeline.peaks[0], Some((95., 3)));
        assert!(timeline.plots[3].iter().all(Option::is_none));
        assert_eq!(timeline.peaks[3], None);
    }

    #[test]
    fn small_plots_keep_spikes_without_discarding_individual_samples() {
        let samples = vec![sample(31, 0.), sample(21, 98.), sample(10, 5.)];
        let timeline = Timeline::new(samples, 1);
        assert_eq!(timeline.plots[0], [Some(5.), Some(98.)]);
        assert_eq!(timeline.rows.len(), 3);
        assert_eq!(timeline.peaks[0], Some((98., 1)));
    }
}
