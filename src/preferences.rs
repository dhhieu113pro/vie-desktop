use std::{fs::File, path::Path};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::backend::Engine;

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    pub english: bool,
    pub engine: Engine,
    pub voice: String,
    pub language: String,
    pub speed: i32,
}

impl Default for Preferences {
    fn default() -> Self {
        let engine = Engine::Turbo;
        Self {
            english: false,
            engine,
            voice: engine.default_voice().into(),
            language: engine.default_language().into(),
            speed: 100,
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
    fn round_trip_stale_settings_are_safe() {
        let temp = tempfile::tempdir().unwrap();
        let prefs = Preferences {
            english: true,
            voice: "unknown".into(),
            language: "en".into(),
            speed: 525,
            engine: Engine::Turbo,
        };
        prefs.write(temp.path()).unwrap();
        let read = Preferences::read(temp.path());
        assert!(read.english);
        assert_eq!(read.engine, Engine::Turbo);
        assert_eq!(read.voice(), read.engine.default_voice());
        assert_eq!(read.language(), read.engine.default_language());
        assert_eq!(read.speed(), 100);
        std::fs::write(temp.path().join("preferences.json"), b"broken").unwrap();
        assert!(!Preferences::read(temp.path()).english);
    }
}
