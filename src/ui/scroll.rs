use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Default)]
pub(super) struct Thumb(Rc<Cell<Option<f32>>>);

#[derive(Clone, Copy)]
struct Track {
    top: f32,
    length: f32,
    travel: f32,
    range: f32,
}

impl Track {
    fn new(height: f32, viewport: f32, range: f32, offset: f32) -> Option<Self> {
        if range <= 0. || height <= 24. || viewport <= 0. {
            return None;
        }
        let length = (height * viewport / (viewport + range)).max(24.);
        let travel = height - length;
        let top = (-offset / range).clamp(0., 1.) * travel;
        Some(Self {
            top,
            length,
            travel,
            range,
        })
    }

    fn scroll_to(self, handle: &ScrollHandle, y: f32) {
        let offset = -(y / self.travel).clamp(0., 1.) * self.range;
        handle.set_offset(point(handle.offset().x, px(offset)));
    }
}

pub(super) fn scrollbar(t: Theme, handle: ScrollHandle, drag: &Thumb) -> impl IntoElement {
    let down = drag.clone();
    let moving = drag.clone();
    let up = drag.clone();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            let viewport = handle.bounds();
            let top = viewport.top().max(bounds.top()) + px(3.);
            let height = f32::from(viewport.bottom().min(bounds.bottom()) - top) - 3.;
            let Some(track) = Track::new(
                height,
                viewport.size.height.into(),
                handle.max_offset().height.into(),
                handle.offset().y.into(),
            ) else {
                down.0.set(None);
                return;
            };
            let active = hitbox.is_hovered(window) || down.0.get().is_some();
            let inset = if active { 2. } else { 3.5 };
            let origin = point(bounds.left() + px(inset), top + px(track.top));
            let rect = Bounds::new(
                origin,
                size(bounds.size.width - px(inset * 2.), px(track.length)),
            );
            let color = if active {
                t.accent
            } else {
                tint(t.line, t.sub, 0.55)
            };
            window.paint_quad(fill(rect, rgb(color)).corner_radii(px(6.)));
            let scroll = handle.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                let y = f32::from(e.position.y - top);
                if phase == DispatchPhase::Bubble
                    && e.button == MouseButton::Left
                    && hitbox.is_hovered(window)
                    && (0. ..=height).contains(&y)
                {
                    let mut grab = y - track.top;
                    if !(0. ..=track.length).contains(&grab) {
                        grab = track.length / 2.;
                        track.scroll_to(&scroll, y - grab);
                    }
                    down.0.set(Some(grab));
                    cx.stop_propagation();
                    window.refresh()
                }
            });
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && let Some(grab) = moving.0.get()
                {
                    if e.dragging() {
                        track.scroll_to(&handle, f32::from(e.position.y - top) - grab);
                        cx.stop_propagation();
                    } else {
                        moving.0.set(None);
                    }
                    window.refresh()
                }
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && e.button == MouseButton::Left
                    && up.0.take().is_some()
                {
                    cx.stop_propagation();
                    window.refresh()
                }
            });
        },
    )
    .absolute()
    .right_0()
    .top_0()
    .bottom_0()
    .w(px(13.))
}

#[cfg(test)]
mod tests {
    use super::Track;
    #[test]
    fn scroll_thumb_stays_usable_and_reaches_the_last_record() {
        assert!(Track::new(400., 400., 0., 0.).is_none());
        let bottom = Track::new(400., 400., 20_000., -20_000.).unwrap();
        assert_eq!(bottom.top + bottom.length, 400.);
        assert!(bottom.length >= 24.);
        assert_eq!(
            Track::new(400., 400., 20_000., -10_000.).unwrap().top,
            bottom.top / 2.
        );
    }
}
