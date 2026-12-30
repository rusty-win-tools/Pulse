use crate::{
    history::{self, Snapshot},
    monitor::{self, Frame, Shared, Task as Process},
};
use gpui::{prelude::*, *};
use std::{collections::HashSet, sync::Arc, time::Duration};

mod ai;
mod apps;
mod calls;
mod charts;
mod components;
mod details;
mod graphics;
mod inspector;
mod interfaces;
mod inventory;
mod overview;
mod power;
mod processes;
mod rail;
mod reports;
mod scroll;
mod storage;
mod tokens;
mod workspace;
use charts::{Trend, Unit};
use components::{Layout, cell, col, dot, icon, row, text_cell, title};
use scroll::scrollbar;
use tokens::Theme;

const TABS: [&str; 15] = [
    "Overview",
    "Processes",
    "History",
    "Startup",
    "Power",
    "CPU cores",
    "Memory",
    "GPU",
    "Storage",
    "Network",
    "App history",
    "Users",
    "Services",
    "Details",
    "AI usage",
];
const RESOURCES: [&str; 4] = ["CPU", "Memory", "Disk", "GPU"];

fn titlebar(window: &Window, light: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{Foundation::HWND, Graphics::Dwm::*};
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(raw) = handle.as_raw()
    {
        let hwnd = HWND(raw.hwnd.get() as _);
        let t = Theme::new(light, false);
        // GPUI stores RGB; Windows COLORREF stores the red byte first.
        let colorref = |rgb: u32| rgb.swap_bytes() >> 8;
        for (attr, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light)),
            (DWMWA_CAPTION_COLOR, colorref(t.base)),
            (DWMWA_TEXT_COLOR, colorref(t.ink)),
            (DWMWA_BORDER_COLOR, colorref(t.line)),
        ] {
            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    attr,
                    (&raw const value).cast(),
                    size_of_val(&value) as u32,
                );
            }
        }
    }
}

fn tint(base: u32, color: u32, f: f32) -> u32 {
    [0, 8, 16].into_iter().fold(0, |acc, shift| {
        let a = ((base >> shift) & 255) as f32;
        let b = ((color >> shift) & 255) as f32;
        acc | (((a + (b - a) * f) as u32) << shift)
    })
}

fn time(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%b %d   %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

fn values(s: &Snapshot) -> [Option<f32>; 5] {
    [
        Some(s.cpu),
        Some(s.memory),
        s.disk,
        s.gpu,
        s.rx.zip(s.tx).map(|(rx, tx)| rx + tx),
    ]
}

pub struct Dashboard {
    data: Shared,
    ai: ai::View,
    awake: crate::awake::KeepAwake,
    mini: bool,
    light: bool,
    tab: usize,
    focus: FocusHandle,
    sort: usize,
    ascending: bool,
    grouped: bool,
    expanded: HashSet<String>,
    cursor: Option<apps::RowKey>,
    layout: Layout,
    logical: bool,
    core_mode: usize,
    detail_mode: usize,
    all_engines: bool,
    gpu: Option<String>,
    engine: Option<String>,
    nav_collapsed: bool,
    rail: bool,
    disk: Option<u32>,
    disk_hardware: bool,
    interface: Option<u64>,
    calls: calls::View,
    all_interfaces: bool,
    compare_interfaces: bool,
    addresses: bool,
    filter: String,
    exact_filter: bool,
    selected: Option<Process>,
    file_info: Option<crate::desktop::FileInfo>,
    menu: Option<apps::AppMenu>,
    confirm: bool,
    frozen: Option<Arc<Frame>>,
    status: String,
    history_minutes: usize,
    history_until: Option<i64>,
    history_detail: Option<Arc<Snapshot>>,
    startup_delays: bool,
    only_running: bool,
    usage_sort: usize,
    session: Option<u32>,
    scroll: UniformListScrollHandle,
    page_scroll: ScrollHandle,
    nav_scroll: ScrollHandle,
    rail_scroll: ScrollHandle,
    page_drag: scroll::Thumb,
    nav_drag: scroll::Thumb,
    rail_drag: scroll::Thumb,
}

impl Dashboard {
    pub fn new(
        data: Shared,
        mini: bool,
        light: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        titlebar(window, light);
        let nav_collapsed = !mini && history::directory().join("icon-rail").exists();
        let focus = cx.focus_handle();
        window.focus(&focus);
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() && this.menu.take().is_some() {
                cx.notify();
            }
        })
        .detach();
        cx.on_app_quit(|this, _| {
            this.awake.stop();
            async {}
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let mut last = None;
            loop {
                Timer::after(Duration::from_secs(1)).await;
                if this
                    .update(cx, |view, cx| {
                        let stamp = {
                            let d = view.data.lock().unwrap();
                            let at = d.frame.sample.at;
                            (
                                at,
                                chrono::Local::now().timestamp() - at > 8,
                                d.inventory.is_some(),
                                d.scanning_startup,
                            )
                        };
                        if view.awake.refresh() || last != Some(stamp) {
                            last = Some(stamp);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            data,
            ai: Default::default(),
            awake: Default::default(),
            mini,
            light,
            tab: 0,
            focus,
            sort: 0,
            ascending: false,
            grouped: false,
            expanded: HashSet::new(),
            cursor: None,
            layout: Layout::new(window.viewport_size().width.into(), true, nav_collapsed),
            logical: false,
            core_mode: 0,
            detail_mode: 0,
            all_engines: false,
            gpu: None,
            engine: None,
            nav_collapsed,
            rail: true,
            disk: None,
            disk_hardware: false,
            interface: None,
            calls: Default::default(),
            all_interfaces: false,
            compare_interfaces: false,
            addresses: false,
            filter: String::new(),
            exact_filter: false,
            selected: None,
            file_info: None,
            menu: None,
            confirm: false,
            frozen: None,
            status: String::new(),
            history_minutes: 60,
            history_until: None,
            history_detail: None,
            startup_delays: false,
            only_running: false,
            usage_sort: 0,
            session: None,
            scroll: UniformListScrollHandle::new(),
            page_scroll: ScrollHandle::new(),
            nav_scroll: ScrollHandle::new(),
            rail_scroll: ScrollHandle::new(),
            page_drag: Default::default(),
            nav_drag: Default::default(),
            rail_drag: Default::default(),
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if self.menu.is_some() {
            if k.modifiers.alt || k.modifiers.platform {
                return;
            }
            self.menu_key(k.key.as_str(), cx);
            cx.stop_propagation();
            return;
        }
        if !self.mini
            && k.modifiers.control
            && !k.modifiers.alt
            && !k.modifiers.shift
            && k.key == "b"
        {
            self.toggle_sidebar(cx);
            cx.stop_propagation();
            return;
        }
        if self.tab == ai::TAB && self.ai_key(k, cx) {
            cx.stop_propagation();
            return;
        }
        if matches!(k.key.as_str(), "home" | "end" | "pageup" | "pagedown") {
            let scroll = self.current_scroll();
            let page = scroll.bounds().size.height * 0.9;
            let max = scroll.max_offset().height;
            let y = match k.key.as_str() {
                "home" => px(0.),
                "end" => -max,
                "pageup" => scroll.offset().y + page,
                _ => scroll.offset().y - page,
            };
            self.cursor = None;
            scroll.set_offset(point(px(0.), y.clamp(-max, px(0.))));
            cx.notify();
            return;
        }
        if self.tab == 2 {
            if k.key == "escape" {
                if self.history_detail.take().is_none() {
                    self.reset_scroll();
                }
                cx.notify();
            }
            return;
        }
        if !self.table_view() {
            if k.key == "escape" {
                if self.confirm {
                    self.confirm = false;
                } else if self.calls.open {
                    self.calls.open = false;
                    self.to_top();
                } else if self.selected.is_some() {
                    self.close_inspector();
                } else {
                    self.disk = None;
                    if self.interface.take().is_none() {
                        self.compare_interfaces = false;
                    }
                    if self.engine.take().is_none() {
                        self.gpu = None;
                    }
                    self.to_top();
                }
                cx.notify();
            }
            return;
        }
        if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return;
        }
        if matches!(self.tab, 1 | 13) && self.process_key(k, cx) {
            cx.stop_propagation();
            return;
        }
        match k.key.as_str() {
            "escape" => {
                self.filter.clear();
                self.session = None;
            }
            "backspace" => {
                self.filter.pop();
            }
            "space" if self.filter.len() < 80 => self.filter.push(' '),
            _ => {
                let Some(ch) = &k.key_char else {
                    return;
                };
                if self.filter.len() >= 80 || ch.chars().any(char::is_control) {
                    return;
                }
                self.filter.push_str(ch);
            }
        }
        self.exact_filter = false;
        self.status.clear();
        self.reset_scroll();
        cx.notify();
    }
    fn reset_scroll(&mut self) {
        self.cursor = None;
        self.scroll = UniformListScrollHandle::new();
    }
    fn table_view(&self) -> bool {
        (matches!(self.tab, 1 | 3 | 10 | 12 | 13) && self.selected.is_none())
            || (self.tab == 2 && self.history_detail.is_none())
    }
    fn current_scroll(&self) -> ScrollHandle {
        if self.table_view() {
            self.scroll.0.borrow().base_handle.clone()
        } else {
            self.page_scroll.clone()
        }
    }
    fn to_top(&self) {
        self.page_scroll.set_offset(point(px(0.), px(0.)));
    }
    fn navigate(&mut self, tab: usize) {
        self.close_inspector();
        self.menu = None;
        self.tab = tab;
        self.history_detail = None;
        self.history_until = None;
        self.gpu = None;
        self.engine = None;
        self.interface = None;
        self.calls.open = false;
        self.compare_interfaces = false;
        self.disk = None;
        self.session = None;
        self.filter.clear();
        self.exact_filter = false;
        if tab == 13 {
            self.grouped = false;
            self.detail_mode = 0;
            self.sort = 4;
            self.ascending = true;
        } else if tab == 1 && !matches!(self.sort, 0..=6 | 8 | 9) {
            self.sort = 0;
            self.ascending = false;
        }
        self.reset_scroll();
    }
    fn header(&self, f: &Frame, error: String, t: Theme, cx: &mut Context<Self>) -> Div {
        let (status, color) = if self.tab == ai::TAB {
            ("Local records only".into(), t.sub)
        } else if !error.is_empty() {
            (error, t.danger)
        } else if chrono::Local::now().timestamp() - f.sample.at > 8 {
            ("Readings are stale".into(), t.warning)
        } else {
            (format!("Updated   {}", time(f.sample.at)), t.accent)
        };
        let mut head = row()
            .flex_shrink_0()
            .gap(px(tokens::GAP))
            .child(title(TABS[self.tab]).text_size(px(t.scale.heading)))
            .child(div().flex_1());
        if !self.status.is_empty() && self.selected.is_none() {
            head = head.child(t.dim(&self.status).min_w_0().truncate());
        }
        if let Some(target) = self.awake.target() {
            head = head.child(
                t.button("awake-status", "Keep awake on", true)
                    .tooltip(t.hint(&format!("{target}   /   Manage in Power")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.navigate(4);
                        cx.notify()
                    })),
            );
        }
        head = head
            .child(dot(color))
            .child(t.dim(status).min_w_0().truncate());
        if self.layout.can_show_rail {
            head = head.child(
                t.button("rail", "Live panel", self.rail)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rail = !this.rail;
                        cx.notify()
                    })),
            );
        }
        head
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let layout = Layout::new(size.width.into(), self.rail, self.nav_collapsed);
        self.layout = layout;
        let t = Theme::new(self.light, layout.large && !self.mini);
        let (f, error) = {
            let d = self.data.lock().unwrap();
            (d.frame.clone(), d.error.clone())
        };
        let root = col()
            .size_full()
            .font(components::typeface())
            .text_size(px(t.scale.body))
            .bg(rgb(t.base))
            .text_color(rgb(t.ink))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if f.sample.at == 0 {
            return root
                .items_center()
                .justify_center()
                .child(rail::brand(t.accent))
                .child(t.dim("Collecting first readings..."));
        }
        if self.mini {
            return root.child(self.mini(&f, t));
        }
        let body = match self.tab {
            1 | 13 => self.processes(&f, t, cx),
            2 => self.history(t, cx),
            3 => self.startup(t, cx),
            4 => self.power(&f, t, cx),
            5 => self.cores(&f, t, cx),
            6..=9 => self.detail(&f, t, cx),
            10 => self.app_history(&f, t, cx),
            11 => self.users(&f, t, cx),
            12 => self.services(t, cx),
            ai::TAB => self.ai_usage(t, cx),
            _ => self.overview(&f, t, cx),
        };
        let inset = px(layout.inset);
        let mut page = col()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.header(&f, error, t, cx).px(inset).py(px(t.scale.gap)));
        page = if self.table_view() {
            page.child(body.px(inset).pb(inset).min_h_0().flex_1())
        } else {
            page.child(
                col()
                    .id("page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.page_scroll)
                    .px(inset)
                    .pb(inset)
                    .child(body.flex_shrink_0()),
            )
        };
        let mut root = root
            .flex_row()
            .child(self.navigation(&f, t, size.height, cx))
            .child(page.child(scrollbar(t, self.current_scroll(), &self.page_drag)));
        if layout.rail > 0. {
            root = root.child(
                col()
                    .relative()
                    .w(px(layout.rail))
                    .flex_shrink_0()
                    .child(self.live_panel(&f, t, cx))
                    .child(scrollbar(t, self.rail_scroll.clone(), &self.rail_drag)),
            );
        }
        root.children(self.popup(t, cx))
    }
}
