use super::*;

#[derive(Clone, Copy)]
pub(super) enum Unit {
    Percent,
    Bytes,
    Rate,
    Number(&'static str),
}

impl Unit {
    pub fn format(self, value: Option<f32>) -> String {
        match self {
            Self::Percent => monitor::percent(value),
            Self::Bytes => value.map_or_else(|| "N/A".into(), monitor::bytes),
            Self::Rate => monitor::throughput(value),
            Self::Number(suffix) => details::number(value, suffix),
        }
    }
}

pub(super) struct Trend {
    pub points: Vec<Option<f32>>,
    pub color: u32,
    pub unit: Unit,
    pub note: Option<String>,
    limit: f32,
    height: f32,
    marks: Vec<usize>,
}
impl Trend {
    pub fn new(points: Vec<Option<f32>>, color: u32, unit: Unit) -> Self {
        let limit = match unit {
            Unit::Percent => 100.,
            _ => points.iter().flatten().copied().fold(0., f32::max),
        };
        Self {
            points,
            color,
            unit,
            limit,
            height: tokens::PLOT,
            marks: Vec::new(),
            note: None,
        }
    }
    pub fn scale(mut self, max: f32) -> Self {
        self.limit = max;
        self
    }
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
    pub fn marks(mut self, indices: &[usize]) -> Self {
        self.marks.extend_from_slice(indices);
        self
    }
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn current(&self) -> String {
        self.unit.format(self.points.last().copied().flatten())
    }

    fn paint(
        &self,
        t: Theme,
        bounds: Bounds<Pixels>,
        hovered: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = f32::from(bounds.size.width) - 6.;
        let height = f32::from(bounds.size.height) - 6.;
        if width <= 0. || height <= 0. {
            return;
        }
        let origin = bounds.origin + point(px(3.), px(3.));
        let at = |x: f32, y: f32| origin + point(px(x), px(y));
        let steps = if height < 38. { 1 } else { 3 };
        for i in 0..=steps {
            let y = height * i as f32 / steps as f32;
            window.paint_quad(fill(
                Bounds::new(at(0., y), size(px(width), px(1.))),
                rgb(t.line),
            ));
        }
        let n = self.points.len();
        if n == 0 {
            return;
        }
        let x = |i: usize| {
            if n == 1 {
                width
            } else {
                width * i as f32 / (n - 1) as f32
            }
        };
        let y = |v: f32| height * (1. - (v / self.limit.max(f32::EPSILON)).clamp(0., 1.));
        let marker = |i, v, window: &mut Window| {
            let rect = Bounds::new(at(x(i) - 2.5, y(v) - 2.5), size(px(5.), px(5.)));
            window.paint_quad(fill(rect, rgb(self.color)).corner_radii(px(3.)));
        };
        // Start a separate path after a gap; an unavailable counter is not a zero.
        let mut start = 0;
        while start < n {
            let Some(first) = self.points[start] else {
                start += 1;
                continue;
            };
            let mut stroke = PathBuilder::stroke(px(if height < 38. { 1.5 } else { 2. }));
            let mut area = PathBuilder::fill();
            area.move_to(at(x(start), height));
            area.line_to(at(x(start), y(first)));
            stroke.move_to(at(x(start), y(first)));
            let mut end = start + 1;
            while let Some(&Some(value)) = self.points.get(end) {
                let p = at(x(end), y(value));
                stroke.line_to(p);
                area.line_to(p);
                end += 1;
            }
            if end > start + 1 {
                area.line_to(at(x(end - 1), height));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(path, rgba((self.color << 8) | 0x1c));
                }
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, rgb(self.color));
                }
            }
            if end == n || end == start + 1 {
                marker(end - 1, self.points[end - 1].unwrap(), window);
            }
            start = end + 1;
        }
        for &i in &self.marks {
            window.paint_quad(fill(
                Bounds::new(at(x(i) - 1., 0.), size(px(2.), px(height))),
                rgba((t.warning << 8) | 0xdb),
            ));
        }
        if hovered {
            let pos = (f32::from(window.mouse_position().x - origin.x) / width).clamp(0., 1.);
            let i = (pos * (n - 1) as f32).round() as usize;
            window.paint_quad(fill(
                Bounds::new(at(x(i), 0.), size(px(1.), px(height))),
                rgb(t.sub),
            ));
            if let Some(value) = self.points[i] {
                marker(i, value, window);
            }
            let text = self.unit.format(self.points[i]);
            let run = TextRun {
                len: text.len(),
                font: components::typeface(),
                color: rgb(t.ink).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let label =
                window
                    .text_system()
                    .shape_line(text.into(), px(t.scale.caption), &[run], None);
            let w = label.width + px(12.);
            if w < px(width) {
                let left = if pos > 0.5 { 0. } else { width - f32::from(w) };
                window.paint_quad(
                    fill(Bounds::new(at(left, 0.), size(w, px(22.))), rgb(t.surface))
                        .corner_radii(px(tokens::TAG_RADIUS)),
                );
                let _ = label.paint(at(left + 6., 0.), px(22.), window, cx);
            }
        }
    }
}

impl Theme {
    pub(super) fn plot(self, series: Trend) -> impl IntoElement {
        let height = series.height;
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                let hovered = hitbox.is_hovered(window);
                series.paint(self, bounds, hovered, window, cx);
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
                    if phase == DispatchPhase::Bubble && (hovered || hitbox.is_hovered(window)) {
                        window.refresh()
                    }
                });
            },
        )
        .w_full()
        .h(px(height))
        .flex_shrink_0()
    }
}
