use super::*;
use crate::network::Link;

#[derive(Default)]
pub(super) struct View {
    pub open: bool,
    adapter: Option<u64>,
    short: bool,
}

impl Dashboard {
    pub(super) fn network_modes(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let mut tabs = t.segmented();
        let preferred = f
            .adapters
            .iter()
            .filter(|a| a.wireless.is_some())
            .max_by_key(|a| {
                (
                    self.interface == Some(a.id),
                    a.wireless
                        .as_ref()
                        .is_some_and(|w| w.link.percent().is_some()),
                    a.connected,
                    a.hardware,
                )
            })
            .map(|a| a.id);
        for (open, label) in [(false, "Traffic"), (true, "Wi-Fi & calls")] {
            tabs = tabs.child(
                t.segment(
                    ("network-mode", open as usize),
                    label,
                    self.calls.open == open,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if open && !this.calls.open {
                        this.calls.adapter = preferred;
                    }
                    this.calls.open = open;
                    this.to_top();
                    cx.notify();
                })),
            );
        }
        let mut line = row().child(tabs).child(div().flex_1());
        if self.calls.open {
            let mut span = t.segmented();
            for (short, label) in [(true, "2 min"), (false, "15 min")] {
                span = span.child(
                    t.segment(
                        ("call-span", short as usize),
                        label,
                        self.calls.short == short,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.calls.short = short;
                        cx.notify();
                    })),
                );
            }
            line = line.child(span);
        }
        line
    }

    pub(super) fn call_quality(
        &self,
        d: &monitor::Data,
        f: &Frame,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let adapters: Vec<_> = f
            .adapters
            .iter()
            .filter_map(|a| Some((a, a.wireless.as_ref()?)))
            .collect();
        if adapters.is_empty() {
            return t.empty("No Wi-Fi adapter reported by Windows. Ethernet and VPN traffic do not measure wireless link quality.");
        }
        let selection = adapters
            .iter()
            .find(|(a, _)| self.calls.adapter.is_none_or(|id| id == a.id));
        let mut root = t.stack();
        if adapters.len() > 1 || selection.is_none() {
            let mut picker = row().flex_wrap().child(t.label("Wi-Fi adapter"));
            for (a, _) in &adapters {
                let id = a.id;
                picker = picker.child(
                    t.button(
                        ("call-adapter", id as usize),
                        &a.name,
                        selection.is_some_and(|(a, _)| a.id == id),
                    )
                    .max_w(px(320.))
                    .truncate()
                    .tooltip(t.hint(&a.name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.calls.adapter = Some(id);
                        cx.notify();
                    })),
                );
            }
            root = root.child(picker);
        }
        let Some(&(adapter, wifi)) = selection else {
            return root.child(t.empty(
                "The selected adapter is no longer available. Choose another Wi-Fi adapter above.",
            ));
        };
        let points = d
            .calls
            .recent(adapter.id, if self.calls.short { 2 } else { 15 });
        if !points.iter().any(|p| p.link.percent().is_some()) {
            return root.child(t.panel()
                .child(title(&adapter.name))
                .child(t.dim(&wifi.detail))
                .child(t.caption("No measured link in this interval. Pulse only uses the current connection; it never scans or sends test traffic.")));
        }
        let drops: Vec<_> = points
            .windows(2)
            .enumerate()
            .filter_map(|(i, pair)| Some((i + 1, pair[1].drop_from(pair[0])?, pair[1])))
            .collect();
        let marks: Vec<_> = drops
            .iter()
            .filter_map(|(i, _, p)| p.pressure().map(|_| *i))
            .collect();
        let mut chart = t
            .panel()
            .child(
                row()
                    .child(title(&adapter.name).min_w_0().truncate())
                    .child(div().flex_1())
                    .child(t.tag(
                        format!("{} drops   /   {} with high load", drops.len(), marks.len()),
                        if marks.is_empty() { t.sub } else { t.warning },
                    )),
            )
            .child(
                t.dim(&wifi.detail)
                    .text_color(rgb(if wifi.link.percent().is_some() {
                        t.accent
                    } else {
                        t.sub
                    })),
            );
        for (i, (name, color)) in [
            ("Wi-Fi link quality", t.series(3)),
            ("CPU utilization", t.series(0)),
            ("Physical memory in use", t.series(1)),
        ]
        .into_iter()
        .enumerate()
        {
            let data = points
                .iter()
                .map(|p| match i {
                    0 => p.link.percent().map(f32::from),
                    1 => p.cpu,
                    _ => p.memory,
                })
                .collect();
            chart = chart
                .child(t.compact_trend(name, Trend::new(data, color, Unit::Percent).marks(&marks)));
        }
        if let (Some(first), Some(last)) = (points.first(), points.last()) {
            chart = chart.child(
                row()
                    .justify_between()
                    .child(t.caption(time(first.at)))
                    .child(t.caption("0–100%   /   By sample, about 2 s apart"))
                    .child(t.caption(time(last.at))),
            );
        }
        root = root.child(chart.child(t.dim(
            "Vertical marks show a drop alongside CPU ≥85% or memory ≥90%. Gaps are missing readings. Timing alone does not identify a cause.",
        )));
        let mut events = t.panel().child(title("Recent drops")).child(t.dim(
            "A fall of at least 15 percentage points between readings or a reported disconnect. Last eight shown; this is not a measure of call latency or packet loss.",
        ));
        if !drops.is_empty() {
            let mut table = t.table(
                t.heading()
                    .child(text_cell("Time"))
                    .child(cell("Wi-Fi", 144.))
                    .child(cell("CPU", 72.))
                    .child(cell("Memory", 86.))
                    .child(cell("High load", 140.)),
            );
            for (i, (_, before, p)) in drops.iter().rev().take(8).enumerate() {
                let change = match p.link {
                    Link::Signal(now) => format!("{before}% → {now}%"),
                    _ => format!("{before}% → offline"),
                };
                table = table.child(
                    t.table_row(i)
                        .child(text_cell(time(p.at)))
                        .child(cell(change, 144.))
                        .child(cell(monitor::percent(p.cpu), 72.))
                        .child(cell(monitor::percent(p.memory), 86.))
                        .child(cell(p.pressure().unwrap_or("—"), 140.).text_color(rgb(
                            if p.pressure().is_some() {
                                t.warning
                            } else {
                                t.sub
                            },
                        ))),
                );
            }
            events = events.child(table);
        } else {
            events = events.child(t.dim("No qualifying drops in the available samples."));
        }
        root.child(events)
    }
}
