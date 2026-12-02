use crate::compose::{MAX_SCENES, Project, Scene};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{io::Write as _, path::Path};

const SCHEMA: &str = "vie-compose/v1";

/// A portable story outline: no paths, images, model IDs, or provider settings.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Portable {
    schema: String,
    portrait: bool,
    scenes: Vec<PortableScene>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortableScene {
    title: String,
    narration: String,
}

pub fn open(path: &Path) -> Result<Project> {
    let raw = crate::text_import::read_ext(path, "json")?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).context("Invalid Compose project JSON")?;
    let p = if value.get("schema").is_some() {
        let portable: Portable =
            serde_json::from_value(value).context("Invalid native Compose project")?;
        ensure!(
            portable.schema == SCHEMA,
            "This Compose project format is not supported."
        );
        Project {
            portrait: portable.portrait,
            scenes: portable
                .scenes
                .into_iter()
                .map(|s| Scene {
                    title: s.title,
                    narration: s.narration,
                    image: None,
                })
                .collect(),
        }
    } else {
        legacy(value)?
    };
    p.validate()?;
    Ok(p)
}

fn legacy(value: serde_json::Value) -> Result<Project> {
    let scenes = value
        .get("scenes")
        .and_then(|v| v.as_array())
        .context("This file has no Compose scenes.")?;
    ensure!(
        (1..=MAX_SCENES).contains(&scenes.len()),
        "A Compose project needs 1–{MAX_SCENES} scenes."
    );
    ensure!(
        value
            .get("version")
            .is_none_or(|v| v.as_str() == Some("1.0")),
        "This legacy Compose version is not supported."
    );
    // The original Script omitted format for Shorts projects.
    let portrait = match value.get("format") {
        None => true,
        Some(v) if matches!(v.as_str(), Some("shorts")) => true,
        Some(v) if matches!(v.as_str(), Some("youtube")) => false,
        _ => bail!("This file is not a legacy Shorts or YouTube Compose script."),
    };
    ensure!(
        scenes
            .iter()
            .any(|s| s.get("voiceText").is_some() || s.get("templateData").is_some()),
        "This file is not a supported native or legacy Compose project."
    );
    let scenes = scenes
        .iter()
        .enumerate()
        .map(|(i, scene)| {
            ensure!(
                scene.is_object(),
                "Legacy Compose scene {} is invalid.",
                i + 1
            );
            let narration = match scene.get("voiceText") {
                Some(v) => v.as_str().with_context(|| {
                    format!("Legacy Compose scene {} has invalid narration.", i + 1)
                })?,
                None => "",
            };
            let title = scene
                .get("templateData")
                .and_then(|v| {
                    ["headline", "title"].into_iter().find_map(|key| {
                        v.get(key)
                            .and_then(|t| t.as_str())
                            .map(str::trim)
                            .filter(|t| !t.is_empty())
                    })
                })
                .unwrap_or_default();
            Ok(Scene {
                title: title.into(),
                narration: narration.into(),
                image: None,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        scenes
            .iter()
            .any(|s| !s.title.trim().is_empty() || !s.narration.trim().is_empty()),
        "The legacy Compose script has no importable titles or narration."
    );
    Ok(Project { scenes, portrait })
}

pub fn export(path: &Path, project: &Project) -> Result<()> {
    project.validate()?;
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
        "Choose a .json output filename."
    );
    let portable = Portable {
        schema: SCHEMA.to_owned(),
        portrait: project.portrait,
        scenes: project
            .scenes
            .iter()
            .map(|s| PortableScene {
                title: s.title.clone(),
                narration: s.narration.clone(),
            })
            .collect(),
    };
    let bytes = serde_json::to_vec_pretty(&portable)?;
    ensure!(
        bytes.len() <= crate::text_import::MAX_TEXT_BYTES as usize,
        "Compose project text exceeds 2 MiB."
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&bytes)?;
    file.persist_noclobber(path)
        .context("Choose a new project filename; existing files are not overwritten.")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_only_round_trip_never_exposes_local_images() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("portable.json");
        let project = Project {
            portrait: true,
            scenes: vec![
                Scene {
                    title: "Xin chào".into(),
                    narration: "Cảnh đầu.".into(),
                    image: Some(tmp.path().join("private-image.png")),
                },
                Scene {
                    title: "Second".into(),
                    ..Scene::default()
                },
            ],
        };
        export(&path, &project).unwrap();
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(!json.contains("image") && !json.contains("private-image.png"));
        let p = open(&path).unwrap();
        assert!(p.portrait && p.scenes.iter().all(|s| s.image.is_none()));
        assert_eq!(p.scenes[0].narration, "Cảnh đầu.");
        assert_eq!(p.scenes[1].title, "Second");
        assert!(export(&path, &project).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), json);
    }

    #[test]
    fn legacy_import_preserves_order_format_and_only_text() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("script.json");
        std::fs::write(&path, r#"{"version":"1.0","format":"youtube","voice":{"provider":"remote"},
            "metadata":{"source":{"url":"https://ignored.invalid"}},
            "scenes":[{"voiceText":"First narration.","templateData":{"headline":"First","image":"/tmp/private.png"}},
                      {"voiceText":"Second narration.","templateData":{"title":"Second"},"bg":"https://ignored.invalid"}]}"#).unwrap();
        let p = open(&path).unwrap();
        assert!(!p.portrait);
        assert_eq!(
            p.scenes
                .iter()
                .map(|s| s.title.as_str())
                .collect::<Vec<_>>(),
            ["First", "Second"]
        );
        assert_eq!(p.scenes[1].narration, "Second narration.");
        assert!(p.scenes.iter().all(|s| s.image.is_none()));
        std::fs::write(&path, r#"{"scenes":[{"voiceText":"A short."}]}"#).unwrap();
        assert!(open(&path).unwrap().portrait);
    }

    #[test]
    fn rejects_unknown_schema_paths_and_bad_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("script.json");
        for input in [
            r#"{"schema":"vie-compose/v2","portrait":true,"scenes":[]}"#,
            r#"{"schema":"vie-compose/v1","portrait":false,"scenes":[{"title":"A","narration":"","image":"../../private.png"}]}"#,
            r#"{"scenes":[{"title":"unrelated"}]}"#,
            r#"{"scenes":[{"voiceText":69}]}"#,
            r#"{"scenes":[{"voiceText":"A\u0000B"}]}"#,
        ] {
            std::fs::write(&path, input).unwrap();
            assert!(open(&path).is_err(), "{input}");
        }
        std::fs::write(
            &path,
            "x".repeat(crate::text_import::MAX_TEXT_BYTES as usize + 1),
        )
        .unwrap();
        assert!(open(&path).is_err());
    }
}
