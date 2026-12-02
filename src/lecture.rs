use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write as _,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const MAX_SLIDES: usize = 60;
const MAX_PROJECT: u64 = 2 * 1024 * 1024;

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slide {
    pub title: String,
    pub bullets: Vec<String>,
    pub narration: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub title: String,
    pub lecturer: String,
    pub slides: Vec<Slide>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            title: "Bài giảng mới".into(),
            lecturer: String::new(),
            slides: vec![Slide::default()],
        }
    }
}

impl Project {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.slides.is_empty() && self.slides.len() <= MAX_SLIDES,
            "A lecture needs between 1 and {MAX_SLIDES} slides."
        );
        ensure!(
            self.title.trim().is_empty() || self.title.chars().count() <= 160,
            "Lecture title is too long."
        );
        ensure!(
            self.lecturer.chars().count() <= 120,
            "Lecturer name is too long."
        );
        for (i, slide) in self.slides.iter().enumerate() {
            ensure!(
                slide.title.chars().count() <= 160
                    && slide.bullets.len() <= 20
                    && slide.bullets.iter().all(|b| b.chars().count() <= 300)
                    && slide.narration.chars().count() <= 10_000,
                "Slide {} exceeds the title, bullet, or narration limit.",
                i + 1
            );
        }
        Ok(())
    }

    pub fn outline(name: &str, pages: &[String]) -> Self {
        let slides: Vec<_> = pages
            .iter()
            .filter(|text| !text.trim().is_empty())
            .take(MAX_SLIDES)
            .map(|text| {
                let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty());
                Slide {
                    title: lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(90)
                        .collect(),
                    bullets: lines()
                        .skip(1)
                        .take(6)
                        .map(|line| line.chars().take(260).collect())
                        .collect(),
                    narration: text.chars().take(10_000).collect(),
                }
            })
            .collect();
        Self {
            title: name.chars().take(160).collect(),
            lecturer: String::new(),
            slides: if slides.is_empty() {
                vec![Slide::default()]
            } else {
                slides
            },
        }
    }

    pub fn narrations(&self) -> Vec<String> {
        self.slides
            .iter()
            .filter_map(|slide| {
                if !slide.narration.trim().is_empty() {
                    Some(slide.narration.trim().into())
                } else {
                    let words = std::iter::once(slide.title.as_str())
                        .chain(slide.bullets.iter().map(String::as_str))
                        .map(str::trim)
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>();
                    (!words.is_empty()).then(|| words.join(". "))
                }
            })
            .collect()
    }
}

pub fn draft_path(root: &Path) -> PathBuf {
    root.join("lecture-draft.json")
}

pub fn read(path: &Path) -> Result<Project> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_PROJECT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_PROJECT,
        "Lecture project exceeds 2 MiB."
    );
    let raw: serde_json::Value =
        serde_json::from_slice(&bytes).context("Invalid lecture project")?;
    ensure!(
        raw.get("slides").is_some_and(serde_json::Value::is_array),
        "Lecture project has no slides array."
    );
    let mut project: Project = serde_json::from_value(raw.clone())?;
    if project.lecturer.is_empty()
        && let Some(lecturer) = raw.pointer("/lecture/lecturer").and_then(|v| v.as_str())
    {
        project.lecturer = lecturer.into();
    }
    project.validate()?;
    Ok(project)
}

pub fn write_project(path: &Path, project: &Project) -> Result<()> {
    project.validate()?;
    let bytes = serde_json::to_vec_pretty(project)?;
    ensure!(
        bytes.len() as u64 <= MAX_PROJECT,
        "Lecture project exceeds 2 MiB."
    );
    write_atomic(path, &bytes)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    output.write_all(bytes)?;
    output.persist(path)?;
    Ok(())
}

pub fn presentation(project: &Project) -> Result<String> {
    project.validate()?;
    let title = escape(if project.title.trim().is_empty() {
        "Vie Lecture"
    } else {
        &project.title
    });
    let mut html = format!(
        r#"<!DOCTYPE html><html lang="vi"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>{title}</title><style>
:root{{color-scheme:light dark}}*{{box-sizing:border-box}}body{{margin:0;background:Canvas;color:CanvasText;font:18px system-ui,sans-serif}}
main{{width:min(1024px,100%);margin:auto;padding:2rem}}h1{{font-size:clamp(2rem,5vw,4rem);margin:0 0 1rem}}h2{{font-size:clamp(1.5rem,4vw,3rem);line-height:1.15}}
section{{padding:clamp(1.5rem,5vw,4.5rem);margin:2rem 0;min-height:min(60vh,420px);border:1px solid GrayText;border-radius:1rem}}
small{{color:GrayText}}li{{margin-bottom:.8rem}}details{{margin-top:1.5rem;white-space:pre-wrap}}a{{color:inherit}}
@media print{{main{{width:auto;padding:0}}header{{display:none}}section{{break-after:page;margin:0;border:0;min-height:0}}}}
</style></head><body><main><header><small>VIE LECTURE</small><h1>{title}</h1>"#
    );
    if !project.lecturer.trim().is_empty() {
        write!(html, "<p>{}</p>", escape(&project.lecturer))?;
    }
    html.push_str("</header>");
    for (index, slide) in project.slides.iter().enumerate() {
        let number = index + 1;
        write!(
            html,
            "<section id=\"slide-{number}\"><small>{number:02} / {:02}</small><h2>{}</h2>",
            project.slides.len(),
            escape(&slide.title)
        )?;
        if !slide.bullets.is_empty() {
            html.push_str("<ul>");
            for bullet in &slide.bullets {
                write!(html, "<li>{}</li>", escape(bullet))?;
            }
            html.push_str("</ul>");
        }
        if !slide.narration.is_empty() {
            write!(
                html,
                "<details><summary>Narration / Lời dẫn</summary><p>{}</p></details>",
                escape(&slide.narration)
            )?;
        }
        html.push_str("</section>\n");
    }
    html.push_str("</main></body></html>\n");
    Ok(html)
}

fn escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_and_narration_preserve_order_and_default_to_slide_text() {
        let mut project = Project::outline(
            "Lesson",
            &["Title\nBullet".into(), "".into(), "Second".into()],
        );
        assert_eq!(project.slides.len(), 2);
        assert_eq!(project.slides[0].title, "Title");
        assert_eq!(project.slides[0].bullets, ["Bullet"]);
        project.slides[0].narration.clear();
        assert_eq!(project.narrations(), ["Title. Bullet", "Second"]);
    }

    #[test]
    fn draft_round_trips_and_markup_is_escaped_in_self_contained_export() {
        let project = Project {
            title: "<script>alert(1)</script>".into(),
            lecturer: "Professor & guest".into(),
            slides: vec![Slide {
                title: "Start".into(),
                bullets: vec!["<iframe>".into()],
                narration: "Welcome".into(),
            }],
        };
        let dir = tempfile::tempdir().unwrap();
        let path = draft_path(dir.path());
        write_project(&path, &project).unwrap();
        assert_eq!(read(&path).unwrap(), project);
        let html = presentation(&project).unwrap();
        assert!(!html.contains("<script>") && !html.contains("<iframe>"));
        assert!(html.contains("&lt;script&gt;") && html.contains("Professor &amp; guest"));
        assert!(html.contains("id=\"slide-1\"") && html.contains("default-src 'none'"));
    }

    #[test]
    fn reads_compatible_legacy_slide_fields_without_provider_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.json");
        std::fs::write(&path,br#"{"title":"Demo","lecture":{"lecturer":"Linh"},"sourceImages":[{"file":"secret.png"}],"slides":[{"title":"Intro","bullets":[],"narration":"Hello","layout":"title"}]}"#).unwrap();
        let project = read(&path).unwrap();
        assert_eq!(project.lecturer, "Linh");
        assert_eq!(project.narrations(), ["Hello"]);
        assert!(!presentation(&project).unwrap().contains("secret.png"));
    }
}
