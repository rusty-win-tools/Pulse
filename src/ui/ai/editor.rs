use super::*;
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Subscription(Option<usize>),
    Usage(usize),
}

pub(super) struct Editor {
    pub goal: Goal,
    pub unit: Measure,
    fields: Vec<(&'static str, String)>,
    focus: usize,
    anchor: usize,
    caret: usize,
}

impl Editor {
    pub fn subscription(book: &Ledger, id: Option<usize>) -> Self {
        let plan = id.map(|i| &book.plans[i]);
        let unit = plan.map_or(Measure::Requests, |p| p.unit);
        Self::new(
            Goal::Subscription(id),
            unit,
            vec![
                (
                    "Subscription name",
                    plan.map_or_else(String::new, |p| p.name.clone()),
                ),
                (
                    "Monthly allowance",
                    plan.map_or_else(String::new, |p| unit.input(p.allowance)),
                ),
                (
                    "Monthly fee (USD)",
                    plan.map_or_else(|| "0.00".into(), |p| Measure::Usd.input(p.fee)),
                ),
                (
                    "Reset day (1–31)",
                    plan.map_or_else(|| "1".into(), |p| p.day.to_string()),
                ),
            ],
            0,
        )
    }

    pub fn usage(book: &Ledger, id: usize, date: NaiveDate) -> Self {
        let plan = &book.plans[id];
        let amount = plan
            .days
            .get(&date)
            .map(|&n| plan.unit.input(n))
            .unwrap_or_default();
        Self::new(
            Goal::Usage(id),
            plan.unit,
            vec![
                ("Date (YYYY-MM-DD)", date.to_string()),
                ("Total for this date", amount),
            ],
            1,
        )
    }

    fn new(goal: Goal, unit: Measure, fields: Vec<(&'static str, String)>, focus: usize) -> Self {
        let caret = fields[focus].1.len();
        Self {
            goal,
            unit,
            fields,
            focus,
            anchor: 0,
            caret,
        }
    }

    pub fn apply(&self, book: &mut Ledger, today: NaiveDate, now: i64) -> Result<(), String> {
        let value = |i: usize| self.fields[i].1.as_str();
        match self.goal {
            Goal::Subscription(index) => {
                let plan = Plan::new(value(0), self.unit, value(1), value(2), value(3))?;
                book.configure(index, plan)
            }
            Goal::Usage(index) => {
                let day = value(0)
                    .trim()
                    .parse()
                    .map_err(|_| "Use a date in YYYY-MM-DD format.")?;
                book.plans[index].entry(day, value(1), today, now)
            }
        }
    }

    pub fn previous(&self, plan: &Plan) -> Option<String> {
        let day = self.fields[0].1.trim().parse::<NaiveDate>().ok()?;
        Some(plan.unit.format(*plan.days.get(&day)?))
    }

    fn select(&mut self, field: usize) {
        self.focus = field;
        self.anchor = 0;
        self.caret = self.fields[field].1.len();
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn replace(&mut self, input: &str) -> Result<(), String> {
        let range = self.selection();
        let text = &mut self.fields[self.focus].1;
        if input.len() > 192
            || input.contains(char::is_control)
            || text.chars().count() - text[range.clone()].chars().count() + input.chars().count()
                > 48
        {
            return Err("Use a single line of at most 48 characters.".into());
        }
        self.caret = range.start + input.len();
        self.anchor = self.caret;
        text.replace_range(range, input);
        Ok(())
    }

    pub fn key(&mut self, k: &Keystroke, cx: &mut App) -> Result<(), String> {
        let text = &self.fields[self.focus].1;
        let selection = self.selection();
        let key = k.key.as_str();
        if k.modifiers.control {
            match key {
                "a" => self.select(self.focus),
                "v" => {
                    if let Some(value) = cx.read_from_clipboard().and_then(|c| c.text()) {
                        self.replace(value.trim_end_matches(['\n', '\r']))?;
                    }
                }
                "x" | "c" if !selection.is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text[selection].to_owned()));
                    if key == "x" {
                        self.replace("")?;
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        let left = text.floor_char_boundary(self.caret.saturating_sub(1));
        let right = text.ceil_char_boundary(self.caret + 1);
        match key {
            "tab" => {
                let count = self.fields.len();
                let step = if k.modifiers.shift { count - 1 } else { 1 };
                self.select((self.focus + step) % count);
            }
            "left" | "right" | "home" | "end" => {
                let collapse = !selection.is_empty() && !k.modifiers.shift;
                self.caret = match key {
                    "home" => 0,
                    "end" => text.len(),
                    "left" if collapse => selection.start,
                    "right" if collapse => selection.end,
                    "left" => left,
                    _ => right,
                };
                if !k.modifiers.shift {
                    self.anchor = self.caret;
                }
            }
            "delete" | "backspace" => {
                if selection.is_empty() {
                    self.anchor = if key == "delete" { right } else { left };
                }
                self.replace("")?;
            }
            "space" => self.replace(" ")?,
            _ => {
                if let Some(input) = &k.key_char {
                    self.replace(input)?;
                }
            }
        }
        Ok(())
    }

    pub fn inputs(&self, t: Theme, cx: &mut Context<Dashboard>) -> Div {
        let mut fields = col().gap(px(tokens::COLUMN_GAP));
        for (i, (label, text)) in self.fields.iter().enumerate() {
            let active = self.focus == i;
            let mut input = row()
                .id(("ai-field", i))
                .h(px(t.scale.control))
                .gap_0()
                .flex_1()
                .min_w_0()
                .px_3()
                .bg(rgb(t.base))
                .rounded(px(tokens::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(if active { t.accent } else { t.line }))
                .whitespace_nowrap()
                .overflow_hidden()
                .cursor_text()
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus);
                    if let Mode::Edit(form) = &mut this.ai.mode {
                        form.select(i);
                        cx.notify();
                    }
                }));
            if active {
                let range = self.selection();
                let selection = if range.is_empty() {
                    div().w(px(1.5)).h(px(t.scale.body + 4.)).bg(rgb(t.accent))
                } else {
                    div()
                        .bg(rgb(t.accent))
                        .text_color(rgb(t.base))
                        .child(text[range.clone()].to_owned())
                };
                input = input
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(text[..range.start].to_owned()),
                    )
                    .child(selection.flex_shrink_0())
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(text[range.end..].to_owned()),
                    );
            } else {
                input = input.child(div().min_w_0().truncate().child(text.clone()));
            }
            fields = fields.child(
                row()
                    .child(t.label(*label).w(px(180.)).flex_shrink_0())
                    .child(input),
            );
        }
        fields
    }
}

#[cfg(test)]
mod tests {
    use super::{Editor, Ledger, NaiveDate};

    #[test]
    fn editor_replaces_selected_text_without_splitting_unicode_and_rejects_multiline_paste() {
        let mut editor = Editor::subscription(&Ledger::default(), None);
        editor.replace("Local 日常").unwrap();
        editor.anchor = "Local ".len();
        editor.replace("AI").unwrap();
        assert_eq!(editor.fields[0].1, "Local AI");
        editor.select(0);
        assert!(editor.replace("one\ntwo").is_err());
        assert_eq!(editor.fields[0].1, "Local AI");
        editor.replace("日常").unwrap();
        editor.select(1);
        editor.replace("10").unwrap();
        let mut book = Ledger::default();
        editor.apply(&mut book, NaiveDate::default(), 0).unwrap();
        assert_eq!(book.plans[0].name, "日常");
    }
}
