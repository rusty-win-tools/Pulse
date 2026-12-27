use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum RowKey {
    Group(String),
    Task(u32, u64),
}

#[derive(Clone)]
pub(super) enum Target {
    Group(String, u32, Arc<Frame>),
    History(String),
    Task(Arc<Process>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Expand,
    Collapse,
    Processes,
    History,
    Name,
    Inspect,
    Location,
    Path,
    Pid,
    End,
}

impl Action {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Expand => ("\u{e70d}", "Expand group"),
            Self::Collapse => ("\u{e70e}", "Collapse group"),
            Self::Processes => ("\u{e9d9}", "Show only this app"),
            Self::History => ("\u{e823}", "View app history"),
            Self::Name => ("\u{e8c8}", "Copy app name"),
            Self::Inspect => ("\u{e946}", "Inspect process"),
            Self::Location => ("\u{e838}", "Open file location"),
            Self::Path => ("\u{e8c8}", "Copy file path"),
            Self::Pid => ("\u{e8c8}", "Copy PID"),
            Self::End => ("\u{e711}", "End process..."),
        }
    }
}

pub(super) struct AppMenu {
    position: Point<Pixels>,
    target: Target,
    pub(super) snapshot: Arc<Frame>,
    actions: Vec<Action>,
    index: Option<usize>,
    candidates: Result<Vec<Arc<Process>>, &'static str>,
    picker: Option<(ScrollHandle, scroll::Thumb)>,
}

impl Target {
    pub fn task(p: &Process) -> Self {
        Self::Task(Arc::new(p.clone()))
    }

    fn name(&self) -> &str {
        match self {
            Self::Group(name, ..) | Self::History(name) => name,
            Self::Task(p) => &p.name,
        }
    }

    fn row_key(&self) -> Option<RowKey> {
        match self {
            Self::Task(p) => Some(RowKey::Task(p.pid, p.started)),
            Self::Group(name, ..) => Some(RowKey::Group(name.to_lowercase())),
            Self::History(_) => None,
        }
    }

    fn end_candidates(&self, live: &Frame) -> Result<Vec<Arc<Process>>, &'static str> {
        if let Self::Task(p) = self {
            p.check_end(live)?;
            return Ok(vec![p.clone()]);
        }
        // Match only members of the displayed group, even if the list is frozen.
        let source = match self {
            Self::Group(_, _, frame) => frame.as_ref(),
            _ => live,
        };
        let name = self.name().to_lowercase();
        let mut candidates = Vec::new();
        let mut restriction = "No running processes";
        let mut count = 0;
        for p in source
            .tasks
            .iter()
            .filter(|p| p.name.to_lowercase() == name)
        {
            count += 1;
            match p.check_end(live) {
                Ok(()) => candidates.push(Arc::new(p.clone())),
                Err(reason) => restriction = reason,
            }
        }
        if candidates.is_empty() {
            return Err(if count > 1 {
                "No eligible processes"
            } else {
                restriction
            });
        }
        candidates.sort_unstable_by_key(|p| p.pid);
        Ok(candidates)
    }

    fn actions(&self, expanded: bool) -> Vec<Action> {
        use self::Action::*;
        match self {
            Self::Group(..) => vec![
                if expanded { Collapse } else { Expand },
                Processes,
                History,
                Name,
            ],
            Self::History(_) => vec![Processes, Name],
            Self::Task(p) => {
                let mut actions = vec![Inspect];
                if !p.path.is_empty() {
                    actions.extend([Location, Path]);
                }
                actions.extend([Pid, History]);
                actions
            }
        }
    }
}

impl Process {
    fn check_end(&self, frame: &Frame) -> Result<(), &'static str> {
        let current = self.current(frame).ok_or("Process has exited")?;
        match self.end_restriction().or_else(|| current.end_restriction()) {
            Some(reason) => Err(reason),
            None => Ok(()),
        }
    }

    pub(super) fn current<'a>(&self, frame: &'a Frame) -> Option<&'a Process> {
        frame
            .tasks
            .iter()
            .find(|p| p.pid == self.pid && p.started == self.started && p.name == self.name)
    }
}

impl Dashboard {
    pub(super) fn bind_target(
        &self,
        row: Stateful<Div>,
        target: Target,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let menu_target = target.clone();
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                cx.stop_propagation();
                this.open_menu(menu_target.clone(), e.position, false, cx)
            }),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.activate_target(&target, cx);
        }))
    }

    pub(super) fn activate_target(&mut self, target: &Target, cx: &mut Context<Self>) {
        self.cursor = target.row_key();
        match target {
            Target::Task(task) => {
                self.open_process((**task).clone(), cx);
            }
            Target::Group(name, ..) => {
                let key = name.to_lowercase();
                if !self.expanded.remove(&key) {
                    self.expanded.insert(key);
                }
                cx.notify()
            }
            Target::History(name) => self.filter_app(1, name, cx),
        }
    }

    pub(super) fn open_menu(
        &mut self,
        target: Target,
        position: Point<Pixels>,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) {
        if self.table_view() {
            self.cursor = target.row_key();
        }
        let expanded = self.expanded.contains(&target.name().to_lowercase());
        let live = self.data.lock().unwrap().frame.clone();
        let candidates = target.end_candidates(&live);
        let snapshot = match &target {
            Target::Group(_, _, frame) => frame.clone(),
            _ => live,
        };
        let mut actions = target.actions(expanded);
        if candidates.is_ok() {
            actions.push(Action::End);
        }
        self.menu = Some(AppMenu {
            position,
            target,
            snapshot,
            actions,
            index: keyboard.then_some(0),
            candidates,
            picker: None,
        });
        cx.notify()
    }

    pub(super) fn menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        let n = if menu.picker.is_some() {
            menu.candidates.as_ref().map_or(0, Vec::len)
        } else {
            menu.actions.len()
        };
        match key {
            "escape" if menu.picker.is_some() => {
                menu.picker = None;
                menu.index = Some(menu.actions.len() - 1);
            }
            "escape" => self.menu = None,
            "up" => menu.index = Some((menu.index.unwrap_or(0) + n - 1) % n),
            "down" => menu.index = Some((menu.index.unwrap_or(n - 1) + 1) % n),
            "home" => menu.index = Some(0),
            "end" => menu.index = Some(n - 1),
            "enter" | "space" => {
                if let Some(index) = menu.index {
                    if menu.picker.is_some() {
                        self.pick_process(index, cx);
                    } else {
                        let action = menu.actions[index];
                        self.run_action(action, cx)
                    }
                }
            }
            _ => return,
        }
        if let Some(menu) = &self.menu
            && let (Some((scroll, _)), Some(index)) = (&menu.picker, menu.index)
        {
            scroll.scroll_to_item(index);
        }
        cx.notify()
    }

    fn pick_process(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_ref() else {
            return;
        };
        let Some(task) = menu
            .candidates
            .as_ref()
            .ok()
            .and_then(|v| v.get(index))
            .cloned()
        else {
            return;
        };
        let result = task.check_end(&self.data.lock().unwrap().frame);
        self.open_process((*task).clone(), cx);
        match result {
            Ok(()) => self.confirm = true,
            Err(reason) => self.status = reason.into(),
        }
    }

    fn filter_app(&mut self, tab: usize, name: &str, cx: &mut Context<Self>) {
        let from_history = self.tab == 10;
        self.navigate(tab);
        self.filter = name.to_owned();
        self.exact_filter = true;
        if tab == 1 {
            self.grouped = false;
            if from_history {
                self.frozen = None;
            }
        }
        cx.notify()
    }

    fn run_action(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else {
            return;
        };
        if action == Action::End {
            if menu.candidates.as_ref().is_ok_and(|v| v.len() > 1) {
                menu.index = Some(0);
                menu.picker = Some(Default::default());
            } else {
                self.pick_process(0, cx);
            }
            cx.notify();
            return;
        }
        let menu = self.menu.take().unwrap();
        let name = menu.target.name();
        match (action, &menu.target) {
            (Action::Expand | Action::Collapse, Target::Group(..)) => {
                self.activate_target(&menu.target, cx)
            }
            (Action::Processes, _) => self.filter_app(1, name, cx),
            (Action::History, _) => self.filter_app(10, name, cx),
            (Action::Name, _) => self.copy_text(name.to_owned(), "App name", cx),
            (Action::Inspect, Target::Task(_)) => self.activate_target(&menu.target, cx),
            (Action::Location, Target::Task(p)) => self.location(&p.path, cx),
            (Action::Path, Target::Task(p)) => self.copy_text(p.path.clone(), "Path", cx),
            (Action::Pid, Target::Task(p)) => self.copy_text(p.pid.to_string(), "PID", cx),
            _ => {}
        }
        cx.notify()
    }

    pub(super) fn copy_text(&mut self, value: String, label: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.status = format!("{label} copied");
        cx.notify()
    }

    pub(super) fn location(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(parent) = std::path::Path::new(path).parent()
            && let Err(e) = std::process::Command::new("explorer.exe")
                .arg(parent)
                .spawn()
        {
            self.status = e.to_string();
            cx.notify()
        }
    }

    pub(super) fn open_process(&mut self, task: Process, cx: &mut Context<Self>) {
        if !matches!(self.tab, 1 | 13) {
            self.navigate(1);
        }
        self.to_top();
        self.menu = None;
        self.confirm = false;
        self.status.clear();
        self.file_info = Some(crate::desktop::file_info(&task.path));
        self.selected = Some(task);
        cx.notify()
    }

    pub(super) fn close_inspector(&mut self) {
        self.selected = None;
        self.file_info = None;
        self.confirm = false;
        self.status.clear();
        self.to_top();
    }

    pub(super) fn popup(
        &self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self.menu.as_ref()?;
        let scope = match (&menu.target, &menu.picker) {
            (_, Some(_)) => "Choose one process to end".into(),
            (Target::Task(p), _) => format!("PID {}", p.pid),
            (Target::Group(_, count, _), _) => format!("App group   /   {}", process_count(*count)),
            (Target::History(_), _) => "App history".into(),
        };
        let width = if menu.picker.is_some() {
            if t.large { 424. } else { 380. }
        } else if t.large {
            280.
        } else {
            248.
        };
        let mut panel = t
            .panel()
            .id("app-menu")
            .occlude()
            .shadow_lg()
            .w(px(width))
            .p_2()
            .gap_1()
            .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                this.menu = None;
                if e.button != MouseButton::Right {
                    cx.stop_propagation();
                }
                cx.notify()
            }))
            .child(
                col()
                    .px_2()
                    .py_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(menu.target.name().to_owned()),
                    )
                    .child(t.dim(scope)),
            )
            .child(t.divider());
        let place = |panel| {
            anchored()
                .position(menu.position)
                .snap_to_window_with_margin(px(tokens::COLUMN_GAP))
                .child(panel)
        };
        if let (Some((scroll, drag)), Ok(candidates)) = (&menu.picker, &menu.candidates) {
            let mut list = col()
                .id("end-choices")
                .max_h(px(t.scale.row * 7.))
                .overflow_y_scroll()
                .track_scroll(scroll);
            for (i, p) in candidates.iter().enumerate() {
                let mut line = t
                    .action_row(i, ("end-pid", p.pid))
                    .child(text_cell(p.pid.to_string()))
                    .child(cell(p.display(0), 76.))
                    .child(cell(p.display(1), 106.))
                    .child(icon("\u{e76c}").text_color(rgb(t.sub)));
                if menu.index == Some(i) {
                    line = line.bg(rgb(t.hover)).border_color(rgb(t.accent));
                }
                list = list.child(
                    line.on_click(cx.listener(move |this, _, _, cx| this.pick_process(i, cx))),
                );
            }
            return Some(place(
                panel
                    .child(
                        t.heading()
                            .child(text_cell("PID"))
                            .child(cell("CPU", 76.))
                            .child(cell("Memory", 106.))
                            .child(div().w(px(20.)).flex_shrink_0()),
                    )
                    .child(
                        col()
                            .relative()
                            .child(list)
                            .child(scrollbar(t, scroll.clone(), drag)),
                    )
                    .child(
                        t.button("back-to-app", "Back", false)
                            .on_click(cx.listener(|this, _, _, cx| this.menu_key("escape", cx))),
                    ),
            ));
        }
        for (i, &action) in menu.actions.iter().enumerate() {
            if action == Action::End {
                panel = panel.child(t.divider());
            }
            let (glyph, label) = action.label();
            panel = panel.child(
                t.control(("menu-action", i), menu.index == Some(i))
                    .border_0()
                    .justify_start()
                    .px_2()
                    .bg(rgb(if menu.index == Some(i) {
                        t.hover
                    } else {
                        t.panel
                    }))
                    .text_color(rgb(if action == Action::End {
                        t.danger
                    } else {
                        t.ink
                    }))
                    .hover(move |s| {
                        s.bg(rgb(t.surface))
                            .text_color(rgb(if action == Action::End {
                                t.danger
                            } else {
                                t.accent
                            }))
                    })
                    .child(icon(glyph))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.run_action(action, cx))),
            );
        }
        if let Err(reason) = menu.candidates {
            panel = panel.child(t.divider()).child(
                row()
                    .px_2()
                    .py_1()
                    .text_color(rgb(t.sub))
                    .child(icon("\u{e711}"))
                    .child(col().child("End process").child(t.caption(reason))),
            );
        }
        Some(place(panel))
    }
}

pub(super) fn process_count(count: u32) -> String {
    format!(
        "{count} {}",
        if count == 1 { "process" } else { "processes" }
    )
}

#[cfg(test)]
mod tests {
    use super::{Action, Arc, Frame, Process, Target};

    #[test]
    fn a_disabled_end_action_explains_why_it_is_unavailable() {
        let mut process = Process {
            name: "Example.exe".into(),
            pid: 4,
            ..Default::default()
        };
        let reason = |p: &Process| {
            Target::task(p)
                .end_candidates(&Frame {
                    tasks: vec![p.clone()],
                    ..Default::default()
                })
                .err()
        };
        assert_eq!(reason(&process), Some("Protected Windows process"));
        process.pid = std::process::id();
        assert_eq!(reason(&process), Some("Pulse cannot end itself"));
        process.pid += 8;
        assert_eq!(reason(&process), Some("Start time unavailable"));
        process.started = 1;
        assert_eq!(reason(&process), Some("Executable path unavailable"));
        assert_eq!(
            Target::task(&process)
                .end_candidates(&Frame::default())
                .err(),
            Some("Process has exited")
        );
    }

    #[test]
    fn end_process_uses_only_live_members_of_the_displayed_group() {
        let p = Process {
            name: "Test.exe".into(),
            pid: std::process::id() + 15,
            path: r"C:\Test.exe".into(),
            started: 5,
            ..Default::default()
        };
        let mut frame = Frame {
            tasks: vec![p.clone()],
            ..Default::default()
        };
        let group = Target::Group(
            p.name.to_lowercase(),
            1,
            Arc::new(Frame {
                tasks: frame.tasks.clone(),
                ..Default::default()
            }),
        );
        assert_eq!(group.actions(true)[0], Action::Collapse);
        let task = Target::task(&p);
        assert!(task.end_candidates(&frame).is_ok());
        frame.tasks.push(Process {
            pid: p.pid + 1,
            ..p.clone()
        });
        let candidates = group.end_candidates(&frame).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].pid, p.pid);
        let app = Target::History(p.name.clone());
        assert_eq!(app.end_candidates(&frame).unwrap().len(), 2);
        frame.tasks[0].started += 1;
        assert!(task.end_candidates(&frame).is_err());
        assert!(group.end_candidates(&frame).is_err());
        frame.tasks[0].pid = std::process::id();
        frame.tasks[1].path.clear();
        assert!(app.end_candidates(&frame).is_err());
    }
}
