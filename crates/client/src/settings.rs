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
    /// Multiplier on the base mouse sensitivity.
    pub sensitivity: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: String::new(),
            server: String::new(),
            team: "auto".into(),
            class: "assault".into(),
            volume: 0.8,
            sensitivity: 1.0,
        }
    }
}

pub const MIN_SENSITIVITY: f32 = 0.2;
pub const MAX_SENSITIVITY: f32 = 3.0;

impl Settings {
    pub fn load() -> Self {
        let Some(json) = storage::read() else {
            return Self::default();
        };
        match serde_json::from_str::<Settings>(&json) {
            Ok(mut s) => {
                s.volume = s.volume.clamp(0.0, 1.0);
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
