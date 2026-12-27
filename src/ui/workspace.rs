use super::*;
use monitor::{bytes, duration, percent, rate};
use std::ops::Range;

impl Dashboard {
    pub(super) fn search(&self, t: Theme, prompt: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let caption = if self.filter.is_empty() {
            prompt.to_owned()
        } else {
            format!("{}   /   Esc to clear", self.filter)
        };
        row()
            .id("searchbox")
            .px_3()
            .h(px(t.scale.control))
            .flex_1()
            .min_w_0()
            .rounded(px(tokens::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(if self.filter.is_empty() {
                t.line
            } else {
                t.accent
            }))
            .bg(rgb(t.panel))
            .child(icon("\u{e721}").text_color(rgb(t.sub)))
            .child(
                t.dim(caption)
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(if self.filter.is_empty() { t.sub } else { t.ink })),
            )
            .cursor_text()
            .on_click(cx.listener(|this, _, window, _| window.focus(&this.focus)))
    }
    fn show_tasks(&mut self, session: Option<u32>, pid: Option<u32>, cx: &mut Context<Self>) {
        self.navigate(1);
        self.frozen = None;
        self.grouped = false;
        self.session = session;
        if let Some(pid) = pid {
            let task = self
                .data
                .lock()
                .unwrap()
                .frame
                .tasks
                .iter()
                .find(|p| p.pid == pid)
                .cloned();
            if let Some(task) = task {
                self.open_process(task, cx);
            } else {
                self.filter = pid.to_string();
                self.status = "The service host has exited.".into();
            }
        }
    }
    pub(super) fn startup(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let d = self.data.lock().unwrap();
        let count = d.startup.len();
        let enabled = d.startup.iter().filter(|s| s.enabled == Some(true)).count();
        let bios = d
            .firmware_ms
            .map_or_else(|| "N/A".into(), |ms| format!("{:.2} s", ms as f32 / 1000.));
        let mut tools =
            row().child(self.search(t, "Filter by name, publisher, source or status", cx));
        tools = tools
            .child(
                t.button(
                    "refresh",
                    if d.scanning_startup {
                        "Reading..."
                    } else {
                        "Refresh"
                    },
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::desktop::startup(this.data.clone());
                    cx.notify()
                })),
            )
            .child(
                t.button("settings", "Manage in Windows", false)
                    .on_click(cx.listener(|_, _, _, _| {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg("ms-settings:startupapps")
                            .spawn();
                    })),
            );
        let mut tabs = t.segmented();
        for (delays, label) in [
            (false, format!("Startup apps  ({count})")),
            (true, format!("Delay events  ({})", d.impact.len())),
        ] {
            tabs = tabs.child(
                t.segment(
                    ("startup-mode", delays as usize),
                    label,
                    self.startup_delays == delays,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.startup_delays = delays;
                    this.filter.clear();
                    this.reset_scroll();
                    cx.notify()
                })),
            );
        }
        let mut root = col().gap(px(tokens::GAP)).child(tools).child(
            row()
                .flex_wrap()
                .child(tabs)
                .child(div().flex_1())
                .child(t.tag(format!("{enabled} enabled"), t.accent))
                .child(t.dim(format!("Last BIOS time   {bios}"))),
        );
        if d.scanning_startup && count == 0 {
            return root.child(t.empty("Reading startup registrations and Windows diagnostics..."));
        }
        let query = self.filter.to_lowercase();
        if self.startup_delays {
            let events: Vec<_> = d
                .impact
                .iter()
                .filter(|(name, _)| name.to_lowercase().contains(&query))
                .cloned()
                .collect();
            root = root.child(
                t.dim("Windows Diagnostics-Performance   /   Event 101   /   Most recent first"),
            );
            if events.is_empty() {
                return root.child(t.empty(if query.is_empty() {
                    "No accessible delay events. Windows may not have recorded any."
                } else {
                    "No matching events."
                }));
            }
            let header = t
                .heading()
                .child(text_cell("Application"))
                .child(cell("Delay / event time", 255.));
            return root.child(self.virtual_table(
                t,
                header,
                uniform_list(
                    "delay-events",
                    events.len(),
                    cx.processor(move |_, range: Range<usize>, _, _| {
                        range
                            .map(|i| {
                                t.table_row(i)
                                    .child(text_cell(&events[i].0))
                                    .child(cell(&events[i].1, 255.))
                            })
                            .collect::<Vec<_>>()
                    }),
                ),
            ));
        }
        let rows: Vec<_> = d
            .startup
            .iter()
            .filter(|s| s.matches(&query))
            .map(|s| (s.clone(), s.delay(&d.impact).map(str::to_owned)))
            .collect();
        root = root.child(t.dim(format!("{} of {count} registrations   /   Event 101 times match executable names only. N/A means no matching event.",rows.len())));
        if rows.is_empty() {
            return root.child(t.empty(if count == 0 {
                "No readable startup entries."
            } else {
                "No matching entries. Press Esc to clear the filter."
            }));
        }
        let publisher = self.layout.body >= 820.;
        let company_width = (self.layout.body * 0.21).clamp(150., 295.);
        let source_width = if t.large { 210. } else { 160. };
        let mut header = t.heading().child(text_cell("App / image or task ID"));
        if publisher {
            header = header.child(
                div()
                    .w(px(company_width))
                    .flex_shrink_0()
                    .child("Publisher"),
            )
        }
        header = header
            .child(div().w(px(source_width)).flex_shrink_0().child("Source"))
            .child(cell("Status", 88.))
            .child(cell("Last delay", 102.));
        root.child(self.virtual_table(
            t,
            header,
            uniform_list(
                "startup-list",
                rows.len(),
                cx.processor(move |_, range: Range<usize>, _, _| {
                    range
                        .map(|i| {
                            let (entry, delay) = &rows[i];
                            let mut line = t
                                .table_row(i)
                                .h(px(t.scale.detail_row()))
                                .child(t.identity(&entry.name, &entry.image));
                            if publisher {
                                line = line.child(
                                    t.dim(if entry.company.is_empty() {
                                        "N/A"
                                    } else {
                                        &entry.company
                                    })
                                    .w(px(company_width))
                                    .flex_shrink_0()
                                    .truncate(),
                                );
                            }
                            line.child(
                                t.dim(&entry.source)
                                    .w(px(source_width))
                                    .flex_shrink_0()
                                    .truncate(),
                            )
                            .child(cell(entry.status(), 88.).text_color(rgb(
                                if entry.enabled == Some(true) {
                                    t.accent
                                } else {
                                    t.sub
                                },
                            )))
                            .child(cell(
                                delay
                                    .as_deref()
                                    .and_then(|s| s.split_once("   /   "))
                                    .map_or("N/A", |(value, _)| value),
                                102.,
                            ))
                        })
                        .collect::<Vec<_>>()
                }),
            ),
        ))
    }
    pub(super) fn users(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let d = self.data.lock().unwrap();
        let mut root = t.stack().child(
            t.dim("Interactive sessions   /   CPU and memory for tasks in each Windows session"),
        );
        if d.sessions.is_empty() {
            root = root.child(t.empty("No interactive sessions visible to this account."))
        }
        for session in &d.sessions {
            let id = session.id;
            let tasks: Vec<_> = f.tasks.iter().filter(|p| p.session == Some(id)).collect();
            let cpu = tasks.iter().map(|p| p.cpu).sum::<f32>();
            let ram = tasks.iter().map(|p| p.ram).sum();
            let io = tasks.iter().map(|p| p.io).sum();
            let panel = t
                .glow(t.series(0))
                .child(
                    row()
                        .child(dot(t.accent))
                        .child(title(session.name.clone()))
                        .child(t.dim(format!("{}   /   Session {}", session.state, id)))
                        .child(div().flex_1())
                        .child(
                            t.button(
                                ("session", id as usize),
                                apps::process_count(tasks.len() as u32),
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.show_tasks(Some(id), None, cx);
                                    cx.notify()
                                },
                            )),
                        ),
                )
                .child(t.grid(
                    3,
                    [
                        t.fact("CPU", percent(Some(cpu))),
                        t.fact("Memory", bytes(ram)),
                        t.fact("I/O", rate(io)),
                    ],
                ))
                .child(t.gauge(t.series(0), cpu))
                .child(self.task_table(t, tasks.into_iter().take(5), &[1, 2, 0], cx));
            root = root.child(panel)
        }
        root
    }
    pub(super) fn services(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let d = self.data.lock().unwrap();
        let services = match &d.services {
            None => return col().child(t.empty("Reading Windows services...")),
            Some(Err(e)) => return col().child(t.empty(format!("Services unavailable: {e}"))),
            Some(Ok(list)) => list,
        };
        let query = self.filter.to_lowercase();
        let mut rows: Vec<_> = services
            .iter()
            .filter(|s| {
                (!self.only_running || s.state == "Running")
                    && (s.name.to_lowercase().contains(&query)
                        || s.display.to_lowercase().contains(&query)
                        || s.pid.to_string().contains(&query))
            })
            .map(|s| (s.name.clone(), s.display.clone(), s.pid, s.state))
            .collect();
        rows.sort_by_cached_key(|s| s.0.to_lowercase());
        let service_width = (self.layout.body * 0.31).clamp(175., 395.);
        let root = col()
            .gap(px(tokens::GAP))
            .child(
                row()
                    .child(self.search(t, "Type to find a service or PID", cx))
                    .child(
                        t.button("running", "Running only", self.only_running)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.only_running = !this.only_running;
                                this.reset_scroll();
                                cx.notify()
                            })),
                    )
                    .child(
                        t.button("manage", "Manage services", false)
                            .on_click(cx.listener(|_, _, _, _| {
                                let _ = std::process::Command::new("mmc.exe")
                                    .arg("services.msc")
                                    .spawn();
                            })),
                    ),
            )
            .child(t.dim(format!(
                "{} of {} services   /   Select a running service to inspect its host process",
                rows.len(),
                services.len()
            )));
        let header = t
            .heading()
            .child(div().w(px(service_width)).flex_shrink_0().child("Service"))
            .child(text_cell("Display name"))
            .child(cell("PID", 74.))
            .child(cell("Status", 105.));
        drop(d);
        if rows.is_empty() {
            return root.child(t.empty("No matching services."));
        }
        root.child(self.virtual_table(
            t,
            header,
            uniform_list(
                "services",
                rows.len(),
                cx.processor(move |_, range: Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let (name, display, pid, state) = &rows[i];
                            let pid = *pid;
                            let line = t
                                .table_row(i)
                                .id(("svc", i))
                                .child(
                                    div()
                                        .w(px(service_width))
                                        .flex_shrink_0()
                                        .truncate()
                                        .child(name.clone()),
                                )
                                .child(text_cell(display).text_color(rgb(t.sub)))
                                .child(cell(
                                    if pid == 0 {
                                        "-".into()
                                    } else {
                                        pid.to_string()
                                    },
                                    74.,
                                ))
                                .child(cell(*state, 105.).text_color(rgb(
                                    if *state == "Running" { t.accent } else { t.sub },
                                )));
                            if pid != 0 {
                                line.cursor_pointer()
                                    .hover(move |s| s.bg(rgb(t.hover)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.show_tasks(None, Some(pid), cx);
                                        cx.notify()
                                    }))
                            } else {
                                line
                            }
                        })
                        .collect::<Vec<_>>()
                }),
            ),
        ))
    }
    pub(super) fn app_history(&self, f: &Frame, t: Theme, cx: &mut Context<Self>) -> Div {
        let query = self.filter.to_lowercase();
        let mut rows: Vec<_> = f
            .activity
            .iter()
            .filter(|a| {
                if self.exact_filter {
                    a.name.to_lowercase() == query
                } else {
                    a.name.to_lowercase().contains(&query)
                }
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let cmp = match self.usage_sort {
                1 => b.read.cmp(&a.read),
                2 => b.written.cmp(&a.written),
                3 => b.peak_ram.total_cmp(&a.peak_ram),
                4 => b
                    .peak_gpu
                    .unwrap_or(-1.)
                    .total_cmp(&a.peak_gpu.unwrap_or(-1.)),
                5 => b.seen.cmp(&a.seen),
                6 => b.peak_cpu.total_cmp(&a.peak_cpu),
                _ => b.cpu_ms.cmp(&a.cpu_ms),
            };
            cmp.then_with(|| a.name.cmp(&b.name))
        });
        let root=col().gap(px(tokens::GAP))
            .child(row().child(self.search(t,"Type to filter applications",cx)).child(t.tag(format!("{} applications",rows.len()),t.accent)))
            .child(t.dim("Current hour and previous 23 hours while Pulse was open   /   Select a name for live processes"));
        let mut header = t.heading().child(text_cell("Application"));
        let cols = if self.layout.body >= 1080. { 7 } else { 5 };
        let width = move |i: usize| {
            if i == 5 {
                175.
            } else if t.large {
                118.
            } else {
                96.
            }
        };
        for (i, label) in [
            "CPU time",
            "Reads",
            "Writes",
            "RAM peak",
            "GPU peak",
            "Last seen",
            "CPU peak",
        ]
        .iter()
        .take(cols)
        .enumerate()
        {
            header = header.child(
                t.sort_label(
                    ("usage", i),
                    label,
                    width(i),
                    (self.usage_sort == i).then_some(false),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.usage_sort = i;
                    this.reset_scroll();
                    cx.notify()
                })),
            );
        }
        if rows.is_empty() {
            return root.child(t.empty("No matching applications."));
        }
        root.child(self.virtual_table(
            t,
            header,
            uniform_list(
                "usage",
                rows.len(),
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let a = &rows[i];
                            let mut line =
                                t.action_row(i, ("usage-row", i)).child(text_cell(&a.name));
                            for (ix, v) in [
                                duration(a.cpu_ms),
                                bytes(a.read as f32),
                                bytes(a.written as f32),
                                bytes(a.peak_ram),
                                percent(a.peak_gpu),
                                time(a.seen),
                                percent(Some(a.peak_cpu)),
                            ]
                            .into_iter()
                            .take(cols)
                            .enumerate()
                            {
                                line = line.child(cell(v, width(ix)).text_color(rgb(
                                    if ix == this.usage_sort {
                                        t.accent
                                    } else {
                                        t.ink
                                    },
                                )));
                            }
                            this.bind_target(line, apps::Target::History(a.name.clone()), cx)
                        })
                        .collect::<Vec<_>>()
                }),
            ),
        ))
    }
}
