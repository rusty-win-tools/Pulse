use super::*;
use monitor::{bytes, duration};

type Column = (usize, &'static str, f32);

impl Dashboard {
    pub(super) fn inspect(
        &self,
        selected: &Process,
        f: &Frame,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = selected.current(f);
        let p = current.unwrap_or(selected);
        let mut actions = row().flex_wrap().child(
            t.control("close", false)
                .child(icon("\u{e72b}"))
                .child("Back")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_inspector();
                    cx.notify()
                })),
        );
        if !p.path.is_empty() {
            let path = p.path.clone();
            actions = actions.child(t.button("copy", "Copy path", false).on_click(
                cx.listener(move |this, _, _, cx| this.copy_text(path.clone(), "Path", cx)),
            ));
            let path = p.path.clone();
            actions = actions.child(
                t.button("folder", "Open location", false)
                    .on_click(cx.listener(move |this, _, _, cx| this.location(&path, cx))),
            );
            if current.is_some() && p.end_restriction().is_none() && !self.confirm {
                actions = actions.child(div().flex_1()).child(
                    t.button("end", "End process...", false)
                        .text_color(rgb(t.danger))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.confirm = true;
                            cx.notify()
                        })),
                );
            }
        }
        let mut root = t.stack().child(actions);
        if !self.status.is_empty() {
            root = root.child(t.dim(self.status.clone()))
        }
        if self.confirm && current.is_some() && p.end_restriction().is_none() {
            let target = p.clone();
            root = root.child(
                t.glow(t.danger)
                    .child(title(format!("End {} (PID {})?", p.name, p.pid)))
                    .child(t.dim("Ending this process can discard unsaved changes."))
                    .child(
                        row()
                            .child(t.button("cancel", "Cancel", true).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.confirm = false;
                                    cx.notify()
                                },
                            )))
                            .child(
                                t.button("confirm-end", "Confirm end process", false)
                                    .text_color(rgb(t.danger))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.confirm {
                                            this.confirm = false;
                                            this.status = crate::desktop::end_task(&target)
                                                .err()
                                                .unwrap_or_else(|| "Termination requested".into());
                                            this.frozen = None;
                                            cx.notify()
                                        }
                                    })),
                            ),
                    ),
            )
        }
        let d = self.data.lock().unwrap();
        let session = p
            .session
            .map(|id| {
                d.sessions
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| format!("{}   /   {id}", s.name))
                    .unwrap_or_else(|| id.to_string())
            })
            .unwrap_or_else(|| "N/A".into());
        let state = if current.is_some() {
            p.state.as_str()
        } else {
            "Exited   /   Last selected reading"
        };
        root = root.child(
            t.glow(t.series(0))
                .child(
                    row()
                        .child(title(&p.name).min_w_0().truncate())
                        .child(t.tag(format!("PID {}", p.pid), t.accent))
                        .child(t.dim(state)),
                )
                .child(
                    self.file_info
                        .as_ref()
                        .map(|info| info.description.as_str())
                        .filter(|description| !description.is_empty())
                        .unwrap_or_else(|| p.explanation())
                        .to_owned(),
                )
                .child(t.dim(if p.path.is_empty() {
                    "File location unavailable"
                } else {
                    &p.path
                })),
        );
        if !self.confirm {
            root = root.child(self.awake_panel(current, t, cx));
        }
        let charts = ["CPU", "Memory", "I/O", "GPU"]
            .into_iter()
            .enumerate()
            .map(|(i, label)| {
                let points: Vec<_> = d
                    .task_history
                    .iter()
                    .map(|m| m.get(&(p.pid, p.started)).and_then(|v| v[i]))
                    .collect();
                let unit = [Unit::Percent, Unit::Bytes, Unit::Rate, Unit::Percent][i];
                let trend = Trend::new(points, t.series(i), unit);
                t.metric(
                    label,
                    if current.is_some() {
                        trend
                    } else {
                        trend.note(format!("Last selected   {}", p.display(i)))
                    },
                )
            });
        root = root.child(t.grid(self.layout.resource_columns(), charts));
        let mut card = t.panel().child(title("Process details"));
        let parent = p.parent.map_or_else(
            || "N/A".into(),
            |pid| {
                f.tasks
                    .iter()
                    .find(|a| a.pid == pid && a.started <= p.started)
                    .map(|a| format!("{}   /   {pid}", a.name))
                    .unwrap_or_else(|| format!("{pid} (no matching process)"))
            },
        );
        let services = d
            .services
            .as_ref()
            .and_then(|v| v.as_ref().ok())
            .map(|ss| {
                ss.iter()
                    .filter(|s| s.pid == p.pid)
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let started = if p.started > 0 {
            time(p.started as i64)
        } else {
            "N/A".into()
        };
        let mut facts = Vec::new();
        if let Some(info) = &self.file_info {
            if !info.company.is_empty() {
                facts.push(t.stat("Publisher", &info.company));
            }
            if !info.version.is_empty() {
                facts.push(t.stat("File version", &info.version));
            }
        }
        for (label, value) in [
            ("Parent", parent),
            ("User / session", session),
            ("Started", started),
            ("CPU time", duration(p.cpu_ms)),
            ("Kernel CPU", p.display(18)),
            ("Base priority", p.display(16)),
            ("Threads", p.display(9)),
            ("Handles", p.display(15)),
            ("Private working set", p.display(13)),
            ("Peak working set", p.display(14)),
            ("Private commit", bytes(p.commit as f32)),
            ("Page faults / sec", p.display(17)),
            (
                "Read / write rate",
                format!("{}    /    {}", p.display(19), p.display(20)),
            ),
            ("I/O read", p.display(10)),
            ("I/O written", p.display(11)),
            (
                "Active GPU engine",
                p.gpu_engine.clone().unwrap_or_else(|| "N/A".into()),
            ),
            ("Dedicated GPU memory", p.display(8)),
            ("Shared GPU memory", p.vram[1].map_or("N/A".into(), bytes)),
            ("GPU commit", p.display(25)),
            ("Hosted services", services),
        ] {
            if !value.is_empty() {
                facts.push(t.stat(label, value));
            }
        }
        drop(d);
        card = card.child(t.properties(self.layout.columns(418., 2), facts));
        root = root.child(card);
        let children: Vec<_> = f
            .tasks
            .iter()
            .filter(|a| a.parent == Some(p.pid) && a.started >= p.started)
            .collect();
        if !children.is_empty() {
            root = root.child(
                t.panel()
                    .child(t.section("Child processes", children.len()))
                    .child(self.task_table(t, children, &[1, 2, 0], cx)),
            );
        }
        root
    }
    pub(super) fn columns(&self, t: Theme) -> Vec<Column> {
        let name = if self.grouped {
            "App / process"
        } else {
            "Name"
        };
        let mut columns: Vec<Column> = vec![(4, name, 0.), (5, "PID", 60.)];
        let wide = self.layout.body >= if t.large { 1350. } else { 1150. };
        if self.tab == 13 {
            let fields = match self.detail_mode {
                1 => [
                    (0, "CPU", 70.),
                    (18, "Kernel", 70.),
                    (6, "CPU time", 92.),
                    (16, "Priority", 73.),
                    (9, "Threads", 74.),
                ],
                2 => [
                    (1, "Working set", 98.),
                    (13, "Private WS", 92.),
                    (14, "WS peak", 92.),
                    (7, "Commit", 91.),
                    (17, "Faults/s", 76.),
                ],
                3 => [
                    (19, "Read/s", 102.),
                    (20, "Write/s", 102.),
                    (10, "Read total", 92.),
                    (11, "Write total", 92.),
                    (2, "I/O", 102.),
                ],
                4 => [
                    (3, "GPU", 72.),
                    (8, "Dedicated", 95.),
                    (21, "Shared", 95.),
                    (24, "Engine", 131.),
                    (25, "GPU commit", 98.),
                ],
                _ => [
                    (9, "Threads", 73.),
                    (6, "CPU time", 92.),
                    (7, "Commit", 93.),
                    (8, "VRAM", 93.),
                    (15, "Handles", 76.),
                ],
            };
            columns.extend_from_slice(
                &fields[..if self.layout.body >= 815. || self.detail_mode == 1 {
                    5
                } else {
                    4
                }],
            );
            if wide {
                columns.extend([
                    (22, "Session", 75.),
                    (23, "Parent", 69.),
                    (12, "Started", 148.),
                ]);
            }
        } else {
            columns.extend([
                (0, "CPU", 72.),
                (1, "Memory", 101.),
                (2, "I/O", 104.),
                (3, "GPU", 73.),
            ]);
            if wide {
                columns.extend([(8, "VRAM", 98.), (9, "Threads", 78.), (6, "CPU time", 95.)]);
            }
        }
        for (_, _, width) in &mut columns[1..] {
            *width = (*width * if t.large { 1.19 } else { 1.04 }).round();
        }
        columns
    }
}
