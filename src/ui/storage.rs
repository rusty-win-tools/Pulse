use super::*;
use details::number;
use monitor::{Data, Device, bytes, percent};
use std::collections::BTreeMap;

pub(super) fn disk_index<'a>(
    devices: impl Iterator<Item = u32>,
    names: impl Iterator<Item = &'a String>,
) -> BTreeMap<u32, &'a str> {
    let mut result: BTreeMap<_, _> = devices.map(|id| (id, "")).collect();
    for name in names {
        if let Some(n) = name.split_whitespace().next().and_then(|v| v.parse().ok()) {
            result.insert(n, name.as_str());
        }
    }
    result
}

struct Drive<'a> {
    id: u32,
    key: &'a str,
    device: Option<&'a Device>,
    letters: String,
    values: [Option<f32>; 10],
}

impl<'a> Drive<'a> {
    fn new(id: u32, key: &'a str, d: &'a Data, f: &Frame) -> Self {
        let device = d.devices.get(&id);
        let mut letters = key.split_whitespace().skip(1).collect::<Vec<_>>();
        if letters.is_empty()
            && let Some(disk) = device
        {
            letters.extend(
                disk.layout
                    .iter()
                    .map(|p| p.letter.as_str())
                    .filter(|s| !s.is_empty()),
            );
        }
        Self {
            id,
            key,
            device,
            letters: letters.join("  "),
            values: f.sensors.drives.get(key).copied().unwrap_or_default(),
        }
    }
    fn label(&self) -> String {
        format!("Disk {}    {}", self.id, self.letters)
            .trim_end()
            .to_owned()
    }
    fn series(&self, d: &Data, index: usize) -> Vec<Option<f32>> {
        d.disk_history
            .iter()
            .map(|frame| frame.get(self.key).and_then(|v| v[index]))
            .collect()
    }
    fn capacity(&self) -> String {
        self.device
            .filter(|disk| disk.size > 0)
            .map_or_else(|| "N/A".into(), |disk| bytes(disk.size as f32))
    }
    fn kind(&self) -> String {
        self.device
            .map(|disk| format!("{} {}", disk.media, disk.bus).trim().to_owned())
            .filter(|kind| !kind.is_empty())
            .unwrap_or_else(|| "N/A".into())
    }
    fn field(&self, read: fn(&Device) -> &str) -> &str {
        self.device
            .map(read)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("N/A")
    }
    fn health(&self, t: Theme) -> Div {
        let status = self.field(|d| &d.health);
        let color = match status {
            "Healthy" => t.accent,
            "Unhealthy" => t.danger,
            "Warning" => t.warning,
            _ => t.sub,
        };
        t.tag(status, color)
    }
}

fn volume_usage(total: u64, free: u64) -> Option<f32> {
    if total == 0 || free > total {
        return None;
    }
    Some(100. * (total - free) as f32 / total as f32)
}

fn volumes(d: &Data, t: Theme, selected: Option<&Drive<'_>>) -> Div {
    let mut list = d
        .volumes
        .iter()
        .filter(|(name, _, _)| {
            selected.is_none_or(|disk| {
                disk.letters.split_whitespace().any(|letter| {
                    name.get(..letter.len())
                        .is_some_and(|v| v.eq_ignore_ascii_case(letter))
                })
            })
        })
        .collect::<Vec<_>>();
    list.sort_unstable_by_key(|(name, _, _)| name);
    let panel = t.panel().child(t.section("Volumes", list.len()));
    if list.is_empty() {
        return panel.child(t.dim("No mounted volumes reported."));
    }
    let size = if t.large { 110. } else { 92. };
    let used_width = if t.large { 136. } else { 106. };
    let mut table = t.table(
        t.heading()
            .child(text_cell("Volume / file system"))
            .child(cell("Used", used_width))
            .child(cell("Free", size))
            .child(cell("Capacity", size)),
    );
    for (i, (name, total, free)) in list.into_iter().enumerate() {
        let used = volume_usage(*total, *free);
        let color = used.map_or(t.sub, |v| t.capacity(v));
        let mut usage = col()
            .w(px(used_width))
            .flex_shrink_0()
            .gap_1()
            .child(cell(percent(used), used_width).text_color(rgb(color)));
        if let Some(value) = used {
            usage = usage.child(t.gauge(color, value));
        }
        table = table.child(
            t.table_row(i)
                .h(px(t.scale.row + tokens::GAP))
                .child(text_cell(name))
                .child(usage)
                .child(cell(bytes(*free as f32), size))
                .child(cell(bytes(*total as f32), size)),
        );
    }
    panel.child(table)
}

fn partitions(disk: &Device, t: Theme) -> Div {
    let panel = t
        .panel()
        .child(t.section(format!("{} partitions", disk.style), disk.layout.len()));
    if disk.layout.is_empty() {
        return panel.child(t.dim("No partition layout reported."));
    }
    let mut strip = div()
        .flex()
        .w_full()
        .rounded(px(tokens::TAG_RADIUS))
        .overflow_hidden()
        .bg(rgb(t.line))
        .h(px(18.));
    let width = if t.large { 108. } else { 92. };
    let mut rows = t.table(
        t.heading()
            .child(text_cell("Partition / type"))
            .child(cell("File system", 90.))
            .child(cell("Free at scan", width))
            .child(cell("Formatted", width))
            .child(cell("Size", width)),
    );
    let mut cursor = 0;
    let mut formatted = 0;
    for (i, part) in disk.layout.iter().enumerate() {
        let color = t.series(i);
        let fraction = |n: u64| relative((n as f32 / disk.size.max(1) as f32).clamp(0., 1.));
        if part.offset > cursor {
            strip = strip.child(div().w(fraction(part.offset - cursor)));
        }
        strip = strip.child(div().w(fraction(part.size)).h_full().bg(rgb(color)));
        cursor = part.offset.saturating_add(part.size);
        let label = if part.letter.is_empty() {
            "No letter"
        } else {
            &part.letter
        };
        let format_bytes = |n: u64| {
            if part.formatted == 0 {
                "N/A".into()
            } else {
                bytes(n as f32)
            }
        };
        formatted += part.formatted;
        rows = rows.child(
            t.table_row(i)
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(tokens::TEXT_COLUMN))
                        .child(dot(color))
                        .child(text_cell(format!(
                            "{}   /   {label}    {}",
                            part.number, part.kind
                        ))),
                )
                .child(cell(
                    if part.filesystem.is_empty() {
                        "N/A"
                    } else {
                        &part.filesystem
                    },
                    90.,
                ))
                .child(cell(format_bytes(part.free), width))
                .child(cell(format_bytes(part.formatted), width))
                .child(cell(bytes(part.size as f32), width)),
        );
    }
    let mut result = panel.child(strip).child(rows);
    if formatted > 0 {
        result = result.child(t.stat("Recognized formatted capacity", bytes(formatted as f32)));
    }
    result
}

impl Dashboard {
    pub(super) fn disks(&self, d: &Data, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let disks = disk_index(d.devices.keys().copied(), f.sensors.drives.keys());
        let rescan = self.rescan(d.inventory.is_none(), t, cx);
        if disks.is_empty() {
            return t
                .stack()
                .child(
                    row()
                        .justify_between()
                        .child(title("Physical disks"))
                        .child(rescan),
                )
                .child(t.empty(if d.inventory.is_none() {
                    "Reading physical disk information..."
                } else {
                    "Physical drive information unavailable. Rescan hardware to try again."
                }))
                .child(volumes(d, t, None));
        }
        let selected = self.disk.filter(|id| disks.contains_key(id));
        let mut switch = t.segmented().child(
            t.segment(
                "all-disks",
                format!("All disks ({})", disks.len()),
                selected.is_none(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.disk = None;
                this.to_top();
                cx.notify()
            })),
        );
        for &id in disks.keys() {
            switch = switch.child(
                t.segment(
                    ("disk", id as usize),
                    format!("Disk {id}"),
                    selected == Some(id),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.disk = Some(id);
                    this.to_top();
                    cx.notify()
                })),
            );
        }
        let root = t.stack().child(
            row()
                .flex_wrap()
                .justify_between()
                .child(switch.min_w_0().max_w_full())
                .child(rescan),
        );
        if let Some(id) = selected {
            return root.child(self.drive_details(d, &Drive::new(id, disks[&id], d, f), t));
        }
        let c = &f.sensors;
        let peak = d
            .recent
            .iter()
            .flat_map(|s| [s.disk_read, s.disk_write])
            .flatten()
            .fold(0., f32::max);
        let metrics = t.grid(
            3,
            [
                t.metric(
                    "Average active time",
                    Trend::new(
                        d.recent.iter().map(|s| s.disk_average).collect(),
                        t.series(2),
                        Unit::Percent,
                    )
                    .note(format!("Queue length   {}", number(c.queue, ""))),
                ),
                t.metric(
                    "Total read",
                    Trend::new(
                        d.recent.iter().map(|s| s.disk_read).collect(),
                        t.series(0),
                        Unit::Rate,
                    )
                    .scale(peak)
                    .note(format!("All I/O   {}", number(c.iops, " IOPS"))),
                ),
                t.metric(
                    "Total write",
                    Trend::new(
                        d.recent.iter().map(|s| s.disk_write).collect(),
                        t.series(3),
                        Unit::Rate,
                    )
                    .scale(peak)
                    .note(format!("Avg response   {}", number(c.latency, " ms"))),
                ),
            ],
        );
        let drives = disks
            .into_iter()
            .map(|(id, key)| Drive::new(id, key, d, f))
            .collect::<Vec<_>>();
        let mut modes = t.segmented();
        for (hardware, label) in [(false, "Performance"), (true, "Hardware")] {
            modes = modes.child(
                t.segment(
                    ("disk-view", hardware as usize),
                    label,
                    self.disk_hardware == hardware,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.disk_hardware = hardware;
                    cx.notify();
                })),
            );
        }
        let table = if self.disk_hardware {
            self.disk_inventory(&drives, t, cx)
        } else {
            self.drive_table(d, &drives, t, cx)
        };
        root.child(metrics)
            .child(
                t.panel()
                    .child(
                        t.section("Physical disks", drives.len())
                            .child(div().flex_1())
                            .child(modes),
                    )
                    .child(table),
            )
            .child(t.grid(
                self.layout.columns(586., 2),
                [volumes(d, t, None), self.leaders(f, t, 2, cx)],
            ))
    }

    fn drive_row(&self, i: usize, id: u32, t: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        t.action_row(i, ("drive", id))
            .h(px(t.scale.detail_row()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.disk = Some(id);
                this.to_top();
                cx.notify();
            }))
    }

    fn disk_inventory(&self, drives: &[Drive<'_>], t: Theme, cx: &mut Context<Self>) -> Div {
        type Field = (&'static str, f32, f32, fn(&Device) -> &str);
        let wide = self.layout.body >= 1120.;
        let disk = if wide { 112. } else { 76. };
        let capacity = if wide { 112. } else { 92. };
        let health = if wide { 108. } else { 92. };
        let fields: [Field; 6] = [
            ("Media", if wide { 80. } else { 60. }, 0., |d| &d.media),
            ("Bus", if wide { 100. } else { 70. }, 0., |d| &d.bus),
            ("Firmware", 144., 1040., |d| &d.firmware),
            ("Partition style", 122., 1230., |d| &d.style),
            ("Role", 218., 1490., |d| &d.roles),
            ("Status", 112., 860., |d| &d.state),
        ];
        let visible = fields.iter().filter(|field| self.layout.body >= field.2);
        let mut heading = t
            .heading()
            .child(cell("Disk", disk).text_left())
            .child(text_cell("Model"));
        for &(label, width, _, _) in visible.clone() {
            heading = heading.child(cell(label, width).text_left());
        }
        let mut table = t.table(
            heading
                .child(cell("Capacity", capacity))
                .child(cell("Health", health).text_left())
                .child(div().w(px(20.)).flex_shrink_0()),
        );
        for (i, drive) in drives.iter().enumerate() {
            let model = drive.field(|d| &d.model);
            let mut line = self
                .drive_row(i, drive.id, t, cx)
                .child(
                    row()
                        .w(px(disk))
                        .flex_shrink_0()
                        .child(t.identity(format!("Disk {}", drive.id), &drive.letters)),
                )
                .child(
                    text_cell(model)
                        .font_weight(FontWeight::MEDIUM)
                        .id(("drive-model", drive.id))
                        .tooltip(t.hint(model)),
                );
            for &(_, width, _, read) in visible.clone() {
                line = line.child(
                    cell(drive.field(read), width)
                        .text_left()
                        .text_color(rgb(t.sub)),
                );
            }
            table = table.child(
                line.child(cell(drive.capacity(), capacity))
                    .child(row().w(px(health)).flex_shrink_0().child(drive.health(t)))
                    .child(icon("\u{e76c}").text_color(rgb(t.sub))),
            );
        }
        table
    }

    fn drive_table(&self, d: &Data, drives: &[Drive<'_>], t: Theme, cx: &mut Context<Self>) -> Div {
        let body = self.layout.body;
        let capacity = if t.large { 112. } else { 87. };
        let rates = if t.large { 126. } else { 102. };
        let active = if t.large { 76. } else { 64. };
        let fields = [
            (0, "Active", active, Unit::Percent, 0.),
            (1, "Read", rates, Unit::Rate, 0.),
            (2, "Write", rates, Unit::Rate, 0.),
            (
                3,
                "IOPS",
                if t.large { 88. } else { 74. },
                Unit::Number(""),
                800.,
            ),
            (4, "Response", rates, Unit::Number(" ms"), 945.),
            (5, "Queue", 72., Unit::Number(""), 1180.),
        ];
        let visible = fields.iter().filter(|field| body >= field.4);
        let spark = body >= 1070.;
        let kind = body >= 1240.;
        let health = body >= 1430.;
        let mut heading = t.heading().child(text_cell("Disk / model"));
        if kind {
            heading = heading.child(cell("Media / bus", 112.));
        }
        heading = heading.child(cell("Capacity", capacity));
        if spark {
            heading = heading.child(cell("Activity", 110.));
        }
        for &(_, label, width, _, _) in visible.clone() {
            heading = heading.child(cell(label, width));
        }
        if health {
            heading = heading.child(cell("Health", 96.));
        }
        let mut table = t.table(heading.child(div().w(px(20.)).flex_shrink_0()));
        for (i, drive) in drives.iter().enumerate() {
            let id = drive.id;
            let name = if kind {
                drive.label()
            } else {
                format!("{}    {}", drive.label(), drive.kind())
            };
            let model = drive.field(|d| &d.model);
            let mut line =
                self.drive_row(i, id, t, cx)
                    .child(t.named_cell(("drive-model", id), &name, model));
            if kind {
                line = line.child(cell(drive.kind(), 112.).text_color(rgb(t.sub)));
            }
            line = line.child(cell(drive.capacity(), capacity));
            if spark {
                line = line.child(
                    div().w(px(110.)).flex_shrink_0().child(
                        t.plot(
                            Trend::new(drive.series(d, 0), t.series(2), Unit::Percent)
                                .height(tokens::SPARK),
                        ),
                    ),
                );
            }
            for &(index, _, width, unit, _) in visible.clone() {
                let value = drive.values[index];
                let color = match (index, value) {
                    (_, None) => t.sub,
                    (0, Some(used)) if used >= 80. => t.capacity(used),
                    (0, _) => t.series(2),
                    (1, _) => t.series(0),
                    (2, _) => t.series(3),
                    _ => t.ink,
                };
                line = line.child(cell(unit.format(value), width).text_color(rgb(color)));
            }
            if health {
                line = line.child(
                    row()
                        .w(px(96.))
                        .flex_shrink_0()
                        .justify_end()
                        .child(drive.health(t)),
                );
            }
            table = table.child(line.child(icon("\u{e76c}").text_color(rgb(t.sub))));
        }
        table
    }

    fn drive_details(&self, d: &Data, drive: &Drive<'_>, t: Theme) -> Div {
        let mut heading = row()
            .flex_wrap()
            .child(title(drive.label()))
            .child(t.tag(drive.kind(), t.series(2)))
            .child(t.tag(drive.capacity(), t.sub));
        if drive.device.is_some() {
            heading = heading
                .child(div().flex_1())
                .child(t.label(drive.field(|d| &d.model)))
                .child(t.dim(drive.field(|d| &d.state)))
                .child(drive.health(t));
        }
        let mut root = t.stack().child(heading);
        if drive.key.is_empty() {
            root = root.child(t.empty("No performance counters for this disk."));
        } else {
            let values = drive.values;
            let read = drive.series(d, 1);
            let write = drive.series(d, 2);
            let peak = read
                .iter()
                .chain(&write)
                .flatten()
                .copied()
                .fold(0., f32::max);
            root = root.child(
                t.grid(
                    3,
                    [
                        t.metric(
                            "Active time",
                            Trend::new(drive.series(d, 0), t.series(2), Unit::Percent),
                        ),
                        t.metric(
                            "Read",
                            Trend::new(read, t.series(0), Unit::Rate)
                                .scale(peak)
                                .note(number(values[6], " reads/s")),
                        ),
                        t.metric(
                            "Write",
                            Trend::new(write, t.series(3), Unit::Rate)
                                .scale(peak)
                                .note(number(values[7], " writes/s")),
                        ),
                        t.metric(
                            "Transfers",
                            Trend::new(drive.series(d, 3), t.series(4), Unit::Number(" IOPS")),
                        ),
                        t.metric(
                            "Response time",
                            Trend::new(drive.series(d, 4), t.series(1), Unit::Number(" ms")),
                        ),
                        t.metric(
                            "Queue length",
                            Trend::new(drive.series(d, 5), t.series(2), Unit::Number("")),
                        ),
                    ],
                ),
            );
        }
        let mut facts = vec![
            t.stat("Read latency", number(drive.values[8], " ms")),
            t.stat("Write latency", number(drive.values[9], " ms")),
        ];
        if let Some(disk) = drive.device {
            for (label, value) in [
                ("Model", &disk.model),
                ("Media", &disk.media),
                ("Bus", &disk.bus),
                ("Logical / physical sector", &disk.sectors),
                ("Firmware", &disk.firmware),
                ("Roles", &disk.roles),
                ("Reliability at scan", &disk.reliability),
            ] {
                if !value.is_empty() {
                    facts.push(t.stat(label, value));
                }
            }
        }
        let details = t
            .panel()
            .child(title("Drive details"))
            .child(t.properties(1, facts));
        root = root.child(t.grid(
            self.layout.columns(570., 2),
            [details, volumes(d, t, Some(drive))],
        ));
        if let Some(disk) = drive.device {
            root = root.child(partitions(disk, t));
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{disk_index, volume_usage};
    #[test]
    fn preserves_unlettered_offline_and_counter_only_disks() {
        let names = ["0 D:".to_string(), "3".into(), "10 E: F:".into()];
        let disks = disk_index([0, 1, 3].into_iter(), names.iter());
        assert_eq!(disks.len(), 4);
        assert_eq!(disks[&1], "");
        assert_eq!(disks[&3], "3");
        assert_eq!(disks[&10], "10 E: F:");
    }
    #[test]
    fn volume_meter_distinguishes_empty_from_unavailable() {
        assert_eq!(volume_usage(0, 0), None);
        assert_eq!(volume_usage(20, 25), None);
        assert_eq!(volume_usage(20, 20), Some(0.));
        assert_eq!(volume_usage(20, 5), Some(75.));
    }
}
