#![windows_subsystem = "windows"]
mod activity;
mod allowance;
mod awake;
mod calls;
mod counters;
mod desktop;
mod gpu;
mod history;
mod monitor;
mod network;
mod power;
mod system;
mod ui;

use gpui::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn open(cx: &mut App, data: monitor::Shared, mini: bool, light: bool) {
    let (width, height) = if mini { (340., 245.) } else { (1100., 745.) };
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(if mini {
            size(px(315.), px(230.))
        } else {
            size(px(900.), px(550.))
        }),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, move |window, cx| {
        window.set_window_title(if mini { "Pulse Monitor" } else { "Pulse" });
        if mini
            && let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(raw) = handle.as_raw()
        {
            unsafe {
                SetWindowPos(
                    raw.hwnd.get() as _,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        cx.new(|cx| ui::Dashboard::new(data, mini, light, window, cx))
    }) {
        message(&format!("Cannot open Pulse: {e}"))
    }
}

fn message(text: &str) {
    let msg: Vec<_> = text.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            msg.as_ptr(),
            windows_sys::w!("Pulse"),
            MB_OK,
        );
    }
}

fn main() {
    let dir = history::directory();
    let Ok(lock) =
        std::fs::create_dir_all(&dir).and_then(|_| std::fs::File::create(dir.join("session.lock")))
    else {
        return message("Unable to access LocalAppData\\Pulse.");
    };
    if lock.try_lock().is_err() {
        return message("Pulse is already running. Check your taskbar or floating monitor.");
    }
    let light = dir.join("light").exists();
    let data = monitor::start();
    desktop::startup(data.clone());
    desktop::inventory(data.clone());
    system::watch(data.clone());
    Application::new().run(move |cx| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        open(cx, data, false, light);
        cx.activate(true);
    });
}
