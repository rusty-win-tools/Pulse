use super::*;

impl Dashboard {
    pub(super) fn overview(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let s = &f.sample;
        let (label, detail) = history::diagnosis(s);
        let d = self.data.lock().unwrap();
        let recent = |i: usize| d.recent.iter().map(|v| values(v)[i]).collect::<Vec<_>>();
        let cards = RESOURCES.iter().enumerate().map(|(i, name)| {
            let note = match i {
                0 => f.sensors.frequency.map_or_else(
                    || format!("{} logical processors", f.cores.len()),
                    |mhz| format!("{} LP   /   {:.2} GHz", f.cores.len(), mhz / 1000.),
                ),
                1 => f.memory.clone(),
                2 => s.busiest_disk.as_ref().map_or_else(
                    || "Average active time".into(),
                    |disk| format!("Busiest: {disk}"),
                ),
                _ => s.gpu_temperature.map_or_else(
                    || "Busiest engine".into(),
                    |v| format!("{v:.1} °C   /   Hottest GPU"),
                ),
            };
            let color = t.series(i);
            let height = if self.layout.body >= 1100. {
                96.
            } else {
                tokens::PLOT
            };
            t.metric(
                name,
                Trend::new(recent(i), color, Unit::Percent)
                    .height(height)
                    .note(note),
            )
            .id(("overview", i))
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(color)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.navigate([5, 6, 8, 7][i]);
                cx.notify()
            }))
        });
        let cards = t.grid(self.layout.resource_columns(), cards);
        let net = recent(4);
        drop(d);
        let color = if label == "No obvious bottleneck" {
            t.accent
        } else {
            t.warning
        };
        let diagnosis = t
            .glow(color)
            .gap_1()
            .child(
                row()
                    .child(dot(color))
                    .child(title(label).text_color(rgb(color))),
            )
            .child(t.dim(detail));
        let mut heat = col().gap_1();
        let columns = self.layout.columns(10., 64);
        for chunk in f.cores.chunks(columns) {
            let mut strip = row().gap_1();
            for &v in chunk {
                let color = t.capacity(v);
                strip = strip.child(div().flex_1().h(px(16.)).rounded(px(tokens::SPACE)).bg(rgb(
                    tint(t.line, color, 0.15 + 0.85 * v.clamp(0., 100.) / 100.),
                )));
            }
            if f.cores.len() > columns {
                for _ in chunk.len()..columns {
                    strip = strip.child(div().flex_1());
                }
            }
            heat = heat.child(strip);
        }
        let cores = t
            .panel()
            .id("coremap")
            .cursor_pointer()
            .hover(move |s| s.border_color(rgb(t.accent)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.navigate(5);
                cx.notify()
            }))
            .child(
                row()
                    .child(title(&f.processor).flex_1().min_w_0().truncate())
                    .child(t.dim(format!("{} logical processors", f.cores.len())))
                    .child(icon("\u{e76c}")),
            )
            .child(heat);
        let list = t
            .panel()
            .child(
                row().child(title("Highest CPU usage").flex_1()).child(
                    t.button("all", format!("All {} processes", f.tasks.len()), false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.navigate(1);
                            cx.notify()
                        })),
                ),
            )
            .child(self.task_table(t, f.tasks.iter().take(5), &[1, 0], cx));
        let network = t
            .glow(t.series(4))
            .child(
                row().child(title("Network").flex_1()).child(
                    t.button("network", "All interfaces", false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.navigate(9);
                            cx.notify()
                        })),
                ),
            )
            .child(t.grid(
                2,
                [
                    t.fact("Download", monitor::throughput(s.rx)),
                    t.fact("Upload", monitor::throughput(s.tx)),
                ],
            ))
            .child(
                t.plot(Trend::new(net, t.series(4), Unit::Rate).height(if t.large {
                    165.
                } else {
                    122.
                })),
            )
            .child(t.dim("Combined adapter throughput"));
        t.stack()
            .child(cards)
            .child(diagnosis)
            .child(cores)
            .child(t.grid(self.layout.columns(446., 2), [list, network]))
    }

    pub(super) fn mini(&self, f: &Frame, t: Theme) -> Div {
        let mut root = col().p(px(tokens::GAP)).gap_2();
        for (i, name) in RESOURCES.iter().enumerate() {
            let v = values(&f.sample)[i];
            root = root.child(
                row()
                    .child(dot(t.series(i)))
                    .child(t.label(*name).w(px(56.)))
                    .child(
                        div()
                            .flex_1()
                            .child(t.gauge(t.series(i), v.unwrap_or_default())),
                    )
                    .child(cell(monitor::percent(v), 60.)),
            );
        }
        root.child(t.divider()).child(t.grid(
            2,
            [
                t.fact("Download", monitor::throughput(f.sample.rx)),
                t.fact("Upload", monitor::throughput(f.sample.tx)),
            ],
        ))
    }
}
