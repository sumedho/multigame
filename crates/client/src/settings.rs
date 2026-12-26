//! Player settings, remembered between sessions: a JSON file on desktop
//! (`~/.config/multigame/settings.json`, or `%APPDATA%\multigame` on Windows), `localStorage` in
//! the browser.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Resource, Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    /// Last server address typed into the menu ("" = the default).
    pub server: String,
    /// "auto", "cobalt" or "ember".
    pub team: String,
    pub class: String,
    /// 0..=1.
    pub volume: f32,
    /// The music's own volume, 0..=1 (0: none), on top of that.
    pub music: f32,
    /// Multiplier on the base mouse sensitivity.
    pub sensitivity: f32,
    /// "high", "medium" or "low": see [`Graphics`].
    pub graphics: String,
    /// Whether the camera shakes (blasts, being hit, heavy guns).
    pub shake: bool,
}

/// How much the picture costs to draw. Shadows are the dear part (about a quarter of a frame at
/// four cascades), then bloom, then anti-aliasing; the rest of a frame is much the same whatever
/// the setting.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Graphics {
    /// No shadows, bloom or anti-aliasing.
    Low,
    /// Shadows near you only (two cascades instead of four), bloom and anti-aliasing (SMAA).
    Medium,
    /// Everything: shadows out to the full distance.
    High,
}

impl Graphics {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::High => Self::Medium,
            Self::Medium => Self::Low,
            Self::Low => Self::High,
        }
    }

    /// Shadow cascades for the sun (0 = no shadows).
    pub fn shadow_cascades(self) -> usize {
        match self {
            Self::Low => 0,
            Self::Medium => 2,
            Self::High => 4,
        }
    }

    pub fn bloom(self) -> bool {
        self != Self::Low
    }

    /// Anti-aliasing (SMAA: a post-process, so it smooths the shaders' detail too, and it's
    /// cheaper than MSAA, which the decals can't have anyway).
    pub fn smaa(self) -> bool {
        self != Self::Low
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            server: String::new(),
            team: "auto".into(),
            class: "assault".into(),
            volume: 0.8,
            music: 0.7,
            sensitivity: 1.0,
            graphics: "high".into(),
            shake: true,
        }
    }
}

pub const MIN_SENSITIVITY: f32 = 0.2;
pub const MAX_SENSITIVITY: f32 = 3.0;

impl Settings {
    /// The graphics setting (anything unreadable is "high").
    pub fn graphics(&self) -> Graphics {
        Graphics::parse(&self.graphics).unwrap_or(Graphics::High)
    }

    pub fn load() -> Self {
        let Some(json) = storage::read() else {
            return Self::default();
        };
        match serde_json::from_str::<Settings>(&json) {
            Ok(mut s) => {
                s.volume = s.volume.clamp(0.0, 1.0);
                s.music = s.music.clamp(0.0, 1.0);
                s.sensitivity = s.sensitivity.clamp(MIN_SENSITIVITY, MAX_SENSITIVITY);
                s
            }
            Err(e) => {
                warn!("Ignoring unreadable settings: {e}");
                Self::default()
            }
        }
    }

    pub fn save(&self) {
        match serde_json::to_string_pretty(self) {
            Ok(json) => storage::write(&json),
            Err(e) => warn!("Couldn't save settings: {e}"),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
mod storage {
    use std::path::PathBuf;

    fn path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(base.join("multigame").join("settings.json"))
    }

    pub fn read() -> Option<String> {
        std::fs::read_to_string(path()?).ok()
    }

    pub fn write(json: &str) {
        let Some(path) = path() else {
            return;
        };
        let result = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, json));
        if let Err(e) = result {
            bevy::log::warn!("Couldn't save settings to {}: {e}", path.display());
        }
    }
}

#[cfg(target_family = "wasm")]
mod storage {
    const KEY: &str = "multigame.settings";

    fn local_storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    pub fn read() -> Option<String> {
        local_storage()?.get_item(KEY).ok()?
    }

    pub fn write(json: &str) {
        if let Some(storage) = local_storage() {
            let _ = storage.set_item(KEY, json);
        }
    }
}
