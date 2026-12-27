use super::*;

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub nav: f32,
    pub rail: f32,
    pub body: f32,
    pub inset: f32,
    pub can_show_rail: bool,
    pub large: bool,
}

impl Layout {
    pub fn new(width: f32, show_rail: bool, collapsed: bool) -> Self {
        let large = width >= 1840.;
        let compact = width < 1080.;
        let expanded_nav = if large {
            244.
        } else if compact {
            184.
        } else {
            216.
        };
        let inset = if large {
            32.
        } else if compact {
            16.
        } else {
            22.
        };
        let nav = if collapsed {
            tokens::ICON_RAIL
        } else {
            expanded_nav
        };
        let workspace = width - nav - 2. * inset;
        // Collapsing navigation should never open the live panel and shrink the page.
        let can_show_rail = width - expanded_nav - 2. * inset >= 1100.;
        let rail = if !show_rail || !can_show_rail {
            0.
        } else if large {
            (workspace - tokens::PREFERRED_BODY).clamp(300., tokens::MAX_RAIL)
        } else {
            260.
        };
        let body = (workspace - rail).max(0.);
        Self {
            nav,
            rail,
            body,
            inset,
            can_show_rail,
            large,
        }
    }

    pub fn columns(self, min_width: f32, max: usize) -> usize {
        let gap = self.scale().gap;
        (((self.body + gap) / (min_width + gap)) as usize).clamp(1, max)
    }

    pub fn column_width(self, columns: usize) -> f32 {
        let gap = self.scale().gap;
        (self.body + gap) / columns.max(1) as f32 - gap
    }

    pub fn resource_columns(self) -> usize {
        let width = if self.large { 220. } else { 192. };
        if self.columns(width, 4) == 4 { 4 } else { 2 }
    }

    pub fn rail_columns(self) -> usize {
        if self.rail >= tokens::DUAL_RAIL { 2 } else { 1 }
    }

    pub fn scale(self) -> tokens::Scale {
        tokens::Scale::new(self.large)
    }
}

pub(super) fn dot(color: u32) -> Div {
    div()
        .size(px(8.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(color))
}
pub(super) fn icon(symbol: &'static str) -> Div {
    div()
        .font_family("Segoe Fluent Icons")
        .font_weight(FontWeight::NORMAL)
        .text_size(px(tokens::ICON))
        .line_height(px(20.))
        .w(px(20.))
        .text_center()
        .flex_shrink_0()
        .child(symbol)
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn row() -> Div {
    div().flex().items_center().gap(px(tokens::COLUMN_GAP))
}
pub(super) fn title(s: impl Into<String>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(tokens::SECTION))
        .child(s.into())
}
pub(super) fn text_cell(text: impl Into<String>) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .max_w(px(tokens::TEXT_COLUMN))
        .truncate()
        .child(text.into())
}
pub(super) fn cell(label: impl Into<String>, width: f32) -> Div {
    div()
        .w(px(width))
        .flex_shrink_0()
        .pr(px(tokens::CELL_INSET))
        .truncate()
        .text_right()
        .child(label.into())
}

pub(super) fn typeface() -> Font {
    Font {
        features: FontFeatures(Arc::new(vec![("tnum".into(), 1)])),
        ..font("Segoe UI")
    }
}

struct Hint(Theme, String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.0;
        t.inset_panel()
            .max_w(px(440.))
            .whitespace_normal()
            .font(typeface())
            .text_size(px(t.scale.label))
            .text_color(rgb(t.ink))
            .shadow_md()
            .child(self.1.clone())
    }
}

impl Theme {
    pub(super) fn hint(self, text: &str) -> impl Fn(&mut Window, &mut App) -> AnyView + use<> {
        let text = text.to_owned();
        move |_, cx| cx.new(|_| Hint(self, text.clone())).into()
    }

    pub(super) fn stack(self) -> Div {
        col().gap(px(self.scale.gap)).min_w_0()
    }

    pub(super) fn grid<E: Styled + IntoElement>(
        self,
        columns: usize,
        tiles: impl IntoIterator<Item = E>,
    ) -> Div {
        let mut tiles: Vec<_> = tiles.into_iter().collect();
        let columns = columns.min(tiles.len()).max(1);
        let tail = tiles.len() % columns;
        if tail == 0 {
            return self.fixed_grid(columns, tiles);
        }
        let last = tiles.split_off(tiles.len() - tail);
        self.fixed_grid(columns, tiles)
            .child(self.fixed_grid(tail, last).col_span_full())
    }

    fn fixed_grid<E: Styled + IntoElement>(
        self,
        columns: usize,
        tiles: impl IntoIterator<Item = E>,
    ) -> Div {
        div()
            .grid()
            .grid_cols(columns.max(1) as u16)
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap(px(self.scale.gap))
            .children(tiles.into_iter().map(|item| item.min_w_0()))
    }

    pub(super) fn properties(self, columns: usize, fields: impl IntoIterator<Item = Div>) -> Div {
        let rows = fields.into_iter().enumerate().map(|(i, field)| {
            let field = field
                .min_h(px(self.scale.control))
                .py(px(tokens::CELL_INSET));
            if i < columns {
                field
            } else {
                field
                    .border_t_1()
                    .border_color(rgb(tint(self.panel, self.line, 0.72)))
            }
        });
        self.fixed_grid(columns, rows).gap_y(px(0.))
    }

    pub(super) fn panel(self) -> Div {
        col()
            .min_w_0()
            .flex_shrink_0()
            .gap(px(tokens::GAP))
            .p(px(self.scale.inset))
            .rounded(px(tokens::CARD_RADIUS))
            .border_1()
            .border_color(rgb(self.line))
            .bg(rgb(self.panel))
    }

    pub(super) fn glow(self, color: u32) -> Div {
        self.panel()
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgb(tint(self.panel, color, 0.055)), 0.),
                linear_color_stop(rgb(self.panel), 0.72),
            ))
            .border_color(rgb(tint(self.line, color, 0.09)))
    }

    pub(super) fn inset_panel(self) -> Div {
        self.panel()
            .bg(rgb(self.base))
            .rounded(px(tokens::CONTROL_RADIUS))
            .p(px(tokens::COLUMN_GAP))
            .gap(px(tokens::SPACE))
    }

    pub(super) fn dim(self, text: impl Into<String>) -> Div {
        div()
            .text_color(rgb(self.sub))
            .text_size(px(self.scale.label))
            .child(text.into())
    }

    pub(super) fn control(self, id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
        row()
            .id(id)
            .justify_center()
            .flex_shrink_0()
            .rounded(px(tokens::CONTROL_RADIUS))
            .h(px(self.scale.control))
            .px_3()
            .text_size(px(self.scale.body))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .whitespace_nowrap()
            .border_1()
            .border_color(rgb(if active {
                tint(self.line, self.accent, 0.32)
            } else {
                self.line
            }))
            .bg(rgb(if active { self.hover } else { self.surface }))
            .text_color(rgb(if active { self.accent } else { self.ink }))
            .hover(move |s| {
                s.border_color(rgb(tint(self.line, self.accent, 0.6)))
                    .text_color(rgb(self.accent))
            })
    }

    pub(super) fn button(
        self,
        id: impl Into<ElementId>,
        text: impl Into<String>,
        active: bool,
    ) -> Stateful<Div> {
        self.control(id, active).child(text.into())
    }

    pub(super) fn segmented(self) -> Div {
        row()
            .flex_wrap()
            .p(px(3.))
            .gap(px(3.))
            .rounded(px(tokens::CONTROL_RADIUS + 2.))
            .border_1()
            .border_color(rgb(self.line))
            .bg(rgb(self.panel))
    }

    pub(super) fn segment(
        self,
        id: impl Into<ElementId>,
        text: impl Into<String>,
        active: bool,
    ) -> Stateful<Div> {
        self.button(id, text, active)
            .border_0()
            .h(px(self.scale.control - 6.))
            .bg(rgb(if active { self.hover } else { self.panel }))
            .text_color(rgb(if active { self.accent } else { self.sub }))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |s| s.bg(rgb(if active { self.hover } else { self.surface })))
    }

    pub(super) fn series_heading(self, label: impl Into<String>, color: u32) -> Div {
        row()
            .w_full()
            .flex_shrink_0()
            .child(dot(color))
            .child(self.label(label).min_w_0().flex_1().truncate())
    }

    pub(super) fn metric(self, label: &str, mut series: Trend) -> Div {
        let color = series.color;
        let peak = series.points.iter().flatten().copied().reduce(f32::max);
        let value = series.current();
        let note = series
            .note
            .take()
            .unwrap_or_else(|| format!("Peak   {}", series.unit.format(peak)));
        self.glow(color)
            .gap_2()
            .child(self.series_heading(label, color))
            .child(self.readout(value, self.scale.value))
            .child(self.plot(series))
            .child(self.dim(note).w_full().flex_shrink_0().whitespace_normal())
    }

    pub(super) fn compact_trend(self, label: impl Into<String>, series: Trend) -> Div {
        col()
            .min_w_0()
            .gap(px(tokens::SPACE))
            .child(
                self.series_heading(label, series.color).child(
                    div()
                        .flex_shrink_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_nowrap()
                        .child(series.current()),
                ),
            )
            .child(self.plot(series))
    }

    pub(super) fn activity_tile(self, label: impl Into<String>, series: Trend) -> Div {
        let current = series.current();
        let (total, count, peak) = series
            .points
            .iter()
            .flatten()
            .fold((0., 0usize, 0f32), |(sum, n, peak), &v| {
                (sum + v, n + 1, peak.max(v))
            });
        let summary = if count == 0 {
            "No samples".to_owned()
        } else {
            format!("Avg {:.0}%    Peak {peak:.0}%", total / count as f32)
        };
        self.glow(series.color)
            .p(px(tokens::GAP))
            .gap_2()
            .child(
                row()
                    .child(self.label(label).min_w_0().flex_1().truncate())
                    .child(title(current).flex_shrink_0().whitespace_nowrap()),
            )
            .child(self.plot(series))
            .child(self.caption(summary).whitespace_normal())
    }

    pub(super) fn identity(self, name: impl Into<String>, description: impl Into<String>) -> Div {
        let name = col()
            .min_w_0()
            .flex_1()
            .max_w(px(tokens::TEXT_COLUMN))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(name.into()),
            );
        let description = description.into();
        if description.is_empty() {
            name
        } else {
            name.child(self.dim(description).truncate())
        }
    }

    pub(super) fn named_cell(
        self,
        id: impl Into<ElementId>,
        name: &str,
        detail: &str,
    ) -> Stateful<Div> {
        let hint = if detail.is_empty() {
            name.to_owned()
        } else {
            format!("{name}\n{detail}")
        };
        self.identity(name, detail).id(id).tooltip(self.hint(&hint))
    }

    pub(super) fn status_cell(self, label: &str, color: u32, width: f32) -> Div {
        row()
            .w(px(width))
            .flex_shrink_0()
            .child(self.tag(label, color).max_w_full().truncate())
    }

    pub(super) fn empty(self, text: impl Into<String>) -> Div {
        self.panel().items_center().py_5().child(self.dim(text))
    }

    pub(super) fn gauge(self, color: u32, v: f32) -> Div {
        div()
            .w_full()
            .h(px(7.))
            .rounded_full()
            .bg(rgb(self.line))
            .child(
                div()
                    .h_full()
                    .rounded_full()
                    .bg(rgb(color))
                    .w(relative((v / 100.).clamp(0., 1.))),
            )
    }

    pub(super) fn fact(self, name: &str, value: impl Into<String>) -> Div {
        col()
            .min_w_0()
            .gap_1()
            .child(self.dim(name))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(value.into()))
    }

    pub(super) fn stat(self, name: &str, value: impl Into<String>) -> Div {
        self.property(name, value, false)
    }

    pub(super) fn measurement(self, name: &str, value: impl Into<String>) -> Div {
        self.property(name, value, true)
    }

    fn property(self, name: &str, value: impl Into<String>, numeric: bool) -> Div {
        let value = div()
            .flex_1()
            .min_w_0()
            .whitespace_normal()
            .font_weight(FontWeight::MEDIUM)
            .child(value.into());
        row()
            .min_w_0()
            .gap(px(tokens::GAP))
            .child(
                self.dim(name)
                    .w(relative(if numeric { 0.55 } else { 0.4 }))
                    .max_w(px(265.))
                    .flex_shrink_0(),
            )
            .child(if numeric { value.text_right() } else { value })
    }

    pub(super) fn label(self, text: impl Into<String>) -> Div {
        self.dim(text).font_weight(FontWeight::SEMIBOLD)
    }
    pub(super) fn caption(self, text: impl Into<String>) -> Div {
        self.dim(text).text_size(px(self.scale.caption))
    }

    pub(super) fn tag(self, text: impl Into<String>, color: u32) -> Div {
        self.label(text)
            .px_2()
            .py(px(3.))
            .flex_shrink_0()
            .whitespace_nowrap()
            .rounded(px(tokens::TAG_RADIUS))
            .bg(rgb(tint(self.panel, color, 0.12)))
            .text_color(rgb(color))
    }

    pub(super) fn section(self, heading: impl Into<String>, count: usize) -> Div {
        row()
            .child(title(heading))
            .child(self.tag(count.to_string(), self.sub))
    }

    pub(super) fn divider(self) -> Div {
        div().w_full().flex_shrink_0().h(px(1.)).bg(rgb(self.line))
    }

    pub(super) fn heading(self) -> Div {
        self.table_line()
            .h(px(self.scale.control))
            .text_size(px(self.scale.label))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(self.sub))
            .bg(rgb(self.surface))
            .rounded(px(tokens::CONTROL_RADIUS))
    }

    fn table_line(self) -> Div {
        row()
            .w_full()
            .flex_shrink_0()
            .justify_between()
            .px(px(tokens::ROW_INSET))
            .whitespace_nowrap()
    }

    pub(super) fn table(self, header: Div) -> Div {
        col()
            .min_w_0()
            .rounded(px(tokens::CONTROL_RADIUS))
            .overflow_hidden()
            .bg(rgb(self.panel))
            .child(header)
    }

    pub(super) fn table_row(self, index: usize) -> Div {
        self.table_line()
            .h(px(self.scale.row))
            .text_size(px(self.scale.body))
            .border_b_1()
            .border_color(rgb(tint(self.panel, self.line, 0.72)))
            .bg(rgb(if index.is_multiple_of(2) {
                self.panel
            } else {
                tint(self.panel, self.base, 0.38)
            }))
    }

    pub(super) fn action_row(self, index: usize, id: impl Into<ElementId>) -> Stateful<Div> {
        self.table_row(index)
            .id(id)
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(self.hover)))
    }

    pub(super) fn usage_cell(self, text: String, width: f32, metric: usize, value: f32) -> Div {
        let scale = [50., 2_147_483_648., 52_428_800., 80.][metric];
        self.heat_cell(text, width, metric, value / scale)
    }

    pub(super) fn heat_cell(self, text: String, width: f32, metric: usize, fraction: f32) -> Div {
        let cell = cell(text, width);
        if fraction <= 0. {
            return cell;
        }
        cell.py(px(2.))
            .bg(rgb(tint(
                self.panel,
                self.series(metric),
                0.04 + 0.22 * fraction.min(1.).sqrt(),
            )))
            .rounded(px(tokens::TAG_RADIUS))
    }

    pub(super) fn sort_label(
        self,
        id: impl Into<ElementId>,
        label: &str,
        width: f32,
        ascending: Option<bool>,
    ) -> Stateful<Div> {
        let mut button = row()
            .id(id)
            .gap_1()
            .h_full()
            .rounded(px(tokens::TAG_RADIUS))
            .whitespace_nowrap()
            .cursor_pointer()
            .flex_shrink_0()
            .text_color(rgb(if ascending.is_some() {
                self.accent
            } else {
                self.sub
            }))
            .hover(move |s| {
                s.text_color(rgb(self.ink))
                    .bg(rgb(tint(self.surface, self.ink, 0.065)))
            });
        button = if width == 0. {
            button.flex_1().min_w_0().max_w(px(tokens::TEXT_COLUMN))
        } else {
            button.w(px(width)).pr(px(tokens::CELL_INSET)).justify_end()
        };
        if let Some(up) = ascending {
            button = button.child(
                icon(if up { "\u{e70e}" } else { "\u{e70d}" })
                    .w(px(12.))
                    .text_size(px(11.)),
            );
        }
        button.child(label.to_owned())
    }

    pub(super) fn readout(self, value: impl Into<String>, size: f32) -> Div {
        let value = value.into();
        let (digits, unit) = value.split_once(' ').unwrap_or((&value, ""));
        let mut result = row()
            .gap_1()
            .items_baseline()
            .whitespace_nowrap()
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                div()
                    .text_size(px(size))
                    .line_height(px(size * 1.25))
                    .child(digits.to_owned()),
            );
        if !unit.is_empty() {
            result = result.child(self.label(unit).text_size(px((size * 0.56).max(13.))));
        }
        result
    }
}

impl Dashboard {
    pub(super) fn virtual_table(&self, t: Theme, header: Div, list: UniformList) -> Div {
        t.table(header).min_h_0().flex_1().child(
            list.track_scroll(self.scroll.clone())
                .w_full()
                .flex_1()
                .min_h_0(),
        )
    }

    pub(super) fn task_table<'a>(
        &self,
        t: Theme,
        tasks: impl IntoIterator<Item = &'a Process>,
        metrics: &[usize],
        cx: &mut Context<Self>,
    ) -> Div {
        let widths = if t.large {
            [70., 108., 116., 70.]
        } else {
            [58., 88., 98., 58.]
        };
        let pid = if t.large { 68. } else { 58. };
        let mut heading = t
            .heading()
            .child(text_cell("Process"))
            .child(cell("PID", pid));
        for &metric in metrics {
            heading = heading.child(cell(
                ["CPU", "Memory", "I/O", "GPU"][metric],
                widths[metric],
            ));
        }
        let mut table = t.table(heading);
        for (i, p) in tasks.into_iter().enumerate() {
            let mut line = t
                .action_row(i, ("process-link", p.pid as usize))
                .child(text_cell(&p.name))
                .child(cell(p.pid.to_string(), pid).text_color(rgb(t.sub)));
            for &metric in metrics {
                line = line.child(t.usage_cell(
                    p.display(metric),
                    widths[metric],
                    metric,
                    p.metric(metric),
                ));
            }
            table = table.child(self.bind_target(line, apps::Target::task(p), cx));
        }
        table
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, tokens};
    #[test]
    fn layout_fits_columns_inside_the_actual_workspace() {
        for width in [
            900., 1050., 1100., 1360., 1600., 1840., 1920., 3065.6, 3072., 3840., 5120.,
        ] {
            for rail in [false, true] {
                for collapsed in [false, true] {
                    let layout = Layout::new(width, rail, collapsed);
                    let used = layout.nav + layout.rail + layout.body + 2. * layout.inset;
                    assert!((used - width).abs() < 0.001, "{width} wide, {used} used");
                    assert!(layout.body >= 680.);
                    assert!(layout.rail <= tokens::MAX_RAIL);
                    let n = layout.columns(260., 4) as f32;
                    assert!(n * 260. + (n - 1.) * layout.scale().gap <= layout.body);
                }
            }
        }
        assert!(
            Layout::new(1400., true, false).columns(260., 4)
                < Layout::new(1400., false, false).columns(260., 4)
        );
    }

    #[test]
    fn resource_cards_reflow_in_pairs_and_the_live_panel_uses_surplus_width() {
        let compact = Layout::new(900., true, false);
        assert_eq!(compact.resource_columns(), 2);
        assert_eq!(compact.rail, 0.);
        for width in [1040., 1050., 1080., 1100., 1360., 1840., 2560., 3072.] {
            let layout = Layout::new(width, true, false);
            assert_eq!(layout.resource_columns(), 4);
        }
        let wide = Layout::new(2560., true, false);
        let ultra = Layout::new(3072., true, false);
        assert_eq!(wide.rail_columns(), 1);
        assert_eq!(ultra.rail_columns(), 2);
        assert!(ultra.body > wide.body);
        assert!(ultra.rail > wide.rail);
        assert_eq!(Layout::new(3072., false, false).rail, 0.);
    }

    #[test]
    fn collapsing_navigation_keeps_the_live_panel_independent() {
        for width in [900., 1200., 1359., 1360., 1840., 2560., 3072.] {
            for live in [false, true] {
                let expanded = Layout::new(width, live, false);
                let collapsed = Layout::new(width, live, true);
                assert!(collapsed.nav < expanded.nav);
                assert_eq!(collapsed.rail > 0., expanded.rail > 0.);
                assert!(collapsed.body >= expanded.body);
                assert!(
                    collapsed.nav + collapsed.rail + collapsed.body + 2. * collapsed.inset <= width
                );
            }
        }
    }
}
