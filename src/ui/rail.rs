use super::*;
use monitor::throughput;

enum Target {
    Page(usize),
    Gpu(usize, String),
    Drive(u32),
    Interface(u64),
}

pub(super) fn brand(color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut path = PathBuilder::stroke(px(2.4));
            let p = |x, y| point(bounds.left() + px(x), bounds.top() + px(y));
            path.move_to(p(0., 14.));
            for (x, y) in [(7., 14.), (11., 3.), (17., 24.), (21., 14.), (28., 14.)] {
                path.line_to(p(x, y));
            }
            if let Ok(line) = path.build() {
                window.paint_path(line, rgb(color))
            }
        },
    )
    .size(px(28.))
}

fn save_preference(name: &str, enabled: bool) {
    let path = history::directory().join(name);
    if enabled {
        let _ = std::fs::write(path, []);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

impl Theme {
    fn nav_item(
        self,
        id: impl Into<ElementId>,
        glyph: &'static str,
        label: &'static str,
        active: bool,
        collapsed: bool,
    ) -> Stateful<Div> {
        let item = self.control(id, active).child(icon(glyph));
        if collapsed {
            item.px_0().tooltip(self.hint(label))
        } else {
            item.justify_start().px(px(tokens::COLUMN_GAP)).child(label)
        }
    }
}

impl Dashboard {
    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.nav_collapsed = !self.nav_collapsed;
        save_preference("icon-rail", self.nav_collapsed);
        cx.notify();
    }

    pub(super) fn navigation(
        &self,
        f: &Frame,
        t: Theme,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = height < px(if t.large { 960. } else { 860. });
        let collapsed = self.nav_collapsed;
        let mut header = if collapsed {
            col()
                .items_center()
                .gap(px(tokens::SPACE))
                .child(brand(t.accent))
        } else {
            row()
                .pl(px(tokens::SPACE))
                .text_size(px(t.scale.heading))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(t.accent))
                .child(brand(t.accent))
                .child("Pulse")
                .child(div().flex_1().min_w_0())
        }
        .flex_shrink_0()
        .justify_center();
        let (chevron, hint) = if collapsed {
            ("\u{e76c}", "Expand sidebar (Ctrl+B)")
        } else {
            ("\u{e76b}", "Collapse sidebar (Ctrl+B)")
        };
        header = header.child(
            t.control("toggle-sidebar", false)
                .w(px(t.scale.control))
                .px_0()
                .tooltip(t.hint(hint))
                .child(icon(chevron))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
        );
        let mut nav = col()
            .id("sidebar")
            .overflow_y_scroll()
            .track_scroll(&self.nav_scroll)
            .flex_1()
            .min_h_0()
            .gap(px(if compact { 1. } else { tokens::SPACE }))
            .px(px(tokens::GAP));
        let symbols = [
            "\u{e80f}", "\u{e9d9}", "\u{e81c}", "\u{e7e8}", "\u{e945}", "\u{e950}", "\u{e964}",
            "\u{e7f4}", "\u{eda2}", "\u{e968}", "\u{e823}", "\u{e716}", "\u{e713}", "\u{e9d5}",
            "\u{e8ef}",
        ];
        for i in [0usize, 1, 13, 2, 10, ai::TAB, 3, 11, 12, 5, 6, 7, 8, 9, 4] {
            if collapsed && i == 5 {
                nav = nav.child(t.divider().my(px(tokens::COLUMN_GAP)));
            } else if !collapsed && matches!(i, 0 | 5) {
                nav = nav.child(
                    t.caption(if i == 0 { "WORKSPACE" } else { "HARDWARE" })
                        .font_weight(FontWeight::SEMIBOLD)
                        .px(px(tokens::COLUMN_GAP))
                        .pt(px(if i == 0 { 0. } else { tokens::COLUMN_GAP }))
                        .pb(px(tokens::SPACE))
                        .flex_shrink_0(),
                );
            }
            let active = self.tab == i;
            let mut item = t
                .nav_item(("tab", i), symbols[i], TABS[i], active, collapsed)
                .h(px(if compact { 32. } else { t.scale.row }))
                .bg(rgb(if active { t.hover } else { t.panel }))
                .border_color(rgb(if active {
                    tint(t.hover, t.accent, 0.24)
                } else {
                    t.panel
                }))
                .hover(move |s| s.bg(rgb(if active { t.hover } else { t.surface })));
            if !collapsed
                && let Some(index) = [5, 6, 8, 7, 9].iter().position(|&tab| tab == i)
                && (index != 4 || self.layout.nav >= 210.)
            {
                let sample = values(&f.sample)[index];
                let value = if index == 4 {
                    throughput(sample)
                } else {
                    sample.map_or_else(|| "N/A".into(), |n| format!("{n:.0}%"))
                };
                item = item
                    .child(div().flex_1())
                    .child(t.caption(value).text_color(rgb(t.series(index))));
            }
            nav = nav.child(item.on_click(cx.listener(move |this, _, _, cx| {
                this.navigate(i);
                cx.notify()
            })));
        }
        let footer = col()
            .flex_shrink_0()
            .gap(px(tokens::SPACE))
            .child(
                t.nav_item("mini", "\u{e8a7}", "Float monitor", false, collapsed)
                    .on_click(cx.listener(|this, _, _, cx| {
                        crate::open(cx, this.data.clone(), true, this.light)
                    })),
            )
            .child(
                t.nav_item(
                    "theme",
                    if t.light { "\u{e708}" } else { "\u{e706}" },
                    if t.light { "Dark theme" } else { "Light theme" },
                    false,
                    collapsed,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.light = !this.light;
                    titlebar(window, this.light);
                    save_preference("light", this.light);
                    cx.notify()
                })),
            );
        col()
            .relative()
            .w(px(self.layout.nav))
            .flex_shrink_0()
            .bg(rgb(t.panel))
            .border_r_1()
            .border_color(rgb(t.line))
            .child(header.p(px(tokens::GAP)))
            .child(nav)
            .child(footer.p(px(tokens::GAP)))
            .child(scrollbar(t, self.nav_scroll.clone(), &self.nav_drag))
    }

    pub(super) fn live_panel(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut rail = col()
            .id("telemetry")
            .overflow_y_scroll()
            .track_scroll(&self.rail_scroll)
            .min_h_0()
            .flex_1()
            .border_l_1()
            .border_color(rgb(t.line))
            .bg(rgb(t.panel))
            .p_3()
            .gap_2()
            .child(
                row()
                    .px_2()
                    .py_2()
                    .child(dot(t.accent))
                    .child(title("Live panel")),
            );
        let d = self.data.lock().unwrap();
        let columns = self.layout.rail_columns();
        let cards = |items: Vec<Stateful<Div>>| {
            t.grid(columns.min(items.len()), items)
                .gap_y(px(tokens::COLUMN_GAP))
        };
        let tile = |name: String, points: Vec<Option<f32>>, index: usize, target: Target| {
            let color = t.series(index);
            let id = match target {
                Target::Page(tab) => ("live", tab),
                Target::Gpu(i, _) => ("live-gpu", i),
                Target::Drive(id) => ("live-disk", id as usize),
                Target::Interface(id) => ("live-net", id as usize),
            };
            let unit = if index == 4 {
                Unit::Rate
            } else {
                Unit::Percent
            };
            let height = if columns == 2 {
                tokens::PLOT
            } else {
                tokens::SPARK
            };
            t.inset_panel()
                .id(id)
                .cursor_pointer()
                .hover(move |s| s.bg(rgb(t.hover)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match target {
                        Target::Page(tab) => this.navigate(tab),
                        Target::Gpu(_, ref key) => {
                            this.navigate(7);
                            this.gpu = Some(key.clone());
                        }
                        Target::Drive(id) => {
                            this.navigate(8);
                            this.disk = Some(id);
                        }
                        Target::Interface(id) => {
                            this.navigate(9);
                            this.interface = Some(id);
                        }
                    }
                    cx.notify()
                }))
                .child(t.compact_trend(name, Trend::new(points, color, unit).height(height)))
        };
        let mut system = Vec::new();
        for (index, tab) in [(0, 5), (1, 6)] {
            let details = if index == 0 {
                f.sensors.frequency.map_or_else(
                    || format!("{} LP", f.cores.len()),
                    |mhz| format!("{} LP    /    {:.2} GHz", f.cores.len(), mhz / 1000.),
                )
            } else {
                f.memory.clone()
            };
            system.push(
                tile(
                    RESOURCES[index].to_owned(),
                    d.recent
                        .iter()
                        .map(|sample| values(sample)[index])
                        .collect(),
                    index,
                    Target::Page(tab),
                )
                .child(t.dim(details).truncate()),
            );
        }
        rail = rail.child(cards(system));
        let mut gpus = Vec::new();
        if f.boards.is_empty() {
            gpus.push(tile(
                "GPU".into(),
                d.recent.iter().map(|s| s.gpu).collect(),
                3,
                Target::Page(7),
            ));
        }
        for (i, board) in f.boards.iter().enumerate() {
            let prefix = format!("{}_phys_", board.key);
            let points: Vec<_> = d
                .gpu_history
                .iter()
                .map(|s| {
                    s.engines
                        .iter()
                        .filter(|(k, _)| k.starts_with(&prefix))
                        .map(|(_, v)| *v)
                        .reduce(f32::max)
                })
                .collect();
            let label = board
                .temperature
                .map_or_else(|| format!("GPU {i}"), |v| format!("GPU {i}   {v:.0} °C"));
            gpus.push(
                tile(label, points, 3, Target::Gpu(i, board.key.clone()))
                    .child(t.dim(board.name.clone()).truncate()),
            );
        }
        rail = rail.child(cards(gpus));
        let mut disks = Vec::new();
        for (id, name) in
            super::storage::disk_index(d.devices.keys().copied(), f.sensors.drives.keys())
        {
            let kind = d
                .devices
                .get(&id)
                .map(|disk| format!("{} {}", disk.media, disk.bus))
                .unwrap_or_default();
            let label = if name.is_empty() {
                format!("Disk {id}")
            } else {
                format!("Disk {name}")
            };
            let points: Vec<_> = d
                .disk_history
                .iter()
                .map(|s| s.get(name).and_then(|v| v[0]))
                .collect();
            let mut disk = tile(format!("{label}   {kind}"), points, 2, Target::Drive(id));
            if columns == 2 {
                let counters = f.sensors.drives.get(name);
                disk = disk.child(t.caption(format!(
                    "Read {}   Write {}",
                    throughput(counters.and_then(|v| v[1])),
                    throughput(counters.and_then(|v| v[2])),
                )));
            }
            disks.push(disk);
        }
        if !disks.is_empty() {
            rail = rail
                .child(t.caption("PHYSICAL DISKS").px_2().pt_1())
                .child(cards(disks));
        }
        let mut interfaces = Vec::new();
        for a in f.adapters.iter().filter(|a| a.connected) {
            let points = d
                .network_history
                .iter()
                .map(|s| s.get(&a.id).and_then(|v| Some(v[0]? + v[1]?)))
                .collect();
            interfaces.push(
                tile(a.name.clone(), points, 4, Target::Interface(a.id)).child(
                    t.caption(format!(
                        "In {}   Out {}",
                        throughput(a.rate[0]),
                        throughput(a.rate[1])
                    ))
                    .truncate(),
                ),
            );
        }
        if !interfaces.is_empty() {
            rail = rail
                .child(t.caption("CONNECTED INTERFACES").px_2().pt_1())
                .child(cards(interfaces));
        }
        rail
    }
}
