//! Persists the main window's size, position, and maximized state across restarts.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_WIDTH: f32 = 1280.0;
pub const DEFAULT_HEIGHT: f32 = 860.0;
pub const MIN_WIDTH: f32 = 1160.0;
pub const MIN_HEIGHT: f32 = 640.0;
const MAX_WIDTH: f32 = 7680.0;
const MAX_HEIGHT: f32 = 4320.0;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowState {
    pub width: f32,
    pub height: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

impl WindowState {
    pub fn sanitized(mut self) -> Self {
        if !self.width.is_finite() {
            self.width = DEFAULT_WIDTH;
        }
        if !self.height.is_finite() {
            self.height = DEFAULT_HEIGHT;
        }
        self.width = self.width.clamp(MIN_WIDTH, MAX_WIDTH);
        self.height = self.height.clamp(MIN_HEIGHT, MAX_HEIGHT);
        if self.x.is_some_and(|v| !v.is_finite() || v.abs() > 32768.0)
            || self.y.is_some_and(|v| !v.is_finite() || v.abs() > 32768.0)
        {
            self.x = None;
            self.y = None;
        }
        self
    }

    pub fn roughly_equal(&self, other: &Self) -> bool {
        (self.width - other.width).abs() < 2.0
            && (self.height - other.height).abs() < 2.0
            && self.maximized == other.maximized
            && opt_roughly_equal(self.x, other.x)
            && opt_roughly_equal(self.y, other.y)
    }
}

fn opt_roughly_equal(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (Some(l), Some(r)) => (l - r).abs() < 2.0,
        (None, None) => true,
        _ => false,
    }
}

pub fn load() -> WindowState {
    config_path()
        .and_then(|path| crate::persistence::load::<WindowState>(&path))
        .map(WindowState::sanitized)
        .unwrap_or_default()
}

pub fn save(state: WindowState) -> Result<(), String> {
    let state = state.sanitized();
    let path = config_path()?;
    let _lock = crate::persistence::lock(&path)?;
    crate::persistence::save(&path, &state)
}

fn config_path() -> Result<PathBuf, String> {
    crate::persistence::config_path("window.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_out_of_range_and_non_finite_values() {
        let bad = WindowState {
            width: 200.0,
            height: f32::NAN,
            x: Some(f32::INFINITY),
            y: Some(100.0),
            maximized: true,
        }
        .sanitized();
        assert_eq!(bad.width, MIN_WIDTH);
        assert_eq!(bad.height, DEFAULT_HEIGHT);
        assert_eq!(bad.x, None);
        assert_eq!(bad.y, None);
        assert!(bad.maximized);
    }

    #[test]
    fn roughly_equal_ignores_subpixel_jitter() {
        let a = WindowState {
            width: 1400.0,
            height: 900.0,
            x: Some(50.0),
            y: Some(40.0),
            maximized: false,
        };
        let b = WindowState {
            width: 1400.5,
            height: 899.4,
            x: Some(50.8),
            y: Some(39.5),
            maximized: false,
        };
        assert!(a.roughly_equal(&b));
    }
}
