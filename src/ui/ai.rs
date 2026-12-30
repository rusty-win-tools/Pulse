use super::*;
use crate::allowance::{Changes, Ledger, Plan, Unit as Measure};
use chrono::{Local, NaiveDate};
use std::path::PathBuf;

mod editor;
use editor::{Editor, Goal};

pub(super) const TAB: usize = 14;
const FILE: &str = "ai-usage.json";

#[derive(Default)]
pub(super) struct View {
    book: Arc<Ledger>,
    ready: bool,
    busy: Option<&'static str>,
    error: Option<String>,
    saved: Option<String>,
    mode: Mode,
}

#[derive(Default)]
enum Mode {
    #[default]
    Home,
    Edit(Editor),
    Import(Changes),
    Remove {
        index: usize,
        usage_only: bool,
    },
}

impl Dashboard {
    fn ai_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.ai.mode = mode;
        self.ai.error = None;
        self.ai.saved = None;
        self.to_top();
        cx.notify();
    }

    fn ai_operation<T: 'static>(
        &mut self,
        label: &'static str,
        task: gpui::Task<Result<T, String>>,
        apply: impl FnOnce(&mut View, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.ai.busy = Some(label);
        self.ai.error = None;
        self.ai.saved = None;
        self.to_top();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.ai.busy = None;
                match result {
                    Ok(value) => apply(&mut this.ai, value),
                    Err(error) => this.ai.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_ai(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { Ledger::load(&history::directory().join(FILE)) });
        self.ai_operation(
            "Reading local subscriptions…",
            task,
            |view, book| {
                view.ready = true;
                view.book = Arc::new(book);
            },
            cx,
        );
    }

    fn import_ai(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.ai.busy.is_some() || !matches!(self.ai.mode, Mode::Home) {
            return;
        }
        let chooser = file.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Preview JSON".into()),
            })
        });
        let book = self.ai.book.clone();
        let task = cx.background_spawn(async move {
            let path = match chooser {
                Some(choice) => choice
                    .await
                    .map_err(|_| "The file picker closed.")?
                    .map_err(|e| format!("Cannot choose a file: {e}"))?
                    .and_then(|mut paths| paths.pop()),
                None => file,
            };
            path.map(|p| book.preview(&p, Local::now().date_naive()))
                .transpose()
        });
        self.ai_operation(
            "Reading daily totals for preview…",
            task,
            |view, result| {
                if let Some(changes) = result {
                    view.mode = Mode::Import(changes);
                }
            },
            cx,
        );
    }

    fn save_ai(&mut self, cx: &mut Context<Self>) {
        if self.ai.busy.is_some() || !self.ai.ready {
            return;
        }
        let now = Local::now();
        let mut book = (*self.ai.book).clone();
        let saved = match &self.ai.mode {
            Mode::Home => return,
            Mode::Edit(form) => {
                if let Err(error) = form.apply(&mut book, now.date_naive(), now.timestamp()) {
                    self.ai.error = Some(error);
                    self.to_top();
                    cx.notify();
                    return;
                }
                match form.goal {
                    Goal::Subscription(_) => "Subscription saved.".into(),
                    Goal::Usage(_) => "Daily total saved.".into(),
                }
            }
            Mode::Remove {
                index,
                usage_only: true,
            } => {
                book.plans[*index].days.clear();
                book.plans[*index].updated = None;
                "Usage cleared. The subscription is unchanged.".into()
            }
            Mode::Remove {
                index,
                usage_only: false,
            } => {
                book.plans.remove(*index);
                "Local subscription removed.".into()
            }
            Mode::Import(changes) => {
                book.apply(changes, now.timestamp());
                let count: usize = changes.values().map(|days| days.len()).sum();
                format!("Daily totals imported: {count}. Only current cycles are summarized below.")
            }
        };
        let task = cx.background_spawn(async move {
            book.save(&history::directory().join(FILE))
                .map_err(|e| format!("Not saved: {e}"))?;
            Ok(book)
        });
        self.ai_operation(
            "Saving local records…",
            task,
            move |view, book| {
                view.book = Arc::new(book);
                view.mode = Mode::Home;
                view.saved = Some(saved);
            },
            cx,
        );
    }

    fn edit_plan(&mut self, id: Option<usize>, cx: &mut Context<Self>) {
        self.ai_mode(Mode::Edit(Editor::subscription(&self.ai.book, id)), cx);
    }

    fn set_day(&mut self, index: usize, date: NaiveDate, cx: &mut Context<Self>) {
        self.ai_mode(Mode::Edit(Editor::usage(&self.ai.book, index, date)), cx);
    }

    pub(super) fn ai_key(&mut self, k: &Keystroke, cx: &mut Context<Self>) -> bool {
        if k.modifiers.alt || k.modifiers.platform || self.ai.busy.is_some() || !self.ai.ready {
            return false;
        }
        match k.key.as_str() {
            "escape" => self.ai_mode(Mode::Home, cx),
            "pageup" | "pagedown" => return false,
            "enter" if matches!(self.ai.mode, Mode::Edit(_)) => self.save_ai(cx),
            "n" if k.modifiers.control && matches!(self.ai.mode, Mode::Home) => {
                self.edit_plan(None, cx)
            }
            "o" if k.modifiers.control && !self.ai.book.plans.is_empty() => {
                self.import_ai(None, cx)
            }
            _ => {
                let Mode::Edit(form) = &mut self.ai.mode else {
                    return false;
                };
                self.ai.error = form.key(k, cx).err();
                cx.notify();
            }
        }
        true
    }

    pub(super) fn ai_usage(&mut self, t: Theme, cx: &mut Context<Self>) -> Div {
        if !self.ai.ready && self.ai.busy.is_none() && self.ai.error.is_none() {
            self.load_ai(cx);
        }
        if let Some(label) = self.ai.busy {
            return t.empty(label);
        }
        let mut root = t.stack();
        if let Some(message) = &self.ai.error {
            root = root.child(t.dim(message).text_color(rgb(t.danger)));
        } else if let Some(message) = &self.ai.saved {
            root = root.child(t.dim(message).text_color(rgb(t.accent)));
        }
        if !self.ai.ready {
            return root.child(t.panel()
                .child(title("Local data could not be opened"))
                .child(t.dim(r"Check %LOCALAPPDATA%\Pulse\ai-usage.json and retry. Your file has not been replaced."))
                .child(row().child(t.button("ai-retry", "Retry", false)
                    .on_click(cx.listener(|this, _, _, cx| this.load_ai(cx))))));
        }
        match &self.ai.mode {
            Mode::Home => root.child(self.ai_home(t, cx)),
            Mode::Edit(editor) => root.child(self.ai_editor(editor, t, cx)),
            Mode::Import(changes) => root.child(self.ai_preview(changes, t, cx)),
            Mode::Remove { index, usage_only } => {
                let plan = &self.ai.book.plans[*index];
                let what = if *usage_only {
                    "Clear usage for"
                } else {
                    "Remove subscription"
                };
                let action = if *usage_only {
                    "Clear usage"
                } else {
                    "Remove subscription"
                };
                root.child(t.glow(t.danger)
                    .child(title(format!("{what} {}?", plan.name)))
                    .child(t.dim(format!(
                        "{} daily entries will be deleted locally. This cannot be undone. No online subscription will change.",
                        plan.days.len()
                    )))
                    .child(self.ai_actions(action, true, t, cx)))
            }
        }
    }

    fn ai_actions(
        &self,
        action: &'static str,
        destructive: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        row()
            .flex_wrap()
            .child(
                t.button("ai-cancel", "Cancel", destructive)
                    .on_click(cx.listener(|this, _, _, cx| this.ai_mode(Mode::Home, cx))),
            )
            .child(
                t.button("ai-save", action, !destructive)
                    .when(destructive, |button| button.text_color(rgb(t.danger)))
                    .on_click(cx.listener(|this, _, _, cx| this.save_ai(cx))),
            )
    }

    fn ai_home(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let book = &self.ai.book;
        let fee = Measure::Usd.format(book.plans.iter().map(|p| p.fee).sum());
        let mut tools = t
            .section("Subscriptions", book.plans.len())
            .flex_wrap()
            .child(div().flex_1())
            .child(
                t.button("ai-new", "Add subscription", true)
                    .on_click(cx.listener(|this, _, _, cx| this.edit_plan(None, cx))),
            );
        if !book.plans.is_empty() {
            tools = tools.child(
                t.button("ai-import", "Import JSON", false)
                    .on_click(cx.listener(|this, _, _, cx| this.import_ai(None, cx))),
            );
        }
        let mut root = t.stack().child(tools);
        if book.plans.is_empty() {
            return root.child(t.glow(t.accent)
                .child(title("Track your own AI allowances"))
                .child(t.dim("Add a subscription, monthly limit and reset day. Enter daily totals or import a local JSON file."))
                .child(t.dim("Pulse never signs in to a provider or reads account activity. Use a local label, not an account ID or key.")));
        }
        let totals = Measure::ALL.into_iter().filter_map(|unit| {
            let n = book.totals(unit, today);
            if n.plans == 0 {
                return None;
            }
            let value = |amount| {
                if n.reported == 0 {
                    "N/A".into()
                } else {
                    unit.format(amount)
                }
            };
            Some(
                t.inset_panel()
                    .child(
                        row()
                            .child(t.label(unit.name()).text_color(rgb(t.accent)))
                            .child(div().flex_1())
                            .child(t.caption(format!("{} of {} reporting", n.reported, n.plans))),
                    )
                    .child(t.grid(
                        3,
                        [
                            t.fact("Spent", value(n.spent)),
                            t.fact("Remaining", value(n.remaining)),
                            t.fact("Allowance", value(n.allowance)),
                        ],
                    )),
            )
        });
        root = root.child(t.panel()
            .child(row().flex_wrap().child(title("Current cycles"))
                .child(div().flex_1())
                .child(t.tag(format!("Fixed fees   {fee} / month"), t.accent)))
            .child(t.grid(self.layout.columns(500., 2), totals))
            .child(t.caption("Totals include only plans with entries this cycle. Allowances are not shared. Fees are separate from usage.")));
        let cards = book
            .plans
            .iter()
            .enumerate()
            .map(|(id, plan)| self.ai_plan(plan, id, today, t, cx));
        root.child(t.grid(self.layout.columns(485., 3), cards))
            .child(t.panel().id("ai-drop")
                .child(title("Drop a local JSON file here to preview"))
                .child(t.dim("Use an array of daily totals. Match each subscription by name and use its configured unit. No account data or credentials."))
                .child(t.caption(r#"[{"subscription":"name","date":"YYYY-MM-DD","used":42}]"#))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    if let [file] = paths.paths() {
                        this.import_ai(Some(file.clone()), cx);
                    } else {
                        this.ai.error = Some("Drop one local JSON file at a time.".into());
                        this.to_top();
                        cx.notify();
                    }
                })))
    }

    fn ai_plan(
        &self,
        plan: &Plan,
        id: usize,
        today: NaiveDate,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let cycle = plan.cycle(today);
        let unit = plan.unit;
        let usage = |amount| unit.format(amount);
        let spent = cycle.spent.map_or_else(|| "N/A".into(), usage);
        let remaining = cycle
            .spent
            .map_or_else(|| "N/A".into(), |n| usage(plan.allowance.saturating_sub(n)));
        let mut card = t
            .panel()
            .child(
                row()
                    .child(
                        title(&plan.name)
                            .min_w_0()
                            .truncate()
                            .id(("ai-title", id))
                            .tooltip(t.hint(&plan.name)),
                    )
                    .child(t.tag(unit.name(), t.sub))
                    .child(div().flex_1())
                    .child(t.dim(format!("{} / month", Measure::Usd.format(plan.fee)))),
            )
            .child(t.grid(
                3,
                [
                    t.fact("Spent", spent),
                    t.fact("Remaining", remaining),
                    t.fact("Allowance", usage(plan.allowance)),
                ],
            ));
        if let Some(used) = cycle.spent {
            let pct = used as f32 / plan.allowance as f32 * 100.;
            let label = if used > plan.allowance {
                format!("{} over", usage(used - plan.allowance))
            } else {
                format!("{pct:.1}%")
            };
            card = card.child(
                row()
                    .child(div().flex_1().child(t.gauge(t.capacity(pct), pct)))
                    .child(t.tag(label, t.capacity(pct))),
            );
        } else {
            card = card.child(t.dim("No usage entered for this cycle."));
        }
        let latest = cycle.latest.map_or_else(
            || "No usage reports".into(),
            |date| {
                let days = (today - date).num_days();
                if days == 0 {
                    "Latest entry today".into()
                } else {
                    format!("Last entry {date}   /   {days}d old")
                }
            },
        );
        let mut freshness = row().flex_wrap().child(t.dim(latest).text_color(rgb(
            if cycle.latest == Some(today) {
                t.accent
            } else {
                t.warning
            },
        )));
        if let Some(at) = plan.updated {
            freshness = freshness.child(t.caption(format!("Saved {}", time(at))));
        }
        card.child(t.dim(format!("From {}   /   Resets {}", cycle.start, cycle.reset)))
            .child(freshness)
            .child(
                row()
                    .flex_wrap()
                    .child(
                        t.button(("ai-day", id), "Daily usage", true)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_day(id, Local::now().date_naive(), cx)
                            })),
                    )
                    .child(
                        t.button(("ai-edit", id), "Edit", false).on_click(
                            cx.listener(move |this, _, _, cx| this.edit_plan(Some(id), cx)),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        t.button(("ai-remove", id), "Remove…", false)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ai_mode(
                                    Mode::Remove {
                                        index: id,
                                        usage_only: false,
                                    },
                                    cx,
                                );
                            })),
                    ),
            )
    }

    fn ai_editor(&self, form: &Editor, t: Theme, cx: &mut Context<Self>) -> Div {
        let mut panel = t.panel();
        let plans = &self.ai.book.plans;
        let mut history = None;
        let action = match form.goal {
            Goal::Subscription(id) => {
                let locked = id.is_some_and(|i| !plans[i].days.is_empty());
                let mut units = t.segmented();
                for (i, unit) in Measure::ALL.into_iter().enumerate() {
                    if locked && unit != form.unit {
                        continue;
                    }
                    units = units.child(
                        t.segment(("ai-unit", i), unit.name(), form.unit == unit)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Mode::Edit(editor) = &mut this.ai.mode {
                                    editor.unit = unit;
                                    cx.notify();
                                }
                            })),
                    );
                }
                panel = panel.child(title(if id.is_some() { "Edit subscription" } else { "Add subscription" }))
                    .child(row().flex_wrap().child(t.label("Allowance unit")).child(units))
                    .child(t.dim(if locked {
                        "Usage exists, so units are locked. Clear usage under Daily usage to change them."
                    } else {
                        "Use whole requests, tokens or credits, or a USD budget with up to two decimal places."
                    }))
                    .child(form.inputs(t, cx))
                    .child(t.dim("Use a monthly fee of 0 for a free plan. A reset day beyond the end of a month uses that month’s last day."));
                "Save subscription"
            }
            Goal::Usage(id) => {
                let plan = &plans[id];
                let note = form.previous(plan).map_or_else(
                    || "Enter the entire amount for one day, not a running total.".into(),
                    |old| format!("Saving will replace the existing total of {old} for this day."),
                );
                panel = panel
                    .child(title(format!("Daily usage   /   {}", plan.name)))
                    .child(t.dim(format!("{}   /   {note}", plan.unit.name())))
                    .child(form.inputs(t, cx));
                if !plan.days.is_empty() {
                    let mut rows = t.table(
                        t.heading()
                            .child(text_cell("Date"))
                            .child(cell(plan.unit.name(), 195.))
                            .child(cell("Edit", 64.)),
                    );
                    for (i, (&day, &amount)) in plan.days.iter().rev().take(31).enumerate() {
                        rows = rows.child(
                            t.action_row(i, ("ai-report", i))
                                .child(text_cell(day.to_string()))
                                .child(cell(plan.unit.format(amount), 195.))
                                .child(cell("›", 64.))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.set_day(id, day, cx)),
                                ),
                        );
                    }
                    history = Some(
                        t.panel()
                            .child(
                                row()
                                    .child(title("Last 31 reported days"))
                                    .child(div().flex_1())
                                    .child(
                                        t.button("ai-clear", "Clear all usage…", false).on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.ai_mode(
                                                    Mode::Remove {
                                                        index: id,
                                                        usage_only: true,
                                                    },
                                                    cx,
                                                );
                                            }),
                                        ),
                                    ),
                            )
                            .child(rows),
                    );
                }
                "Save daily total"
            }
        };
        t.stack().child(panel
            .child(t.caption("Tab to move   /   Ctrl+A to select   /   Enter to save   /   Esc to cancel"))
            .child(self.ai_actions(action, false, t, cx)))
            .children(history)
    }

    fn ai_preview(&self, changes: &Changes, t: Theme, cx: &mut Context<Self>) -> Div {
        let mut preview = t.panel()
            .child(title("Review daily totals"))
            .child(t.dim("Import replaces only the listed subscription dates. Other dates stay unchanged. Totals below cover the incoming dates, not entire billing cycles."));
        for (&id, days) in changes {
            let plan = &self.ai.book.plans[id];
            let old = days.keys().filter_map(|day| plan.days.get(day));
            let replaced = old.clone().count();
            let (Some(first), Some(last)) = (days.keys().next(), days.keys().next_back()) else {
                continue;
            };
            preview = preview.child(
                t.inset_panel()
                    .child(title(&plan.name))
                    .child(t.dim(format!(
                        "{first} to {last}   /   {} dates   /   {replaced} replacements   /   {}",
                        days.len(),
                        plan.unit.name()
                    )))
                    .child(t.grid(
                        2,
                        [
                            t.fact(
                                "Previous total",
                                if replaced == 0 {
                                    "No matching days".into()
                                } else {
                                    plan.unit.format(old.sum())
                                },
                            ),
                            t.fact("Incoming total", plan.unit.format(days.values().sum())),
                        ],
                    )),
            );
        }
        preview.child(self.ai_actions("Apply import", false, t, cx))
    }
}
