//! The window frame per platform (D-133). The app draws one top bar on every
//! platform; what differs is who draws the window buttons and where they sit.
//! The page gets the result before any script runs and lays the bar out from
//! it, so no platform number lives in the UI.
//!
//! - macOS: the system's traffic lights, inset into the bar (overlay title bar).
//! - Windows: the app draws minimise, maximise and close at the right, at the
//!   system's caption size.
//! - Linux: the app draws the buttons the desktop's own layout asks for, on its
//!   side (GNOME's `button-layout`, else minimise, maximise, close at the right).

use serde_json::{Value, json};

/// Height of the top bar, in logical pixels (the UI's `--topbar-h` follows it).
pub const BAR_HEIGHT: f64 = 40.0;

/// AppKit's standard window buttons: 14 pt wide (16 pt tall), 6 pt apart.
const MAC_BUTTON: (f64, f64) = (14.0, 16.0);
const MAC_GAP: f64 = 6.0;
/// Measured: the lights' centre sits 1.5 pt below Tauri's `y`, so centring
/// them in the bar takes half the bar minus this.
const MAC_CENTRE_OFFSET: f64 = -1.5;
/// The lights' distance from the window's left edge, as in AppKit's own title bar
/// scaled to the bar (Finder and Xcode use the same margin as the gap to the top).
const MAC_MARGIN: f64 = 14.0;
/// Space between the last window button and the first item of the bar.
const AFTER_BUTTONS: f64 = 12.0;

/// Windows caption buttons: 46 × 32 effective pixels (Windows 10 and 11).
const WINDOWS_BUTTON_WIDTH: f64 = 46.0;
/// App-drawn buttons elsewhere: square, the bar's height.
const DRAWN_BUTTON_WIDTH: f64 = BAR_HEIGHT;

/// Which window buttons there are and on which side.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// `overlay` (system buttons inside the app's bar) or `custom` (app-drawn).
    pub titlebar: &'static str,
    /// Buttons on the left of the bar, in order.
    pub left: Vec<String>,
    /// Buttons on the right of the bar, in order.
    pub right: Vec<String>,
    /// Whether the app draws the buttons (false: the system does).
    pub drawn: bool,
    /// Width of one button, logical pixels.
    pub button_width: f64,
    /// Room the bar keeps free at each side for the buttons.
    pub inset_left: f64,
    pub inset_right: f64,
    /// Where macOS draws its lights, if it does: (x, y).
    pub lights: Option<(f64, f64)>,
}

/// The frame of `os` (`std::env::consts::OS`). `linux_layout` is GNOME's
/// `button-layout` setting when it could be read (`'appmenu:minimize,close'`).
#[must_use]
pub fn frame_for(os: &str, linux_layout: Option<&str>) -> Frame {
    match os {
        "macos" => {
            let (w, _) = MAC_BUTTON;
            let group = 3.0 * w + 2.0 * MAC_GAP;
            // Tauri (tao) makes the title-bar area `button height + y` tall and
            // AppKit keeps the lights at a fixed distance from its bottom, so
            // the lights' centre moves one for one with `y`: measured on macOS
            // 15 it is `y + 1.5` pt from the top (23.5 at 22, 27 at 26).
            let y = BAR_HEIGHT / 2.0 + MAC_CENTRE_OFFSET;
            Frame {
                titlebar: "overlay",
                left: strings(&["close", "minimize", "maximize"]),
                right: Vec::new(),
                drawn: false,
                button_width: w,
                inset_left: MAC_MARGIN + group + AFTER_BUTTONS,
                inset_right: 0.0,
                lights: Some((MAC_MARGIN, y)),
            }
        }
        "windows" => custom(
            Vec::new(),
            strings(&["minimize", "maximize", "close"]),
            WINDOWS_BUTTON_WIDTH,
        ),
        _ => {
            let (left, right) = linux_layout
                .map(parse_layout)
                .unwrap_or_else(|| (Vec::new(), strings(&["minimize", "maximize", "close"])));
            custom(left, right, DRAWN_BUTTON_WIDTH)
        }
    }
}

fn custom(left: Vec<String>, right: Vec<String>, width: f64) -> Frame {
    #[allow(clippy::cast_precision_loss)]
    let room = |v: &Vec<String>| {
        if v.is_empty() {
            0.0
        } else {
            v.len() as f64 * width + AFTER_BUTTONS
        }
    };
    Frame {
        titlebar: "custom",
        inset_left: room(&left),
        inset_right: room(&right),
        left,
        right,
        drawn: true,
        button_width: width,
        lights: None,
    }
}

/// GNOME's `button-layout`: `left:right`, each a comma list; only window
/// buttons are kept (`appmenu`, `icon` and `spacer` are not ours to draw).
#[must_use]
pub fn parse_layout(raw: &str) -> (Vec<String>, Vec<String>) {
    let raw = raw.trim().trim_matches('\'');
    let (l, r) = raw.split_once(':').unwrap_or(("", raw));
    let keep = |side: &str| -> Vec<String> {
        side.split(',')
            .map(str::trim)
            .filter(|b| matches!(*b, "close" | "minimize" | "maximize"))
            .map(str::to_owned)
            .collect()
    };
    (keep(l), keep(r))
}

/// The desktop's button layout on Linux, if GNOME's setting can be read.
#[must_use]
pub fn linux_layout() -> Option<String> {
    let out = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.wm.preferences", "button-layout"])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

impl Frame {
    /// What the page receives as `window.__SHELL__.frame`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "titlebar": self.titlebar,
            "left": self.left,
            "right": self.right,
            "drawn": self.drawn,
            "buttonWidth": self.button_width,
            "insetLeft": self.inset_left,
            "insetRight": self.inset_right,
            "barHeight": BAR_HEIGHT,
        })
    }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp
)]
mod tests {
    use super::*;

    #[test]
    fn macos_keeps_room_for_the_system_lights() {
        let f = frame_for("macos", None);
        assert_eq!(f.titlebar, "overlay");
        assert!(!f.drawn);
        // 14 margin + 3 × 14 + 2 × 6 + 12 after.
        assert_eq!(f.inset_left, 80.0);
        assert_eq!(f.inset_right, 0.0);
        let (x, y) = f.lights.unwrap();
        assert_eq!(x, 14.0);
        assert_eq!(y, 18.5);
    }

    #[test]
    fn windows_draws_caption_buttons_at_the_right() {
        let f = frame_for("windows", None);
        assert!(f.drawn);
        assert_eq!(f.right, ["minimize", "maximize", "close"]);
        assert_eq!(f.inset_right, 3.0 * 46.0 + 12.0);
        assert_eq!(f.inset_left, 0.0);
    }

    #[test]
    fn linux_follows_the_desktop_layout() {
        let gnome = frame_for("linux", Some("'appmenu:close'"));
        assert!(gnome.left.is_empty());
        assert_eq!(gnome.right, ["close"]);
        let left = frame_for("linux", Some("'close,minimize,maximize:appmenu'"));
        assert_eq!(left.left, ["close", "minimize", "maximize"]);
        assert!(left.right.is_empty());
        assert_eq!(left.inset_right, 0.0);
        let unknown = frame_for("linux", None);
        assert_eq!(unknown.right, ["minimize", "maximize", "close"]);
    }

    #[test]
    fn the_layout_parser_keeps_only_window_buttons() {
        let (l, r) = parse_layout("'icon,spacer:minimize,maximize,close'");
        assert!(l.is_empty());
        assert_eq!(r, ["minimize", "maximize", "close"]);
        let (l, r) = parse_layout("close");
        assert!(l.is_empty());
        assert_eq!(r, ["close"]);
    }
}
