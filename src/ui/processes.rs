use super::*;
use apps::{RowKey, Target};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Group(usize, bool),
    Child(usize),
    Task(usize),
}

impl Entry {
    fn data(self, frame: &Frame) -> &Process {
        match self {
            Self::Group(i, _) => &frame.apps[i],
            Self::Child(i) | Self::Task(i) => &frame.tasks[i],
        }
    }
    fn key(self, frame: &Frame) -> RowKey {
        let p = self.data(frame);
        if matches!(self, Self::Group(..)) {
            RowKey::Group(p.name.to_lowercase())
        } else {
            RowKey::Task(p.pid, p.started)
        }
    }
    fn target(self, frame: &Arc<Frame>) -> Target {
        let p = self.data(frame);
        if matches!(self, Self::Group(..)) {
            Target::Group(p.name.clone(), p.count, frame.clone())
        } else {
            Target::task(p)
        }
    }
}

struct Listing<'a> {
    grouped: bool,
    expanded: &'a HashSet<String>,
    session: Option<u32>,
    query: String,
    exact: bool,
    sort: usize,
    ascending: bool,
}

impl Listing<'_> {
    fn rows(&self, frame: &Frame) -> Vec<Entry> {
        let grouped = self.grouped && self.session.is_none();
        let source = if grouped { &frame.apps } else { &frame.tasks };
        let mut indices = source
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                if self.session.is_some_and(|id| p.session != Some(id)) {
                    return false;
                }
                if self.exact {
                    return p.name.to_lowercase() == self.query;
                }
                self.query.is_empty()
                    || p.name.to_lowercase().contains(&self.query)
                    || (!grouped && p.pid.to_string().contains(&self.query))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let sort = |a: &Process, b: &Process| {
            let order = match self.sort {
                4 => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                5 => a.pid.cmp(&b.pid),
                12 => a.started.cmp(&b.started),
                24 => a.gpu_engine.cmp(&b.gpu_engine),
                i => a.metric(i).total_cmp(&b.metric(i)),
            };
            let order = if self.ascending {
                order
            } else {
                order.reverse()
            };
            order
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.pid.cmp(&b.pid))
        };
        indices.sort_unstable_by(|&a, &b| sort(&source[a], &source[b]));
        if !grouped {
            return indices.into_iter().map(Entry::Task).collect();
        }
        let mut members = HashMap::<String, Vec<usize>>::new();
        if !self.expanded.is_empty() {
            for (i, p) in frame.tasks.iter().enumerate() {
                let key = p.name.to_lowercase();
                if self.expanded.contains(&key) {
                    members.entry(key).or_default().push(i);
                }
            }
        }
        let mut rows = Vec::with_capacity(indices.len());
        for i in indices {
            let key = source[i].name.to_lowercase();
            let children = members.remove(&key);
            rows.push(Entry::Group(i, children.is_some()));
            if let Some(mut children) = children {
                children.sort_unstable_by(|&a, &b| sort(&frame.tasks[a], &frame.tasks[b]));
                rows.extend(children.into_iter().map(Entry::Child));
            }
        }
        rows
    }
}

#[derive(Debug, PartialEq, Eq)]
enum RowAction {
    Select,
    Activate,
    Menu,
}

fn row_action(
    key: &Keystroke,
    rows: &[Entry],
    frame: &Frame,
    cursor: Option<&RowKey>,
    first: usize,
) -> Option<(usize, RowAction)> {
    let last = rows.len().checked_sub(1)?;
    let current = cursor.and_then(|key| rows.iter().position(|r| r.key(frame) == *key));
    let mut index = current.unwrap_or(first.min(last));
    let action = match (key.key.as_str(), rows[index]) {
        ("menu", _) => RowAction::Menu,
        ("f10", _) if key.modifiers.shift => RowAction::Menu,
        ("enter", _) | ("left", Entry::Group(_, true)) | ("right", Entry::Group(_, false)) => {
            RowAction::Activate
        }
        ("left", Entry::Child(_)) => {
            while index > 0 && matches!(rows[index], Entry::Child(_)) {
                index -= 1;
            }
            RowAction::Select
        }
        ("right", Entry::Group(_, true)) => {
            index = (index + 1).min(last);
            RowAction::Select
        }
        ("up" | "down", _) => {
            if current.is_some() {
                index = if key.key == "up" {
                    index.saturating_sub(1)
                } else {
                    (index + 1).min(last)
                };
            }
            RowAction::Select
        }
        ("left" | "right", _) => RowAction::Select,
        _ => return None,
    };
    Some((index, action))
}

impl Dashboard {
    fn listing(&self) -> Listing<'_> {
        Listing {
            grouped: self.grouped,
            expanded: &self.expanded,
            session: self.session,
            query: self.filter.to_lowercase(),
            exact: self.exact_filter,
            sort: self.sort,
            ascending: self.ascending,
        }
    }

    pub(super) fn process_key(&mut self, k: &Keystroke, cx: &mut Context<Self>) -> bool {
        if k.key_char.is_some() || matches!(k.key.as_str(), "escape" | "backspace" | "space") {
            return false;
        }
        let frame = self
            .frozen
            .clone()
            .unwrap_or_else(|| self.data.lock().unwrap().frame.clone());
        let rows = self.listing().rows(&frame);
        let handle = self.current_scroll();
        let h = px(self.layout.scale().row);
        let first = (-handle.offset().y / h).floor() as usize;
        let Some((index, action)) = row_action(k, &rows, &frame, self.cursor.as_ref(), first)
        else {
            return false;
        };
        let entry = rows[index];
        match action {
            RowAction::Activate => {
                self.activate_target(&entry.target(&frame), cx);
                return true;
            }
            RowAction::Menu => {
                let bounds = handle.bounds();
                let row_bottom = handle.offset().y + h * (index + 1) as f32;
                let y = row_bottom.clamp(h.min(bounds.size.height), bounds.size.height);
                self.open_menu(
                    entry.target(&frame),
                    bounds.origin + point(px(64.), y),
                    true,
                    cx,
                );
            }
            RowAction::Select => self.cursor = Some(entry.key(&frame)),
        }
        let strategy = if index <= first {
            ScrollStrategy::Top
        } else {
            ScrollStrategy::Bottom
        };
        self.scroll.scroll_to_item(index, strategy);
        cx.notify();
        true
    }

    pub(super) fn processes(&self, f: &Arc<Frame>, t: Theme, cx: &mut Context<Self>) -> Div {
        if let Some(task) = &self.selected {
            return self.inspect(task, f, t, cx);
        }
        let frame = self
            .frozen
            .as_ref()
            .or_else(|| self.menu.as_ref().map(|menu| &menu.snapshot))
            .unwrap_or(f)
            .clone();
        let rows = self.listing().rows(&frame);
        let grouped = self.grouped && self.session.is_none();
        let mut tools = row().child(self.search(
            t,
            if grouped {
                "Filter by app name"
            } else {
                "Filter by name or PID"
            },
            cx,
        ));
        if self.tab == 1 && self.session.is_none() {
            tools = tools.child(
                t.button("group", "Group by app", grouped)
                    .child(icon(if grouped { "\u{e73e}" } else { "\u{e902}" }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.grouped = !this.grouped;
                        if this.sort == 5 {
                            this.sort = 0;
                            this.ascending = false;
                        }
                        this.reset_scroll();
                        cx.notify()
                    })),
            );
        }
        let freeze = f.clone();
        let frozen = self.frozen.is_some();
        let mut root = col().gap(px(tokens::GAP)).child(
            tools
                .child(
                    t.button("clear", "Clear", false)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.filter.clear();
                            this.exact_filter = false;
                            this.session = None;
                            this.status.clear();
                            this.reset_scroll();
                            cx.notify()
                        })),
                )
                .child(
                    t.button(
                        "freeze",
                        if frozen { "Resume" } else { "Freeze list" },
                        frozen,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.frozen = this.frozen.is_none().then(|| freeze.clone());
                        cx.notify()
                    })),
                ),
        );
        if self.tab == 13 {
            let mut modes = t.segmented();
            for (i, label) in ["Overview", "CPU", "Memory", "I/O", "GPU"]
                .into_iter()
                .enumerate()
            {
                modes = modes.child(
                    t.segment(("columns", i), label, self.detail_mode == i)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.detail_mode = i;
                            this.sort = [4, 0, 13, 2, 3][i];
                            this.ascending = i == 0;
                            this.reset_scroll();
                            cx.notify()
                        })),
                );
            }
            root = root.child(row().child(modes));
        }
        let mut info = row().flex_wrap();
        if grouped {
            let mut groups = 0;
            let mut tasks = 0;
            for entry in &rows {
                if let Entry::Group(i, _) = *entry {
                    groups += 1;
                    tasks += frame.apps[i].count;
                }
            }
            info = info
                .child(t.tag(format!("{groups} app groups"), t.accent))
                .child(t.dim(apps::process_count(tasks)))
                .child(t.dim("Expand a group to see its PIDs"));
            if self.layout.body >= 940. {
                info = info.child(t.dim("GPU shows the busiest process"));
            }
        } else {
            if let Some(id) = self.session {
                info = info.child(t.tag(format!("Session {id}"), t.accent));
            }
            info = info
                .child(t.label(format!("{} of {} processes", rows.len(), frame.tasks.len())))
                .child(t.dim("Click to inspect or right-click for actions"));
        }
        if frozen {
            info = info.child(t.tag(format!("Frozen   {}", time(frame.sample.at)), t.warning));
        }
        root = root.child(info);
        if rows.is_empty() {
            return root
                .child(t.empty("No matching processes. Clear the filter or resume the list."));
        }
        let columns = self.columns(t);
        let mut header = t.heading();
        for &(i, label, width) in &columns {
            if grouped && i == 5 {
                header = header.child(cell(label, width));
                continue;
            }
            header = header.child(
                t.sort_label(
                    ("sort", i),
                    label,
                    width,
                    (self.sort == i).then_some(self.ascending),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ascending = if this.sort == i {
                        !this.ascending
                    } else {
                        matches!(i, 4 | 5)
                    };
                    this.sort = i;
                    this.reset_scroll();
                    cx.notify()
                })),
            );
        }
        root.child(self.virtual_table(
            t,
            header,
            uniform_list(
                "processes",
                rows.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let entry = rows[i];
                            let p = entry.data(&frame);
                            let key = entry.key(&frame);
                            let id = match &key {
                                RowKey::Group(name) => {
                                    ElementId::Name(format!("group-{name}").into())
                                }
                                RowKey::Task(pid, started) => {
                                    ElementId::Name(format!("task-{pid}-{started}").into())
                                }
                            };
                            let mut line = t.action_row(i, id);
                            let mut name = row().flex_1().min_w_0().max_w(px(tokens::TEXT_COLUMN));
                            match entry {
                                Entry::Group(_, open) => {
                                    let count = if this.layout.body >= 810. {
                                        apps::process_count(p.count)
                                    } else {
                                        p.count.to_string()
                                    };
                                    name = name
                                        .child(
                                            icon(if open { "\u{e70d}" } else { "\u{e76c}" })
                                                .text_color(rgb(t.accent)),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(p.name.clone()),
                                        )
                                        .child(t.tag(count, t.accent));
                                    if open {
                                        line = line.bg(rgb(t.hover));
                                    }
                                }
                                Entry::Child(_) => {
                                    name = name
                                        .pl_2()
                                        .child(
                                            div()
                                                .w(px(2.))
                                                .h(px(t.scale.row - 1.))
                                                .bg(rgb(tint(t.line, t.accent, 0.5))),
                                        )
                                        .child(icon("\u{e751}").text_color(rgb(t.sub)))
                                        .child(text_cell(&p.name));
                                    line = line.bg(rgb(tint(t.panel, t.accent, 0.035)));
                                }
                                Entry::Task(_) => name = name.child(text_cell(&p.name)),
                            }
                            if this.cursor.as_ref() == Some(&key) {
                                line = line.bg(rgb(t.hover)).border_color(rgb(t.accent));
                            }
                            line = line.child(name);
                            for &(id, _, width) in &columns[1..] {
                                let text = match id {
                                    5 if matches!(entry, Entry::Group(..)) => String::new(),
                                    5 => p.pid.to_string(),
                                    12 if p.started > 0 => time(p.started as i64),
                                    12 => "N/A".into(),
                                    _ => p.display(id),
                                };
                                let value = if id < 4 {
                                    t.usage_cell(text, width, id, p.metric(id))
                                } else {
                                    cell(text, width)
                                };
                                line = line.child(value);
                            }
                            this.bind_target(line, entry.target(&frame), cx)
                        })
                        .collect::<Vec<_>>()
                }),
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Entry, Frame, HashSet, Keystroke, Listing, Process, RowAction, monitor, row_action,
    };

    #[test]
    fn keyboard_menu_tracks_the_selected_child_after_rows_move() {
        let tasks = vec![
            Process {
                name: "Editor.exe".into(),
                pid: 23,
                ..Default::default()
            },
            Process {
                name: "Editor.exe".into(),
                pid: 45,
                ..Default::default()
            },
        ];
        let frame = Frame {
            apps: monitor::group_apps(&tasks),
            tasks,
            ..Default::default()
        };
        let cursor = Entry::Child(0).key(&frame);
        let rows = [Entry::Group(0, true), Entry::Child(1), Entry::Child(0)];
        let command = |key| {
            row_action(
                &Keystroke::parse(key).unwrap(),
                &rows,
                &frame,
                Some(&cursor),
                0,
            )
        };
        assert_eq!(command("shift-f10"), Some((2, RowAction::Menu)));
        assert_eq!(command("menu"), Some((2, RowAction::Menu)));
        assert_eq!(command("f10"), None);
        assert_eq!(command("left"), Some((0, RowAction::Select)));
        assert_eq!(command("enter"), Some((2, RowAction::Activate)));
    }

    #[test]
    fn expansion_tracks_the_application_across_sort_filter_and_refresh() {
        let tasks = vec![
            ("Alpha.exe", 18, 4.),
            ("abc.exe", 3, 16.),
            ("ALPHA.EXE", 20, 9.),
        ]
        .into_iter()
        .map(|(name, pid, cpu)| Process {
            name: name.into(),
            pid,
            cpu,
            ..Default::default()
        })
        .collect::<Vec<_>>();
        let mut frame = Frame {
            apps: monitor::group_apps(&tasks),
            tasks,
            ..Default::default()
        };
        let expanded = HashSet::from(["alpha.exe".into()]);
        let mut listing = Listing {
            grouped: true,
            expanded: &expanded,
            session: None,
            query: String::new(),
            exact: false,
            sort: 0,
            ascending: false,
        };
        assert_eq!(
            listing.rows(&frame),
            [
                Entry::Group(0, false),
                Entry::Group(1, true),
                Entry::Child(2),
                Entry::Child(0)
            ]
        );
        listing.ascending = true;
        listing.query = "alpha".into();
        assert_eq!(
            listing.rows(&frame),
            [Entry::Group(1, true), Entry::Child(0), Entry::Child(2)]
        );
        frame.tasks.remove(0);
        frame.apps = monitor::group_apps(&frame.tasks);
        assert_eq!(
            listing.rows(&frame),
            [Entry::Group(1, true), Entry::Child(1)]
        );
        listing.grouped = false;
        listing.query = "20".into();
        assert_eq!(listing.rows(&frame), [Entry::Task(1)]);
    }
}
