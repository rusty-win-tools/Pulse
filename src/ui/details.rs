use super::*;
use monitor::{bytes, percent, rate, throughput};

pub(super) fn number(v: Option<f32>, unit: &str) -> String {
    v.map_or("N/A".into(), |v| format!("{v:.2}{unit}"))
}

fn core_series(
    history: &std::collections::VecDeque<monitor::CoreSample>,
    ids: &[usize],
    mode: usize,
) -> Vec<Option<f32>> {
    history
        .iter()
        .map(|frame| {
            let sum: Option<f32> = ids
                .iter()
                .map(|&id| frame.get(id).and_then(|v| v[mode]))
                .sum();
            sum.map(|n| n / ids.len() as f32)
        })
        .collect()
}
impl Dashboard {
    pub(super) fn leaders(
        &self,
        f: &Frame,
        t: Theme,
        metric: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut tasks: Vec<_> = f.tasks.iter().filter(|p| p.metric(metric) > 0.).collect();
        tasks.sort_by(|a, b| b.metric(metric).total_cmp(&a.metric(metric)));
        let mut card = t.panel().child(title(
            [
                "CPU leaders",
                "Largest working sets",
                "Process I/O",
                "GPU leaders",
            ][metric],
        ));
        if metric == 2 {
            card = card.child(t.dim("System-wide process I/O includes non-disk activity."));
        }
        if tasks.is_empty() {
            return card.child(t.dim("No activity attributed to processes in this sample."));
        }
        let metrics = [[1, 0], [0, 1], [0, 2], [1, 3]][metric];
        card.child(self.task_table(t, tasks.into_iter().take(8), &metrics, cx))
    }

    pub(super) fn cores(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let d = self.data.lock().unwrap();
        let logical = self.logical || d.physical.is_empty();
        let groups = if logical {
            (0..f.cores.len()).map(|i| vec![i]).collect()
        } else {
            d.physical.clone()
        };
        let mut switches = t.segmented();
        if !d.physical.is_empty() {
            switches = switches.child(
                t.segment("physical", format!("{} cores", d.physical.len()), !logical)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.logical = false;
                        cx.notify()
                    })),
            );
        }
        switches = switches.child(
            t.segment("threads", format!("{} logical", f.cores.len()), logical)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.logical = true;
                    cx.notify()
                })),
        );
        let c = &f.sensors;
        let mut modes = t.segmented();
        for (i, label) in ["Total", "User time", "Kernel time"]
            .into_iter()
            .enumerate()
        {
            if i != 0
                && (f.cores.len() > 64 || c.cpu_modes.len() != f.cores.len())
                && i != self.core_mode
            {
                continue;
            }
            modes = modes.child(
                t.segment(("core-mode", i), label, self.core_mode == i)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.core_mode = i;
                        cx.notify()
                    })),
            );
        }
        let modes = row()
            .flex_wrap()
            .child(modes)
            .child(div().flex_1())
            .child(t.dim(if logical {
                "60 readings per logical processor"
            } else {
                "60 readings   /   Mean of sibling threads"
            }));
        let summary = t
            .panel()
            .child(t.stat(
                "Reported speed",
                number(c.frequency.map(|n| n / 1000.), " GHz"),
            ))
            .child(t.stat("Processor utility", percent(c.utility)))
            .child(t.stat("Processes", f.tasks.len().to_string()))
            .child(t.stat(
                "Uptime",
                format!(
                    "{}d {:02}h {:02}m {:02}s",
                    f.uptime / 86400,
                    f.uptime / 3600 % 24,
                    f.uptime / 60 % 60,
                    f.uptime % 60
                ),
            ));
        let utilization = t.metric(
            "CPU utilization",
            Trend::new(
                d.recent.iter().map(|v| Some(v.cpu)).collect(),
                t.series(0),
                Unit::Percent,
            ),
        );
        let root = t
            .stack()
            .child(
                row()
                    .flex_wrap()
                    .child(title(&f.processor).flex_1().min_w_0())
                    .child(switches),
            )
            .child(t.grid(2, [utilization, summary]))
            .child(modes);
        let limit = self.layout.columns(if t.large { 175. } else { 156. }, 8);
        let columns = [8, 6, 4, 3, 2, 1]
            .into_iter()
            .find(|&n| n <= limit && groups.len().is_multiple_of(n) && n * 2 > limit)
            .unwrap_or(limit)
            .min(groups.len().max(1));
        let tiles = groups.iter().enumerate().map(|(i, ids)| {
            let series = core_series(&d.core_history, ids, self.core_mode);
            let current = series.last().copied().flatten();
            let n = current.unwrap_or_default();
            let color = if n >= 90. {
                t.danger
            } else if n >= 70. {
                t.warning
            } else {
                t.series([0, 3, 1][self.core_mode])
            };
            let name = if logical { "LP" } else { "Core" };
            let mut tile = t.activity_tile(
                format!("{name} {i:02}"),
                Trend::new(series, color, Unit::Percent),
            );
            if !logical {
                tile = tile.child(
                    t.caption(
                        ids.iter()
                            .filter_map(|&id| {
                                d.core_history.back()?.get(id)?[self.core_mode]
                                    .map(|v| format!("LP{id}  {v:.0}%"))
                            })
                            .collect::<Vec<_>>()
                            .join("    "),
                    ),
                );
            }
            tile
        });
        let root = root.child(t.grid(columns, tiles));
        drop(d);
        let mut scheduler = vec![
            t.measurement(
                "User / kernel time",
                format!("{}   /   {}", percent(c.user_time), percent(c.kernel_time)),
            ),
            t.measurement("Deferred procedure calls", percent(c.dpc_time)),
            t.measurement("Performance relative to nominal", percent(c.performance)),
            t.measurement("Runnable threads in queue", number(c.system_queue, "")),
            t.measurement("Context switches / sec", number(c.context_switches, "")),
            t.measurement("Interrupts / sec", number(c.interrupts, "")),
        ];
        if let Some((name, value)) = f.mem_stats.iter().find(|(n, _)| n == "Threads / handles") {
            scheduler.push(t.measurement(name, value));
        }
        root.child(
            t.panel()
                .child(title("Scheduler"))
                .child(t.properties(self.layout.columns(405., 3), scheduler)),
        )
        .child(self.supporting_panels(f, t, 0, cx))
    }
    pub(super) fn detail(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let d = self.data.lock().unwrap();
        let body = match self.tab {
            6 => self.memory(&d, f, t),
            7 => self.graphics(&d, f, t, cx),
            8 => return self.disks(&d, f, t, cx),
            _ => return self.network(&d, f, t, cx),
        };
        drop(d);
        body.child(self.supporting_panels(f, t, if self.tab == 6 { 1 } else { 3 }, cx))
    }

    fn memory(&self, d: &monitor::Data, f: &Frame, t: Theme) -> Div {
        let c = &f.sensors;
        let physical = t.metric(
            "Physical memory",
            Trend::new(
                d.recent.iter().map(|v| Some(v.memory)).collect(),
                t.series(1),
                Unit::Percent,
            )
            .note(&f.memory),
        );
        let series = |ix: usize| d.memory_history.iter().map(|s| s[ix]).collect::<Vec<_>>();
        let commit = t.metric(
            "Commit load",
            Trend::new(series(0), t.series(0), Unit::Percent),
        );
        let root = t.stack().child(t.grid(2, [physical, commit]));
        let mut stats = t.panel().child(title("Memory composition"));
        let mut facts = Vec::new();
        if let (Some(standby), Some(modified), Some(free)) = (c.standby, c.modified, c.free) {
            let total = f.physical_bytes as f32;
            let used = (total - standby - modified - free).max(0.);
            let mut strip = row()
                .gap_0()
                .rounded(px(tokens::TAG_RADIUS))
                .overflow_hidden();
            let mut legend = row().flex_wrap().gap(px(tokens::GAP));
            for (label, amount, color) in [
                ("In use", used, t.series(1)),
                ("Modified", modified, t.series(2)),
                ("Standby", standby, t.series(3)),
                ("Free", free, t.series(0)),
            ] {
                strip = strip.child(
                    div()
                        .w(relative((amount / total.max(1.)).clamp(0., 1.)))
                        .h(px(23.))
                        .bg(rgb(color)),
                );
                legend = legend.child(
                    row()
                        .child(dot(color))
                        .child(t.dim(format!("{label}   {}", bytes(amount)))),
                );
            }
            stats = stats.child(strip).child(legend);
            facts.push(t.measurement("Cached (standby + modified)", bytes(standby + modified)));
        } else {
            stats = stats.child(t.gauge(t.series(1), f.sample.memory));
        }
        if let Some(installed) = f.installed_bytes {
            facts.push(t.measurement("Installed", bytes(installed as f32)));
            facts.push(t.measurement(
                "Hardware reserved",
                bytes(installed.saturating_sub(f.physical_bytes) as f32),
            ));
        }
        for (name, value) in &f.mem_stats {
            facts.push(t.measurement(name, value));
        }
        facts.extend([
            t.measurement(
                "Compression private working set",
                c.compressed.map_or("N/A".into(), bytes),
            ),
            t.measurement("Paging file usage", percent(c.paging_file)),
            t.measurement("Page faults / sec", number(c.faults, "")),
            t.measurement(
                "Pages read / written per sec",
                format!("{}   /   {}", number(c.pages, ""), number(c.pages_out, "")),
            ),
        ]);
        root.child(
            stats
                .child(t.divider())
                .child(t.properties(self.layout.columns(335., 3), facts)),
        )
        .child(t.grid(
            3,
            [
                t.metric(
                    "Compression footprint",
                    Trend::new(series(1), t.series(1), Unit::Bytes),
                ),
                t.metric(
                    "Pages in / sec",
                    Trend::new(series(2), t.series(2), Unit::Number("")),
                ),
                t.metric(
                    "Pages out / sec",
                    Trend::new(series(3), t.series(3), Unit::Number("")),
                ),
            ],
        ))
    }

    fn network(&self, d: &monitor::Data, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let mut root = t.stack().child(self.network_modes(f, t, cx));
        if self.calls.open {
            return root.child(self.call_quality(d, f, t, cx));
        }
        let peak = d
            .recent
            .iter()
            .flat_map(|v| [v.rx, v.tx])
            .flatten()
            .fold(1., f32::max);
        root = root
            .child(
                t.grid(
                    2,
                    [
                        t.metric(
                            "Download",
                            Trend::new(
                                d.recent.iter().map(|s| s.rx).collect(),
                                t.series(3),
                                Unit::Rate,
                            )
                            .scale(peak),
                        ),
                        t.metric(
                            "Upload",
                            Trend::new(
                                d.recent.iter().map(|s| s.tx).collect(),
                                t.series(4),
                                Unit::Rate,
                            )
                            .scale(peak),
                        ),
                    ],
                ),
            )
            .child(t.dim(format!(
                "Shared scale up to {}   /   Includes virtual adapters",
                rate(peak)
            )));
        let selected = self
            .interface
            .filter(|id| f.adapters.iter().any(|a| a.id == *id));
        if selected.is_none() && !self.compare_interfaces {
            return root.child(self.adapter_list(d, f, t, cx));
        }
        let count = f.adapters.iter().filter(|a| a.connected).count();
        let mut tools = row().flex_wrap().child(
            t.control("adapter-back", false)
                .child(icon("\u{e72b}"))
                .child(if self.compare_interfaces && selected.is_some() {
                    "Back to comparison"
                } else {
                    "Back to adapters"
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.interface.take().is_none() {
                        this.compare_interfaces = false;
                    }
                    this.to_top();
                    cx.notify();
                })),
        );
        tools = tools.child(div().flex_1());
        if selected.is_none() && count > 0 && count < f.adapters.len() {
            tools = tools.child(
                t.button(
                    "all-interfaces",
                    if self.all_interfaces {
                        "Connected only"
                    } else {
                        "Show inactive"
                    },
                    self.all_interfaces,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.all_interfaces = !this.all_interfaces;
                    cx.notify();
                })),
            );
        }
        root = root.child(
            tools.child(
                t.button(
                    "ip-addresses",
                    if self.addresses {
                        "Hide IP addresses"
                    } else {
                        "Show IP addresses"
                    },
                    self.addresses,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.addresses = !this.addresses;
                    cx.notify()
                })),
            ),
        );
        let list: Vec<_> = f
            .adapters
            .iter()
            .filter(|a| {
                selected.map_or(a.connected || self.all_interfaces || count == 0, |id| {
                    a.id == id
                })
            })
            .collect();
        if list.is_empty() {
            return root.child(t.empty("Windows did not report any network interfaces."));
        }
        let columns = self.layout.columns(540., 2).min(list.len());
        let width = (self.layout.column_width(columns) * 0.28).clamp(130., 235.);
        let cards = list.into_iter().map(|a| {
            let id = a.id;
            let mut heading = row()
                .child(
                    title(&a.name)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .id(("adapter-title", id as usize))
                        .tooltip(t.hint(&a.name)),
                )
                .child(t.dim(a.kind))
                .child(t.tag(
                    if a.connected { "Connected" } else { "Inactive" },
                    if a.connected { t.accent } else { t.sub },
                ));
            if selected.is_none() {
                heading = heading.child(
                    t.button(("interface", id as usize), "Focus", false)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.interface = Some(id);
                            this.to_top();
                            cx.notify()
                        })),
                );
            }
            let mut card = t.panel().child(heading).child(t.dim(a.description.clone()));
            if let Some(wifi) = &a.wireless {
                card = card.child(t.dim(&wifi.detail).text_color(rgb(
                    if wifi.link.percent().is_some() {
                        t.accent
                    } else {
                        t.sub
                    },
                )));
            }
            let history = |i: usize| {
                d.network_history
                    .iter()
                    .map(|f| f.get(&a.id).and_then(|rates| rates[i]))
                    .collect::<Vec<_>>()
            };
            let series = [history(0), history(1)];
            let peak = series.iter().flatten().flatten().copied().reduce(f32::max);
            let directions = series.into_iter().enumerate().map(|(i, points)| {
                let name = ["Receive", "Send"][i];
                t.compact_trend(
                    name,
                    Trend::new(points, t.series(3 + i), Unit::Rate)
                        .scale(peak.unwrap_or(0.))
                        .height(if selected.is_some() {
                            100.
                        } else {
                            tokens::PLOT
                        }),
                )
            });
            let mut table = t.table(
                t.heading()
                    .child(text_cell("Measurement"))
                    .child(cell("Receive", width))
                    .child(cell("Send", width)),
            );
            let link =
                |i: usize| (a.connected && !matches!(a.link[i], 0 | u64::MAX)).then_some(a.link[i]);
            let directions_data = [0, 1].map(|i| {
                [
                    number(a.rate[i].map(|n| n * 8. / 1_000_000.), " Mbps"),
                    link(i).map_or_else(
                        || "N/A".into(),
                        |v| format!("{:.0} Mbps", v as f64 / 1_000_000.),
                    ),
                    percent(
                        a.rate[i]
                            .zip(link(i))
                            .map(|(n, speed)| 800. * n / speed as f32),
                    ),
                    number(a.packet_rate[i], ""),
                    bytes(a.totals[i] as f32),
                    a.packets[i].to_string(),
                    a.errors[i].to_string(),
                    a.discarded[i].to_string(),
                ]
            });
            for (i, label) in [
                "Throughput",
                "Link speed",
                "Link utilization",
                "Packets / sec",
                "Traffic",
                "Packets",
                "Errors",
                "Discards",
            ]
            .into_iter()
            .enumerate()
            {
                table = table.child(
                    t.table_row(i)
                        .child(text_cell(label).text_color(rgb(t.sub)))
                        .child(cell(&directions_data[0][i], width))
                        .child(cell(&directions_data[1][i], width)),
                );
            }
            card = card.child(t.grid(2, directions)).child(table).child(
                row()
                    .justify_between()
                    .child(t.dim(format!("MTU {}", a.mtu)))
                    .child(t.dim(format!("Chart peak {}", throughput(peak)))),
            );
            if self.addresses && !a.addresses.is_empty() {
                card = card.child(t.dim(a.addresses.clone()))
            }
            card
        });
        root.child(t.grid(columns, cards))
    }
}

#[cfg(test)]
mod tests {
    use super::core_series;
    #[test]
    fn physical_load_averages_only_sibling_threads() {
        let history = [
            vec![
                [Some(20.), Some(5.), Some(15.)],
                [Some(90.), None, None],
                [Some(40.), Some(14.), Some(26.)],
            ],
            vec![[Some(5.), None, None], [Some(60.), None, None]],
        ]
        .into();
        assert_eq!(core_series(&history, &[0, 2], 0), vec![Some(30.), None]);
        assert_eq!(core_series(&history, &[1], 0), vec![Some(90.), Some(60.)]);
        assert_eq!(core_series(&history, &[0, 2], 2), vec![Some(20.5), None]);
        assert_eq!(core_series(&history, &[0, 1], 1), vec![None, None]);
    }
}
