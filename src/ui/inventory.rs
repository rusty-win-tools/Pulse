use super::*;
use crate::desktop::Inventory;

fn reported(text: &str) -> &str {
    if text.trim().is_empty() { "N/A" } else { text }
}

fn memory_hardware(mut card: Div, scan: &Inventory, t: Theme, width: f32) -> Div {
    if !scan.modules.is_empty() {
        let separate_part = width >= 760.;
        let capacity = if t.large { 100. } else { 88. };
        let speed = if t.large { 154. } else { 140. };
        let kind = if t.large { 132. } else { 114. };
        let mut heading = t.heading().child(text_cell("Slot"));
        if separate_part {
            heading = heading.child(text_cell("Part number"));
        }
        let mut table = t.table(
            heading
                .child(cell("Type", kind).text_left())
                .child(cell("Capacity", capacity))
                .child(cell("Speed", speed)),
        );
        for (i, m) in scan.modules.iter().enumerate() {
            let detail = if separate_part {
                m.manufacturer.clone()
            } else {
                format!("{} {}", m.manufacturer, m.part).trim().to_owned()
            };
            let mut line = t
                .table_row(i)
                .h(px(t.scale.detail_row()))
                .child(t.named_cell(("slot", i), reported(&m.slot), &detail));
            if separate_part {
                line = line.child(
                    text_cell(reported(&m.part))
                        .id(("part", i))
                        .tooltip(t.hint(reported(&m.part))),
                );
            }
            table = table.child(
                line.child(cell(reported(&m.kind), kind).text_left())
                    .child(cell(
                        Unit::Bytes.format((m.capacity > 0).then_some(m.capacity as f32)),
                        capacity,
                    ))
                    .child(cell(&m.speed, speed)),
            );
        }
        card = card.child(table);
    }
    if !scan.page_files.is_empty() {
        let size = if t.large { 110. } else { 96. };
        let mut table = t.table(
            t.heading()
                .child(text_cell("Page file at scan"))
                .child(cell("Used", size))
                .child(cell("Peak", size))
                .child(cell("Allocated", size)),
        );
        for (i, file) in scan.page_files.iter().enumerate() {
            table = table.child(
                t.table_row(i)
                    .child(
                        text_cell(&file.name)
                            .id(("pagefile", i))
                            .tooltip(t.hint(&file.name)),
                    )
                    .child(cell(format!("{} MiB", file.used), size))
                    .child(cell(format!("{} MiB", file.peak), size))
                    .child(cell(format!("{} MiB", file.capacity), size)),
            );
        }
        card = card.child(table);
    }
    card
}

fn display_hardware(scan: &Inventory, t: Theme, width: f32) -> Div {
    let driver = if t.large { 155. } else { 138. };
    let date = if t.large { 110. } else { 100. };
    let mode = width >= 760.;
    let mut heading = t.heading().child(text_cell("Adapter"));
    if mode {
        heading = heading
            .child(cell("Resolution", 140.))
            .child(cell("Refresh", 90.));
    }
    let mut table = t.table(
        heading
            .child(cell("Driver", driver))
            .child(cell("Released", date)),
    );
    for (i, display) in scan.displays.iter().enumerate() {
        let detail = if mode || display.mode.is_empty() {
            String::new()
        } else {
            format!("{}   {}", display.mode, display.refresh)
        };
        let mut line = t
            .table_row(i)
            .h(px(t.scale.detail_row()))
            .child(t.named_cell(("display", i), reported(&display.name), &detail));
        if mode {
            line = line
                .child(cell(reported(&display.mode), 140.))
                .child(cell(reported(&display.refresh), 90.));
        }
        table = table.child(
            line.child(cell(reported(&display.driver), driver))
                .child(cell(reported(&display.date), date)),
        );
    }
    table
}

impl Dashboard {
    pub(super) fn rescan(&self, scanning: bool, t: Theme, cx: &mut Context<Self>) -> Div {
        if scanning {
            return row()
                .h(px(t.scale.control))
                .child(t.dim("Scanning hardware..."));
        }
        row().child(
            t.control("rescan", false)
                .child(icon("\u{e72c}"))
                .child("Rescan")
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.data.lock().unwrap().inventory.take().is_some() {
                        crate::desktop::inventory(this.data.clone());
                        cx.notify();
                    }
                })),
        )
    }

    pub(super) fn supporting_panels(
        &self,
        f: &Frame,
        t: Theme,
        metric: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let columns = self.layout.columns(620., 2);
        t.grid(
            columns,
            [
                self.hardware(t, columns, cx),
                self.leaders(f, t, metric, cx),
            ],
        )
    }

    pub(super) fn hardware(&self, t: Theme, columns: usize, cx: &mut Context<Self>) -> Div {
        let d = self.data.lock().unwrap();
        let width = self.layout.column_width(columns);
        let heading = match self.tab {
            5 => "Processor and system",
            6 => "Memory hardware",
            7 => "Display drivers",
            _ => "Battery hardware",
        };
        let mut card = t.panel().child(
            row()
                .justify_between()
                .child(title(heading))
                .child(self.rescan(d.inventory.is_none(), t, cx)),
        );
        let Some(scan) = &d.inventory else {
            return card;
        };
        let facts: Vec<_> = scan
            .facts
            .iter()
            .filter(|(tab, _, _)| *tab == self.tab)
            .map(|(_, name, value)| t.stat(name, value))
            .collect();
        if !facts.is_empty() {
            card = card.child(t.properties(if width >= 1020. { 2 } else { 1 }, facts));
        } else if !(self.tab == 6 && (!scan.modules.is_empty() || !scan.page_files.is_empty())
            || self.tab == 7 && !scan.displays.is_empty())
        {
            return card.child(t.dim("No additional hardware details reported by Windows."));
        }
        match self.tab {
            6 => memory_hardware(card, scan, t, width),
            7 if !scan.displays.is_empty() => card.child(display_hardware(scan, t, width)),
            _ => card,
        }
    }
}
