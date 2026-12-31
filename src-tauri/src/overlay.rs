//! The counter drawn over the game: where it goes, and keeping it there.

use crate::{
    game::{self, Rect},
    state::Shared,
    store::{Placement, Position},
    window,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    thread,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

// Sizes are in units of the game's height, which is what its own HUD scales by.

/// The window. Bigger than the text so the glow fits; clicks pass through it.
const WINDOW: (f64, f64) = (0.40, 0.13);
/// Room in the window beside left or right aligned text, for its glow.
/// overlay.css has the same number.
const GLOW: f64 = 0.03;
/// From the text to the side of the screen, and from its middle to the top or
/// bottom.
const SIDE: f64 = 0.025;
const EDGE: f64 = 0.034;
/// The boost gauge, measured in game: its middle from the right of the screen,
/// and the middle of text sitting on top of it from the bottom.
const GAUGE_MIDDLE: f64 = 0.1574;
const GAUGE_TOP: f64 = 0.295;

const OFFSCREEN: i32 = -30_000;
const FADE: Duration = Duration::from_millis(400);
const INTERVAL: Duration = Duration::from_millis(150);

/// Which side of its window the text sits against.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    Left,
    Center,
    Right,
}

impl From<Position> for Align {
    fn from(position: Position) -> Self {
        use Position::*;
        match position {
            TopLeft | MiddleLeft | BottomLeft => Self::Left,
            TopCenter | BottomCenter | AboveBoost => Self::Center,
            TopRight | MiddleRight | BottomRight => Self::Right,
        }
    }
}

/// The overlay's window for a game drawn in `area`.
pub fn rect(area: Rect, placement: Placement, scale: f64) -> Rect {
    use Position::*;
    let (width, height) = (f64::from(area.w), f64::from(area.h));
    let (w, h) = (WINDOW.0 * height * scale, WINDOW.1 * height * scale);
    let side = SIDE * height - GLOW * height * scale;
    let x = match (placement.position, placement.position.into()) {
        (AboveBoost, _) => width - GAUGE_MIDDLE * height - w / 2.0,
        (_, Align::Left) => side,
        (_, Align::Center) => (width - w) / 2.0,
        (_, Align::Right) => width - side - w,
    };
    let middle = match placement.position {
        TopLeft | TopCenter | TopRight => EDGE * height,
        MiddleLeft | MiddleRight => height / 2.0,
        BottomLeft | BottomCenter | BottomRight => height - EDGE * height,
        AboveBoost => height - GAUGE_TOP * height,
    };
    Rect {
        x: area.x + (x + width * placement.x / 100.0).round() as i32,
        y: area.y + (middle - h / 2.0 + height * placement.y / 100.0).round() as i32,
        w: w.round() as i32,
        h: h.round() as i32,
    }
}

/// Never hidden after this: showing a window can steal focus from the game, so
/// it is parked off screen instead.
pub fn build(app: &tauri::App) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, "overlay", WebviewUrl::App("overlay.html".into()))
        .title("RL Demo Count overlay")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .focusable(false)
        .position(f64::from(OFFSCREEN), f64::from(OFFSCREEN))
        .build()?
        .set_ignore_cursor_events(true)
}

/// Follows the game's window, and tells both windows when anything changes.
pub fn run(app: AppHandle, shared: Shared) {
    let window = app.get_webview_window("overlay").expect("overlay window exists");
    let handle = window.hwnd().expect("overlay window has a handle").0;
    let mut spot = Spot { window: &window, placed: None, leaving: None };
    let mut drawn = Value::Null;
    loop {
        let probe = game::probe();
        // Window queries wait on the main thread, so never make them while
        // holding the lock: a command there may be waiting for it.
        let monitor = monitor(&window);
        let (view, target) = {
            let mut core = shared.lock();
            core.observe(probe);
            (core.view(), core.overlay_rect(monitor))
        };
        spot.update(target);
        if target.is_some() && probe.rect.is_some() && window::keep_above(handle, window::in_front()) {
            shared.lock().log("overlay raised", Value::Null);
        }
        if view != drawn {
            let _ = app.emit("state", &view);
            drawn = view;
        }
        thread::sleep(INTERVAL);
    }
}

fn monitor(window: &WebviewWindow) -> Option<Rect> {
    let monitor = window.primary_monitor().ok()??;
    let (position, size) = (monitor.position(), monitor.size());
    Some(Rect { x: position.x, y: position.y, w: size.width as i32, h: size.height as i32 })
}

struct Spot<'a> {
    window: &'a WebviewWindow,
    placed: Option<Rect>,
    leaving: Option<Instant>,
}

impl Spot<'_> {
    fn update(&mut self, target: Option<Rect>) {
        if let Some(rect) = target {
            self.leaving = None;
            if self.placed != target {
                let _ = self.window.set_size(PhysicalSize::new(rect.w as u32, rect.h as u32));
                let _ = self.window.set_position(PhysicalPosition::new(rect.x, rect.y));
                self.placed = target;
            }
        } else if self.placed.is_some() && self.leaving.get_or_insert_with(Instant::now).elapsed() > FADE {
            // Faded out. Now get out of the way entirely, so the game isn't
            // composited with an invisible window on top of it.
            let _ = self.window.set_position(PhysicalPosition::new(OFFSCREEN, OFFSCREEN));
            self.placed = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Position::*;

    const HD: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };
    const UHD: Rect = Rect { x: 0, y: 0, w: 3840, h: 2160 };

    fn at(position: Position) -> Placement {
        Placement { position, ..Default::default() }
    }

    fn middle(area: Rect, placement: Placement, scale: f64) -> (i32, i32) {
        let r = rect(area, placement, scale);
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    #[test]
    fn same_place_at_every_resolution() {
        let all =
            [TopLeft, TopCenter, TopRight, MiddleLeft, MiddleRight, BottomLeft, BottomCenter, BottomRight, AboveBoost];
        for p in all {
            let (a, b) = (middle(HD, at(p), 1.0), middle(UHD, at(p), 1.0));
            assert!((a.0 * 2 - b.0).abs() <= 2 && (a.1 * 2 - b.1).abs() <= 2, "{p:?}");
        }
    }

    #[test]
    fn left_and_right_mirror_each_other() {
        for (left, right) in [(TopLeft, TopRight), (MiddleLeft, MiddleRight), (BottomLeft, BottomRight)] {
            for scale in [0.6, 1.0, 2.5] {
                let (a, b) = (rect(HD, at(left), scale), rect(HD, at(right), scale));
                assert!((a.x - (HD.w - b.x - b.w)).abs() <= 1 && a.y == b.y);
            }
        }
    }

    #[test]
    fn sits_on_top_of_the_boost_gauge() {
        // In a 4K screenshot the gauge's middle is 340 pixels from the right
        // and its highest line ends at 1560. The text is about 34 tall.
        let (x, y) = middle(UHD, at(AboveBoost), 1.0);
        assert!((x - 3500).abs() <= 1, "{x}");
        assert!((1500..1560 - 17).contains(&y), "{y}");
        let ultrawide = Rect { x: -3440, y: 40, w: 3440, h: 1440 };
        let (x, _) = middle(ultrawide, at(AboveBoost), 1.0);
        assert!((x + 227).abs() <= 1, "{x}");
    }

    #[test]
    fn offsets_are_percentages_of_the_screen() {
        let plain = middle(HD, at(TopLeft), 1.0);
        let moved = middle(HD, Placement { x: 10.0, y: -5.0, ..at(TopLeft) }, 1.0);
        assert_eq!((moved.0 - plain.0, moved.1 - plain.1), (192, -54));
    }
}
