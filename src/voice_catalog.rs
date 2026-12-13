//! Browse the locally supported presets without changing the synthesis catalog.

use crate::backend::{Engine, Voice};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VoiceFilter {
    #[default]
    All,
    Male,
    Female,
}

impl VoiceFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Male, Self::Female];

    pub fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::All, false) => "Tất cả",
            (Self::All, true) => "All",
            (Self::Male, false) => "Nam",
            (Self::Male, true) => "Male",
            (Self::Female, false) => "Nữ",
            (Self::Female, true) => "Female",
        }
    }
}

#[derive(Clone, Copy)]
enum Accent {
    North,
    Central,
    South,
}

impl Accent {
    fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::North, false) => "Miền Bắc",
            (Self::North, true) => "Northern",
            (Self::Central, false) => "Miền Trung",
            (Self::Central, true) => "Central",
            (Self::South, false) => "Miền Nam",
            (Self::South, true) => "Southern",
        }
    }
}

#[derive(Clone, Copy)]
enum VoiceStyle {
    Natural,
    Storytelling,
    News,
    Audiobook,
}

impl VoiceStyle {
    fn label(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Natural, false) => "Tự nhiên",
            (Self::Natural, true) => "Natural",
            (Self::Storytelling, false) => "Kể chuyện",
            (Self::Storytelling, true) => "Storytelling",
            (Self::News, false) => "Tin tức",
            (Self::News, true) => "News",
            (Self::Audiobook, false) => "Đọc truyện",
            (Self::Audiobook, true) => "Audiobook",
        }
    }
}

#[derive(Clone, Copy)]
pub struct VoiceRow {
    pub voice: &'static Voice,
    pub name: &'static str,
    pub gender: Option<VoiceFilter>,
    accent: Option<Accent>,
    style: Option<VoiceStyle>,
    pub fixed_language: Option<&'static str>,
    pub featured: bool,
}

impl VoiceRow {
    pub fn detail(self, engine: Engine, text_language: &'static str, english: bool) -> String {
        let language = self.fixed_language.unwrap_or(text_language);
        let kind = if let Some(accent) = self.accent {
            accent.label(english)
        } else if language == "auto" {
            if engine == Engine::Supertonic && english {
                "Multilingual"
            } else if engine == Engine::Supertonic {
                "Đa ngôn ngữ"
            } else if english {
                "Built-in voice"
            } else {
                "Giọng có sẵn"
            }
        } else {
            language_label(engine, language, english).unwrap_or(engine.label())
        };
        let mut detail = self.gender.map_or_else(
            || kind.to_owned(),
            |gender| format!("{} · {kind}", gender.label(english)),
        );
        if let Some(style) = self.style {
            detail.push_str(" · ");
            detail.push_str(style.label(english));
        }
        detail
    }
}

pub fn language_label(engine: Engine, code: &str, english: bool) -> Option<&'static str> {
    engine
        .languages()
        .iter()
        .find(|item| item.code == code)
        .map(|item| match (item.code, english) {
            ("auto", false) => "Tự động",
            ("vi", true) => "Vietnamese",
            _ => item.label,
        })
}

pub fn row(engine: Engine, voice: &'static Voice) -> VoiceRow {
    let (name, _) = voice.label.split_once(" · ").unwrap_or((voice.label, ""));
    let (gender, accent, style, fixed_language, featured) = match engine {
        Engine::Kokoro => {
            let (gender, language) = match voice.id.as_bytes() {
                [b'a', b'f', b'_', ..] => (Some(VoiceFilter::Female), Some("en-us")),
                [b'a', b'm', b'_', ..] => (Some(VoiceFilter::Male), Some("en-us")),
                [b'b', b'f', b'_', ..] => (Some(VoiceFilter::Female), Some("en-gb")),
                [b'b', b'm', b'_', ..] => (Some(VoiceFilter::Male), Some("en-gb")),
                [b'e', b'f', b'_', ..] => (Some(VoiceFilter::Female), Some("es")),
                [b'e', b'm', b'_', ..] => (Some(VoiceFilter::Male), Some("es")),
                _ => (None, None),
            };
            (gender, None, None, language, false)
        }
        Engine::Supertonic => (
            match voice.id.as_bytes().first() {
                Some(b'F') => Some(VoiceFilter::Female),
                Some(b'M') => Some(VoiceFilter::Male),
                _ => None,
            },
            None,
            None,
            None,
            false,
        ),
        Engine::Turbo => {
            let (gender, accent, style, featured) = turbo_metadata(voice.id);
            (gender, accent, style, Some("vi"), featured)
        }
    };
    VoiceRow {
        voice,
        name,
        gender,
        accent,
        style,
        fixed_language,
        featured,
    }
}

// Only inspect metadata for desktop preset IDs; catalog aliases are not added
// as duplicate presets or passed to the backend.
fn turbo_metadata(
    id: &str,
) -> (
    Option<VoiceFilter>,
    Option<Accent>,
    Option<VoiceStyle>,
    bool,
) {
    let Some(entry) = vie_core::vieneu::catalog::lookup(id) else {
        return (None, None, None, false);
    };
    let gender = match entry["gender"].as_str() {
        Some("female") => Some(VoiceFilter::Female),
        Some("male") => Some(VoiceFilter::Male),
        _ => None,
    };
    let mut description = entry["description"]
        .as_str()
        .unwrap_or_default()
        .split(" · ");
    let accent = match description.nth(1) {
        Some("Bắc") => Some(Accent::North),
        Some("Trung") => Some(Accent::Central),
        Some("Nam") => Some(Accent::South),
        _ => None,
    };
    let style = match description.next() {
        Some("Giọng đọc tự nhiên" | "Phong cách tự nhiên") => Some(VoiceStyle::Natural),
        Some("Phong cách kể chuyện") => Some(VoiceStyle::Storytelling),
        Some("Phong cách tin tức") => Some(VoiceStyle::News),
        Some("Phong cách đọc truyện") => Some(VoiceStyle::Audiobook),
        _ => None,
    };
    (
        gender,
        accent,
        style,
        entry["featured"].as_u64().is_some_and(|n| n > 0),
    )
}

pub fn initials(name: &str) -> String {
    let mut parts: Vec<_> = name.split_whitespace().rev().take(2).collect();
    parts.reverse();
    parts
        .into_iter()
        .filter_map(|part| part.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

pub fn searchable(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'đ' { 'd' } else { c })
        .collect()
}

pub fn compatible(row: VoiceRow, language: &str) -> bool {
    language == "auto" || row.fixed_language.is_none_or(|code| code == language)
}

pub fn visible(
    engine: Engine,
    language: &'static str,
    filter: VoiceFilter,
    query: &str,
) -> Vec<VoiceRow> {
    let query = searchable(query);
    let words: Vec<_> = query.split_whitespace().collect();
    engine
        .voices()
        .iter()
        .map(|voice| row(engine, voice))
        .filter(|row| {
            compatible(*row, language)
                && (filter == VoiceFilter::All || row.gender == Some(filter))
                && (words.is_empty() || {
                    let haystack = searchable(&format!(
                        "{} {} {} {}",
                        row.voice.label,
                        row.voice.id,
                        row.detail(engine, language, false),
                        row.detail(engine, language, true)
                    ));
                    words.iter().all(|word| haystack.contains(word))
                })
        })
        .collect()
}

pub fn voice_for_language(
    engine: Engine,
    current: &'static str,
    language: &'static str,
) -> &'static str {
    let mut compatible = engine
        .voices()
        .iter()
        .filter(|voice| self::compatible(row(engine, voice), language));
    compatible
        .clone()
        .find(|voice| voice.id == current)
        .or_else(|| compatible.next())
        .map_or(current, |voice| voice.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kokoro_locale_and_gender_filters_compose() {
        let rows = visible(Engine::Kokoro, "en-gb", VoiceFilter::Female, "");
        assert_eq!(
            rows.iter().map(|row| row.voice.id).collect::<Vec<_>>(),
            ["bf_alice", "bf_emma", "bf_isabella", "bf_lily"]
        );
        assert_eq!(
            voice_for_language(Engine::Kokoro, "af_heart", "en-gb"),
            "bf_alice"
        );
        assert_eq!(
            voice_for_language(Engine::Kokoro, "bf_emma", "auto"),
            "bf_emma"
        );
    }

    #[test]
    fn search_accepts_vietnamese_with_or_without_diacritics() {
        let rows = visible(Engine::Turbo, "vi", VoiceFilter::All, "hai dang");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].voice.id, "minh_quan_pro");
        assert!(rows[0].featured);
        assert_eq!(initials("Ngọc Huyền"), "NH");
        assert_eq!(
            visible(Engine::Turbo, "vi", VoiceFilter::Female, "ngoc huyen")[0].name,
            "Ngọc Huyền"
        );
    }

    #[test]
    fn turbo_catalog_covers_current_presets_without_expanding_aliases() {
        let rows = visible(Engine::Turbo, "vi", VoiceFilter::All, "");
        assert_eq!(rows.len(), Engine::Turbo.voices().len());
        assert!(
            rows.iter()
                .all(|row| row.gender.is_some() && row.accent.is_some())
        );
        assert_eq!(
            visible(Engine::Turbo, "vi", VoiceFilter::Female, "tin tuc")[0].name,
            "Mai Anh"
        );
    }

    #[test]
    fn multilingual_voice_stays_selected_when_text_language_changes() {
        assert_eq!(voice_for_language(Engine::Supertonic, "M4", "vi"), "M4");
        assert_eq!(
            visible(Engine::Supertonic, "vi", VoiceFilter::Male, "").len(),
            5
        );
    }
}
