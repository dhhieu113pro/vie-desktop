use super::*;
use gpui_kit::component::input::Input;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use subtitles_view::DubInspector;

#[derive(Default, Serialize, Deserialize)]
struct Project {
    source: PathBuf,
    title: String,
    captions: String,
    original: Option<String>,
    language: Option<String>,
    reviewed: bool,
    takes: Vec<String>,
    rendered: bool,
    cast: SavedCast,
    #[serde(default)]
    extraction: ocr::Mode,
    #[serde(default)]
    mix: Mix,
    #[serde(default)]
    ocr_cache: Option<String>,
}

// Persist voice IDs instead of references to the runtime voice catalog.
#[derive(Default, Serialize, Deserialize)]
struct SavedCast {
    #[serde(default)]
    model: diarize::Model,
    turns: Vec<(u64, u64, usize)>,
    suggestions: Vec<(String, Option<u16>)>,
    voices: Vec<(usize, Engine, Option<String>)>,
    assignments: Vec<((u64, u64), usize)>,
    count: usize,
    requested: Option<u8>,
    rendered: Option<(String, Vec<Option<usize>>)>,
}
impl From<&speakers::Cast> for SavedCast {
    fn from(c: &speakers::Cast) -> Self {
        Self {
            turns: c.turns.clone(),
            count: c.count,
            model: c.model,
            requested: c.requested,
            rendered: c.rendered.clone(),
            suggestions: c
                .suggestions
                .iter()
                .map(|s| (s.row.voice.id.to_owned(), s.pitch_hz))
                .collect(),
            voices: c
                .voices
                .iter()
                .map(|(&(id, e), v)| (id, e, v.map(str::to_owned)))
                .collect(),
            assignments: c.assignments.iter().map(|(&k, &v)| (k, v)).collect(),
        }
    }
}
impl From<SavedCast> for speakers::Cast {
    fn from(c: SavedCast) -> Self {
        let suggestions = c
            .suggestions
            .into_iter()
            .map(|(id, pitch_hz)| {
                let voice = Engine::Turbo.voices().iter().find(|v| v.id == id)?;
                Some(voice_match::Suggestion {
                    row: voice_catalog::row(Engine::Turbo, voice),
                    pitch_hz,
                })
            })
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default();
        Self {
            turns: c.turns,
            count: c.count,
            model: c.model,
            requested: c.requested,
            rendered: c.rendered,
            suggestions,
            voices: c
                .voices
                .into_iter()
                .map(|(id, e, v)| {
                    (
                        (id, e),
                        v.and_then(|name| e.voices().iter().find(|v| v.id == name).map(|v| v.id)),
                    )
                })
                .collect(),
            assignments: c.assignments.into_iter().collect(),
            ..Default::default()
        }
    }
}

fn manifest(root: &Path, source: &Path) -> PathBuf {
    let key = Sha256::digest(source.as_os_str().as_encoded_bytes());
    root.join("Dubbing").join(format!("{key:x}.json"))
}

impl Project {
    fn save(&self, root: &Path) -> Result<()> {
        let path = manifest(root, &self.source);
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.persist(path)?;
        Ok(())
    }
    fn read(path: &Path) -> Result<Self> {
        let p: Self = serde_json::from_reader(File::open(path)?)?;
        anyhow::ensure!(
            p.cast.count <= 10000
                && p.cast
                    .turns
                    .iter()
                    .all(|&(a, b, id)| a <= b && id < p.cast.count),
            "Invalid saved speaker turns"
        );
        Ok(p)
    }
    fn step(&self) -> usize {
        if self.rendered && !self.takes.is_empty() {
            5
        } else if !subtitles::parse(&self.captions).is_ok_and(|c| !c.is_empty()) {
            1
        } else if self.original.is_none() {
            2
        } else if self.reviewed {
            4
        } else {
            3
        }
    }
}

struct Card {
    source: PathBuf,
    title: String,
    thumbnail: Option<PathBuf>,
    step: usize,
    missing: bool,
}
fn cards(root: &Path, takes: &[Take]) -> Vec<Card> {
    let Ok(entries) = fs::read_dir(root.join("Dubbing")) else {
        return vec![];
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort_by_cached_key(|e| std::cmp::Reverse(e.metadata().and_then(|m| m.modified()).ok()));
    paths
        .into_iter()
        .filter_map(|entry| {
            let path = entry.path();
            let mut p = Project::read(&path).ok()?;
            p.takes.retain(|id| takes.iter().any(|t| &t.id == id));
            let image = path.with_extension("png");
            Some(Card {
                step: p.step(),
                missing: !p.source.is_file(),
                source: p.source,
                title: p.title,
                thumbnail: image.is_file().then_some(image),
            })
        })
        .collect()
}
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Mix {
    pub original: u8,
    pub fit: bool,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            original: 75,
            fit: true,
        }
    }
}
pub(super) struct Library {
    pub mix: Mix,
    pub visible: bool,
    pub query: Entity<InputState>,
    pub takes: Vec<String>,
    pub title: Option<String>,
    pub rendered_text: Option<SharedString>,
    pub mode: ocr::Mode,
    pub evidence: Vec<ocr::Line>,
    cards: Vec<Card>,
}

impl Library {
    pub fn new(window: &mut Window, cx: &mut Context<Studio>) -> Self {
        Self {
            visible: false,
            mix: Default::default(),
            query: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Tìm theo tên / Search by title…")
            }),
            cards: vec![],
            title: None,
            takes: vec![],
            rendered_text: None,
            mode: Default::default(),
            evidence: vec![],
        }
    }
    pub fn detach(&mut self) {
        self.mix = Default::default();
        self.title = None;
        self.takes.clear();
        self.rendered_text = None;
        self.mode = Default::default();
        self.evidence.clear();
    }
}
impl Studio {
    pub(super) fn video_locked(&self) -> bool {
        self.busy
            || self.dub_choosing
            || self.dub_download.is_some()
            || self.dub_transcribe.is_some()
            || self.subtitle_cue_draft.is_some()
    }
    pub(super) fn has_video_take(&self, cx: &App) -> bool {
        if self.dub_source.is_none() {
            return self.selected.as_ref().is_some_and(|t| t.has_subtitles);
        }
        self.library.rendered_text.as_ref() == Some(&self.subtitle_text.read(cx).value())
            && self
                .library
                .takes
                .first()
                .is_some_and(|id| self.takes.iter().any(|t| &t.id == id))
    }
    pub(super) fn save_video(&mut self, cx: &App) -> bool {
        if self.library.visible {
            return true;
        }
        let (Some(source), Some(store)) = (&self.dub_source, &self.store) else {
            return true;
        };
        let text = self.subtitle_text.read(cx).value();
        let p = Project {
            source: source.clone(),
            title: self.dub_source_name().unwrap_or_default(),
            reviewed: self.dub_reviewed_text.as_ref() == Some(&text),
            captions: text.to_string(),
            original: self.dub_original_transcript.clone(),
            language: self.dub_caption_language.clone(),
            takes: self.library.takes.clone(),
            rendered: self.has_video_take(cx),
            cast: (&self.speakers).into(),
            mix: self.library.mix,
            extraction: if self.library.mode == ocr::Mode::Vision {
                ocr::Mode::Combined
            } else {
                self.library.mode
            },
            ocr_cache: if self.library.evidence.is_empty() {
                None
            } else {
                ocr::cache_id(source, store.root())
            },
        };
        if let Err(e) = p.save(store.root()) {
            self.message = Some(format!(
                "{} {e}",
                self.tr("Không thể lưu video.", "Could not save video project.")
            ));
            return false;
        }
        true
    }
    pub(super) fn show_videos(&mut self, cx: &mut Context<Self>) {
        if !self.save_video(cx) {
            return;
        }
        self.refresh_cards();
        self.library.visible = true;
        self.message = None;
        cx.notify();
    }
    pub(super) fn refresh_cards(&mut self) {
        self.library.cards = self
            .store
            .as_ref()
            .map(|s| cards(s.root(), &self.takes))
            .unwrap_or_default();
    }
    pub(super) fn reset_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_dub_preview();
        self.reset_dub_player(window, cx);
        self.playback = None;
        self.selected = None;
        self.library.detach();
        self.dub_source = None;
        self.dub_inspector = DubInspector::Video;
        self.speakers = Default::default();
        self.dub_caption_language = None;
        self.dub_original_transcript = None;
        self.dub_reviewed_text = None;
        self.subtitle_show_source = false;
        self.subtitle_text
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.message = None;
    }
    pub(super) fn open_video(
        &mut self,
        path: PathBuf,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.save_video(cx) {
            return false;
        }
        let saved = self
            .store
            .as_ref()
            .map(|s| manifest(s.root(), &path))
            .filter(|p| p.exists());
        let project = match saved.as_deref().map(Project::read).transpose() {
            Ok(p) => p,
            Err(e) => {
                self.message = Some(e.to_string());
                return false;
            }
        };
        if self.dub_source.is_some() || project.is_some() || self.library.visible {
            self.reset_video(window, cx);
        }
        self.library.visible = false;
        self.library.title = Some(if title.is_empty() {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            title
        });
        self.dub_source = Some(path);
        if let Some(mut p) = project {
            p.takes.retain(|id| self.takes.iter().any(|t| &t.id == id));
            self.dub_inspector = match p.step() {
                2 => DubInspector::Translate,
                3 => DubInspector::Review,
                4 | 5 => DubInspector::Dub,
                _ => DubInspector::Video,
            };
            self.library.title = Some(p.title);
            self.library.mix = p.mix;
            self.library.mix.original = self.library.mix.original.min(100);
            self.library.mode = match p.extraction {
                ocr::Mode::Vision => ocr::Mode::Combined,
                m => m,
            };
            if let (Some(store), Some(source), Some(id)) =
                (&self.store, &self.dub_source, p.ocr_cache)
            {
                self.library.evidence = ocr::restore(source, store.root(), &id);
            }
            self.subtitle_text
                .update(cx, |input, cx| input.set_value(p.captions, window, cx));
            let text = self.subtitle_text.read(cx).value();
            self.dub_reviewed_text = p.reviewed.then(|| text.clone());
            self.dub_original_transcript = p.original;
            self.dub_caption_language = p.language;
            self.speakers = p.cast.into();
            self.library.takes = p.takes;
            if p.rendered {
                self.library.rendered_text = Some(text);
                self.selected = self
                    .takes
                    .iter()
                    .find(|t| Some(&t.id) == self.library.takes.first())
                    .cloned();
                self.refresh_dub_take();
            }
        }
        self.load_dub_preview(0, cx);
        self.save_video(cx);
        cx.notify();
        true
    }
    pub(super) fn thumbnail_path(&self) -> Option<PathBuf> {
        Some(manifest(self.store.as_ref()?.root(), self.dub_source.as_ref()?).with_extension("png"))
    }
    pub(super) fn video_grid(
        &self,
        viewport: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let surface = cx.theme().muted;
        let query = voice_catalog::searchable(self.library.query.read(cx).value().trim());
        let locked = self.video_locked();
        let width = f32::from(viewport.width) - 52.;
        let columns = ((width + 16.) / 270.).floor().max(1.);
        let w = ((width - (columns - 1.) * 16.) / columns).floor();
        let labels = [
            self.tr("Đã nhập", "Imported"),
            self.tr("Đã có phụ đề", "Transcribed"),
            self.tr("Đã dịch", "Translated"),
            self.tr("Đã duyệt", "Reviewed"),
            self.tr("Đã lồng tiếng", "Dubbed"),
        ];
        let mut grid = h_flex().w_full().flex_wrap().gap(px(16.)).items_start();
        let mut count = 0;
        for (i, card) in self.library.cards.iter().enumerate() {
            if !voice_catalog::searchable(&card.title).contains(&query) {
                continue;
            }
            count += 1;
            let path = card.source.clone();
            let color = if card.step == 5 {
                rgb(0x2aad83)
            } else {
                rgb(0x5786ed)
            };
            let mut thumb = div()
                .w_full()
                .h(px(w * 0.5625))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(0x161d2a))
                .text_color(rgb(0xb4bfd2));
            thumb = if let Some(image) = &card.thumbnail {
                thumb.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover))
            } else {
                thumb.child("▶")
            };
            grid = grid.child(
                v_flex()
                    .id(("video-card", i))
                    .w(px(w))
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .overflow_hidden()
                    .when(!locked, |el| {
                        el.cursor_pointer()
                            .hover(move |el| el.border_color(color).bg(surface))
                            .on_click(cx.listener(move |s, _, window, cx| {
                                if !s.video_locked() {
                                    s.open_video(path.clone(), String::new(), window, cx);
                                }
                            }))
                    })
                    .child(thumb)
                    .child(
                        v_flex()
                            .p_3()
                            .gap_2()
                            .child(
                                div()
                                    .w_full()
                                    .font_semibold()
                                    .truncate()
                                    .child(card.title.clone()),
                            )
                            .child(
                                h_flex()
                                    .text_sm()
                                    .gap_2()
                                    .child(div().size(px(8.)).rounded_full().bg(color))
                                    .child(div().flex_1().child(labels[card.step - 1]))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(format!("{} / 5", card.step)),
                                    ),
                            )
                            .child(h_flex().gap_1().children((0..5).map(|n| {
                                div()
                                    .flex_1()
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(if n < card.step {
                                        Hsla::from(color)
                                    } else {
                                        border
                                    })
                            })))
                            .when(card.missing, |el| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(0xe78d52))
                                        .child(self.tr("Thiếu video nguồn", "Source file missing")),
                                )
                            }),
                    ),
            );
        }
        let empty = self.library.cards.is_empty();
        let hint = if empty {
            self.tr(
                "Nhập MP4, MOV hoặc liên kết YouTube / Douyin.",
                "Import an MP4, MOV, YouTube or Douyin link to get started.",
            )
        } else {
            self.tr("Thử tên khác.", "Try another title.")
        };
        v_flex()
            .size_full()
            .min_h_0()
            .child(
                h_flex()
                    .px_5()
                    .py_3()
                    .gap_3()
                    .flex_wrap()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        Button::new("videos-exit")
                            .ghost()
                            .label(self.tr("← Trang chính", "← Studio"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.page = Page::Studio;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .font_semibold()
                            .text_lg()
                            .child(self.tr("Video lồng tiếng", "Dubbing videos")),
                    )
                    .child(
                        Button::new("video-subtitles")
                            .outline()
                            .disabled(locked)
                            .label(self.tr("Chỉ phụ đề", "Subtitles only"))
                            .on_click(cx.listener(|s, _, window, cx| {
                                if s.dub_source.is_some() {
                                    s.reset_video(window, cx);
                                }
                                s.library.visible = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("dub-import-video")
                            .primary()
                            .disabled(locked)
                            .label(self.tr("+ Nhập video", "+ Import video"))
                            .on_click(
                                cx.listener(|s, _, window, cx| s.open_dub_import(window, cx)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .px_5()
                    .py_4()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .max_w(px(440.))
                            .child(Input::new(&self.library.query)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(format!("{count} / {}", self.library.cards.len())),
                    ),
            )
            .child(
                div()
                    .id("video-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_5()
                    .pb_5()
                    .when(count == 0, |el| {
                        el.child(
                            v_flex()
                                .w_full()
                                .p_8()
                                .items_center()
                                .gap_2()
                                .rounded_lg()
                                .bg(surface)
                                .child(div().font_semibold().child(if empty {
                                    self.tr("Chưa có video", "No videos yet")
                                } else {
                                    self.tr("Không tìm thấy video", "No matching videos")
                                }))
                                .child(div().text_sm().text_color(muted).child(hint)),
                        )
                    })
                    .child(grid),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Engine, Project, Result, cards, manifest, speakers, voice_catalog};

    #[test]
    fn stages_require_valid_captions_and_a_current_take() {
        let mut project = Project::default();
        assert_eq!(project.step(), 1);
        project.captions = "1\n00:00:00,000 --> 00:00:02,000\nXin chào\n".into();
        assert_eq!(project.step(), 2);
        project.original = Some("Hello".into());
        assert_eq!(project.step(), 3);
        project.reviewed = true;
        assert_eq!(project.step(), 4);
        project.takes.push("take1".into());
        assert_eq!(project.step(), 4);
        project.rendered = true;
        assert_eq!(project.step(), 5);
        project.takes.clear();
        assert_eq!(project.step(), 4);
    }

    #[test]
    fn separate_sources_restore_cast_and_searchable_titles() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut cast = speakers::Cast {
            count: 1,
            turns: vec![(0, 1000, 0)],
            ..Default::default()
        };
        cast.voices.insert((0, Engine::Turbo), Some("mai_anh"));
        cast.assignments.insert((0, 1000), 0);
        let mut p = Project {
            title: "Đoạn phim".into(),
            source: root.join("a/movie.mp4"),
            cast: (&cast).into(),
            ..Default::default()
        };
        p.save(root)?;
        let path = manifest(root, &p.source);
        p.source = root.join("b/movie.mp4");
        p.save(root)?;
        p.save(root)?;
        let list = cards(root, &[]);
        assert_eq!(list.len(), 2);
        assert!(
            list.iter()
                .all(|c| c.missing && voice_catalog::searchable(&c.title).contains("doan"))
        );
        let restored: speakers::Cast = Project::read(&path)?.cast.into();
        assert_eq!(restored.turns, cast.turns);
        assert_eq!(restored.voices, cast.voices);
        assert_eq!(restored.assignments, cast.assignments);
        Ok(())
    }
}
