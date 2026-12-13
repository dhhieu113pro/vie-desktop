use std::{fs::File, path::Path};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::backend::Engine;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    #[serde(other)]
    System,
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub english: bool,
    pub appearance: Appearance,
    pub engine: Engine,
    pub voice: String,
    pub language: String,
    pub speed: i32,
    // Keep the existing JSON key so saved device choices survive upgrades.
    #[serde(rename = "cuda")]
    pub synthesis_auto: bool,
    pub whisper_cpu: bool,
    pub speakers_cpu: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        let engine = Engine::Turbo;
        Self {
            english: false,
            appearance: Appearance::System,
            engine,
            voice: engine.default_voice().into(),
            language: engine.default_language().into(),
            speed: 100,
            synthesis_auto: true,
            whisper_cpu: false,
            speakers_cpu: false,
        }
    }
}

impl Preferences {
    pub fn read(root: &Path) -> Self {
        File::open(root.join("preferences.json"))
            .ok()
            .and_then(|file| serde_json::from_reader(file).ok())
            .unwrap_or_default()
    }

    pub fn write(&self, root: &Path) -> Result<()> {
        let mut temporary = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&mut temporary, self)?;
        temporary.persist(root.join("preferences.json"))?;
        Ok(())
    }

    pub fn voice(&self) -> &'static str {
        self.engine
            .voices()
            .iter()
            .find(|item| item.id == self.voice)
            .map_or(self.engine.default_voice(), |item| item.id)
    }

    pub fn language(&self) -> &'static str {
        self.engine
            .languages()
            .iter()
            .find(|item| item.code == self.language)
            .map_or(self.engine.default_language(), |item| item.code)
    }

    pub fn speed(&self) -> i32 {
        if self.engine.supports_speed() {
            self.speed.clamp(75, 150)
        } else {
            100
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_or_unknown_appearance_uses_system_without_resetting_language() {
        for json in [
            r#"{"english":true}"#,
            r#"{"english":true,"appearance":"unknown"}"#,
        ] {
            let prefs: Preferences = serde_json::from_str(json).unwrap();
            assert!(prefs.english);
            assert!(prefs.synthesis_auto && !prefs.whisper_cpu && !prefs.speakers_cpu);
            assert_eq!(prefs.appearance, Appearance::System);
        }
    }

    #[test]
    fn round_trip_stale_settings_are_safe() {
        let temp = tempfile::tempdir().unwrap();
        let prefs = Preferences {
            english: true,
            appearance: Appearance::Dark,
            voice: "unknown".into(),
            language: "en".into(),
            speed: 525,
            synthesis_auto: false,
            whisper_cpu: false,
            speakers_cpu: true,
            engine: Engine::Turbo,
        };
        prefs.write(temp.path()).unwrap();
        let read = Preferences::read(temp.path());
        assert!(read.english);
        assert_eq!(read.appearance, Appearance::Dark);
        assert_eq!(read.engine, Engine::Turbo);
        assert_eq!(read.voice(), read.engine.default_voice());
        assert_eq!(read.language(), read.engine.default_language());
        assert_eq!(read.speed(), 100);
        assert!(!read.synthesis_auto);
        assert!(!read.whisper_cpu);
        assert!(read.speakers_cpu);
        std::fs::write(temp.path().join("preferences.json"), b"broken").unwrap();
        assert!(!Preferences::read(temp.path()).english);
    }
}
