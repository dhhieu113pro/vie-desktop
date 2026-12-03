mod appearance;
mod audio_export;
mod audio_export_view;
mod backend;
mod batch;
mod compose;
mod compose_project;
mod compose_view;
mod dialogue;
mod dialogue_view;
mod dictionary;
mod dictionary_view;
mod documents;
mod documents_view;
mod dubbing;
mod dubbing_view;
mod history_view;
mod lecture;
mod lecture_view;
mod media;
mod models;
mod models_view;
mod preferences;
mod runtime_privacy;
mod studio;
mod subtitles;
mod subtitles_view;
mod text_import;

use std::{
    fs::File,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Result, anyhow};
use gpui_kit::{
    component::{
        ActiveTheme, Disableable, StyledExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        input::{InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    *,
};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink};

use backend::{Engine, Request};
use preferences::{Appearance, Preferences};
use studio::{SourceKind, StudioWorker, Take, TakeStore};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Studio,
    Batch,
    Dialogue,
    Subtitles,
    Documents,
    Lecture,
    Compose,
    Dictionary,
    History,
    Setup,
}

struct Playback {
    sink: Sink,
    _stream: OutputStream,
}

impl Playback {
    fn open(path: PathBuf) -> Result<Self> {
        let stream = OutputStreamBuilder::open_default_stream()?;
        let sink = Sink::connect_new(stream.mixer());
        sink.append(Decoder::try_from(File::open(path)?)?);
        Ok(Self {
            sink,
            _stream: stream,
        })
    }
}

struct Studio {
    page: Page,
    english: bool,
    appearance: Appearance,
    text: Entity<TextareaState>,
    batch_text: Entity<TextareaState>,
    dialogue_text: Entity<TextareaState>,
    subtitle_text: Entity<TextareaState>,
    document: Option<documents::Imported>,
    document_page: usize,
    document_loading: bool,
    lecture: lecture_view::Editor,
    compose: compose_view::Editor,
    slide_video: Option<(Page, Arc<compose::Progress>, usize)>,
    dictionary_text: Entity<TextareaState>,
    dictionary_saving: bool,
    subtitle_progress: Option<(Arc<dialogue::Progress>, usize)>,
    video_export: Option<Arc<AtomicBool>>,
    mp3_exporting: bool,
    dialogue_voices: std::collections::HashMap<String, &'static str>,
    dialogue_picker: Option<String>,
    dialogue_gap: u32,
    dialogue_progress: Option<(Arc<dialogue::Progress>, usize)>,
    batch_cancel: Option<Arc<AtomicBool>>,
    batch_takes: Vec<batch::ResultItem>,
    batch_snapshot: Option<batch::Snapshot>,
    batch_archive: Option<(Arc<batch::ArchiveProgress>, usize)>,
    batch_captions: bool,
    batch_total: usize,
    engine: Engine,
    voice: &'static str,
    language: &'static str,
    speed: i32,
    store: Option<TakeStore>,
    model_install: Option<(Engine, Arc<models::Progress>)>,
    model_remove: bool,
    worker: Option<StudioWorker>,
    takes: Vec<Take>,
    history_query: Entity<InputState>,
    deleting: bool,
    selected: Option<Take>,
    playback: Option<Playback>,
    busy: bool,
    message: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl Studio {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(10)
                .placeholder("Nhập hoặc dán văn bản / Type or paste text…")
        });
        let batch_text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(10)
                .placeholder("[P1] Xin chào!\n[P2] Chào mừng đến với Vie.")
        });
        let dialogue_text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(10)
                .placeholder("[Linh]: Xin chào!\n[Nam]: Chào Linh.")
        });
        let subtitle_text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(10)
                .placeholder("1\n00:00:00,000 --> 00:00:02,000\nXin chào.")
        });
        let mut _subscriptions = [&text, &batch_text, &dialogue_text, &subtitle_text]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect::<Vec<_>>();
        let history_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Tìm bản thu / Search takes…"));
        _subscriptions.push(cx.subscribe_in(
            &history_query,
            window,
            |_, _, _: &InputEvent, _, cx| cx.notify(),
        ));
        let (store, mut message) = match TakeStore::open() {
            Ok(store) => (Some(store), None),
            Err(err) => (None, Some(err.to_string())),
        };
        let dictionary_raw = store
            .as_ref()
            .map(|store| dictionary::read_saved(store.root()))
            .transpose()
            .unwrap_or_else(|error| {
                message = Some(format!("{error:#}"));
                None
            })
            .unwrap_or_else(|| dictionary::HEADER.into());
        let dictionary_text = cx.new(|cx| TextareaState::new(window, cx).rows(10));
        dictionary_text.update(cx, |input, cx| input.set_value(dictionary_raw, window, cx));
        let takes = store
            .as_ref()
            .map(TakeStore::load)
            .transpose()
            .unwrap_or_else(|err| {
                message = Some(err.to_string());
                None
            })
            .unwrap_or_default();
        let worker = StudioWorker::start()
            .map_err(|err| message = Some(err.to_string()))
            .ok();
        let lecture = lecture_view::Editor::new(window, cx, store.as_ref().map(TakeStore::root));
        let compose = compose_view::Editor::new(window, cx, store.as_ref().map(TakeStore::root));
        let prefs = store
            .as_ref()
            .map(|store| Preferences::read(store.root()))
            .unwrap_or_default();
        appearance::apply(prefs.appearance, window, cx);
        _subscriptions.push(cx.observe_window_appearance(window, |s, window, cx| {
            if s.appearance == Appearance::System {
                appearance::apply(s.appearance, window, cx);
                cx.notify();
            }
        }));
        Self {
            page: Page::Studio,
            english: prefs.english,
            appearance: prefs.appearance,
            text,
            batch_text,
            dialogue_text,
            subtitle_text,
            document: None,
            document_page: 0,
            document_loading: false,
            lecture,
            compose,
            slide_video: None,
            dictionary_text,
            dictionary_saving: false,
            subtitle_progress: None,
            video_export: None,
            mp3_exporting: false,
            dialogue_voices: std::collections::HashMap::new(),
            dialogue_picker: None,
            dialogue_gap: 300,
            dialogue_progress: None,
            batch_cancel: None,
            batch_takes: Vec::new(),
            batch_snapshot: None,
            batch_archive: None,
            batch_captions: false,
            batch_total: 0,
            engine: prefs.engine,
            voice: prefs.voice(),
            language: prefs.language(),
            speed: prefs.speed(),
            store,
            model_install: None,
            model_remove: false,
            worker,
            takes,
            history_query,
            deleting: false,
            selected: None,
            playback: None,
            busy: false,
            message,
            _subscriptions,
        }
    }

    fn tr(&self, vi: &'static str, en: &'static str) -> &'static str {
        if self.english { en } else { vi }
    }

    fn set_engine(&mut self, engine: Engine, cx: &mut Context<Self>) {
        if self.engine != engine && !self.busy {
            self.engine = engine;
            self.dialogue_voices.clear();
            self.dialogue_picker = None;
            self.voice = engine.default_voice();
            self.language = engine.default_language();
            self.speed = 100;
            self.message = None;
            self.save_preferences();
            cx.notify();
        }
    }

    fn save_preferences(&mut self) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let prefs = Preferences {
            english: self.english,
            appearance: self.appearance,
            engine: self.engine,
            voice: self.voice.into(),
            language: self.language.into(),
            speed: self.speed,
        };
        if let Err(error) = prefs.write(store.root()) {
            self.message = Some(format!("{error:#}"));
        }
    }

    fn import_text(&mut self, batch: bool, window: &mut Window, cx: &mut Context<Self>) {
        let target = if batch {
            self.batch_text.clone()
        } else {
            self.text.clone()
        };
        let original = target.read(cx).value();
        let confirm = (batch && !original.trim().is_empty()).then(|| {
            window.prompt(
                PromptLevel::Info,
                self.tr(
                    "Thay văn bản hàng loạt hiện tại?",
                    "Replace the current batch script?",
                ),
                None,
                &[self.tr("Hủy", "Cancel"), self.tr("Mở TXT", "Open TXT")],
                cx,
            )
        });
        let prompt = self.tr("Mở văn bản TXT", "Open TXT script");
        cx.spawn_in(window, async move |this, cx| {
            if let Some(confirm) = confirm
                && confirm.await != Ok(1)
            {
                return;
            }
            let result = async {
                let picker = this.update_in(cx, |_, _, cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some(prompt.into()),
                    })
                })?;
                let Some(path) = picker.await??.and_then(|paths| paths.into_iter().next()) else {
                    return Ok::<_, anyhow::Error>(None);
                };
                let text = cx
                    .background_executor()
                    .spawn(async move { text_import::read(&path) })
                    .await?;
                Ok(Some(text))
            }
            .await;
            let _ = this.update_in(cx, |state, window, cx| {
                match result {
                    Ok(Some(text)) if target.read(cx).value() == original => {
                        target.update(cx, |input, cx| input.set_value(text, window, cx));
                        state.message = None;
                    }
                    Ok(Some(_)) => {
                        state.message = Some(
                            state
                                .tr(
                                    "Văn bản đã thay đổi. Hãy chọn lại tệp để nhập.",
                                    "The script changed. Choose the file again to replace it.",
                                )
                                .into(),
                        )
                    }
                    Ok(None) => return,
                    Err(error) => state.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn generate(&mut self, cx: &mut Context<Self>) {
        let value = self.text.read(cx).value();
        self.generate_text(&value, cx);
    }

    fn generate_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = text.trim();
        if self.busy || text.is_empty() || self.store.is_none() {
            return;
        }
        let request = Request {
            engine: self.engine,
            voice: self.voice.into(),
            language: Some(self.language.into()),
            speed: self.speed as f32 / 100.0,
            text: text.to_owned(),
        };
        let receiver = self
            .worker
            .as_ref()
            .ok_or_else(|| anyhow!("No synthesis worker"))
            .and_then(|worker| worker.render(request));
        let receiver = match receiver {
            Ok(receiver) => receiver,
            Err(err) => {
                self.message = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = receiver
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|result| result);
            let _ = this.update(cx, |state, cx| {
                state.busy = false;
                match outcome {
                    Ok(take) => {
                        state.playback = None;
                        state.selected = Some(take.clone());
                        state.takes.insert(0, take);
                        state.message = Some(state.tr("Đã lưu bản thu.", "Take saved.").into());
                    }
                    Err(err) => state.message = Some(format!("{err:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn batch_snapshot(&self, cx: &App) -> batch::Snapshot {
        batch::Snapshot {
            text: self.batch_text.read(cx).value().into(),
            engine: self.engine,
            voice: self.voice,
            language: self.language,
            speed: self.speed,
            captions: self.batch_captions,
        }
    }

    fn run_batch(&mut self, cx: &mut Context<Self>) {
        let Some(worker) = self.worker.clone() else {
            return;
        };
        if self.busy || self.store.is_none() {
            return;
        }
        let snapshot = self.batch_snapshot(cx);
        let script = batch::parse(&snapshot.text);
        if script.items.is_empty() || script.items.len() > 100 {
            return;
        }
        let (engine, voice, language, speed, captions) = (
            snapshot.engine,
            snapshot.voice,
            snapshot.language,
            snapshot.speed as f32 / 100.0,
            snapshot.captions,
        );
        self.batch_total = script.items.len();
        if self.batch_snapshot.as_ref() != Some(&snapshot) {
            self.batch_takes.clear();
            self.batch_snapshot = Some(snapshot);
        }
        let completed: std::collections::HashSet<_> =
            self.batch_takes.iter().map(|item| item.index).collect();
        if completed.len() == self.batch_total {
            return;
        }
        self.busy = true;
        self.message = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.batch_cancel = Some(cancel.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut error_count = 0;
            let mut last_error = None;
            for (index, item) in script.items.into_iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                if completed.contains(&index) {
                    continue;
                }
                let request = Request {
                    engine,
                    voice: voice.into(),
                    language: Some(language.into()),
                    speed,
                    text: item.text,
                };
                let outcome = match if captions {
                    worker.captioned(request)
                } else {
                    worker.render(request)
                } {
                    Ok(receiver) => receiver
                        .await
                        .map_err(|_| anyhow!("The synthesis worker stopped"))
                        .and_then(|r| r),
                    Err(error) => Err(error),
                };
                match outcome {
                    Ok(take) => {
                        if this
                            .update(cx, |state, cx| {
                                state.batch_takes.push(batch::ResultItem {
                                    index,
                                    label: item.label,
                                    take: take.clone(),
                                });
                                state.batch_takes.sort_unstable_by_key(|item| item.index);
                                state.takes.insert(0, take);
                                cx.notify();
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    Err(cause) => {
                        error_count += 1;
                        last_error = Some(format!("{}: {cause:#}", item.label));
                    }
                }
            }
            let _ = this.update(cx, |state, cx| {
                state.busy = false;
                state.batch_cancel = None;
                state.message = Some(if let Some(error) = last_error {
                    format!(
                        "{}: {error_count}. {error}",
                        state.tr("Đoạn lỗi", "Failed items")
                    )
                } else if cancel.load(Ordering::Relaxed) {
                    state
                        .tr(
                            "Đã dừng. Các bản đã tạo được giữ lại.",
                            "Stopped. Completed takes were kept.",
                        )
                        .into()
                } else {
                    state.tr("Đã tạo xong.", "Batch complete.").into()
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn export_batch(&mut self, format: batch::ArchiveAudio, cx: &mut Context<Self>) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        if self.batch_takes.is_empty()
            || self.batch_cancel.is_some()
            || self.batch_archive.is_some()
            || self.deleting
        {
            return;
        }
        let files: Vec<_> = self
            .batch_takes
            .iter()
            .map(|item| batch::ExportItem {
                index: item.index,
                label: item.label.clone(),
                wav: store.wav(&item.take),
                srt: item
                    .take
                    .has_subtitles
                    .then(|| store.subtitle_file(&item.take)),
            })
            .collect();
        let directory = dirs::download_dir().unwrap_or_else(|| store.root().to_owned());
        let filename = if format == batch::ArchiveAudio::Mp3 {
            "vie-batch-mp3.zip"
        } else {
            "vie-batch-wav.zip"
        };
        let picker = cx.prompt_for_new_path(&directory, Some(filename));
        let progress = Arc::new(batch::ArchiveProgress::default());
        let watch = progress.clone();
        self.batch_archive = Some((watch.clone(), files.len()));
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok::<_, anyhow::Error>(false);
                };
                let path = if path.extension().is_none() {
                    path.with_extension("zip")
                } else {
                    path
                };
                cx.background_executor()
                    .spawn(async move { batch::export(&path, &files, format, &progress) })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |state, cx| {
                state.batch_archive = None;
                match result {
                    Ok(true) => {
                        state.message = Some(state.tr("Đã xuất ZIP.", "ZIP exported.").into())
                    }
                    Ok(false) => {}
                    Err(err) => state.message = Some(format!("{err:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if !this
                    .update(cx, |s, cx| {
                        let running = s
                            .batch_archive
                            .as_ref()
                            .is_some_and(|(p, _)| Arc::ptr_eq(p, &watch));
                        if running {
                            cx.notify();
                        }
                        running
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn batch_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let value = self.batch_text.read(cx).value();
        let parsed = batch::parse(&value);
        let count = parsed.items.len();
        let same = self.batch_snapshot.as_ref().is_some_and(|p| {
            p.text == value.as_str()
                && p.engine == self.engine
                && p.voice == self.voice
                && p.language == self.language
                && p.speed == self.speed
                && p.captions == self.batch_captions
        });
        let completed = same && self.batch_total > 0 && self.batch_takes.len() == self.batch_total;
        let resumable = same && !self.batch_takes.is_empty() && !completed;
        let can_export = !self.batch_takes.is_empty()
            && self.batch_cancel.is_none()
            && self.batch_archive.is_none()
            && !self.deleting;
        let mut content = v_flex().gap_4()
            .child(div().text_2xl().font_semibold().child(self.tr("Tạo hàng loạt", "Batch Studio")))
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Dùng [P1], [P2] ở đầu dòng để tách bản thu. Dùng giọng đã chọn ở Phòng thu.",
                "Put [P1], [P2] at the start of a line to split takes. Uses the voice selected in Studio.")))
            .child(h_flex().gap_3().flex_wrap()
                .child(Button::new("batch-import").outline().label(self.tr("Mở TXT…", "Open TXT…"))
                    .disabled(self.busy).on_click(cx.listener(|s, _, window, cx| s.import_text(true, window, cx))))
                .child(Checkbox::new("batch-captions").label(self.tr("Kèm phụ đề SRT", "Include SRT captions"))
                    .checked(self.batch_captions).disabled(self.busy)
                    .on_change(cx.listener(|s, enabled, _, cx| { s.batch_captions = *enabled; cx.notify(); }))))
            .child(Textarea::new(&self.batch_text).h(px(225.)))
            .child(div().text_sm().text_color(muted).child(format!(
                "{}: {count} / 100 · {}: {}", self.tr("Đoạn", "Items"),
                self.tr("Bỏ qua mốc trống", "Empty markers"), parsed.empty_markers)))
            .child(h_flex().gap_3().flex_wrap()
                .child(Button::new("run-batch").primary()
                    .label(if resumable { self.tr("Tiếp tục / thử lại", "Resume / retry") } else { self.tr("Tạo hàng loạt", "Generate batch") })
                    .disabled(count == 0 || count > 100 || completed || self.busy || self.worker.is_none() || self.store.is_none())
                    .on_click(cx.listener(|s, _, _, cx| s.run_batch(cx))))
                .child(Button::new("cancel-batch").outline().label(self.tr("Dừng sau đoạn này", "Stop after this item"))
                    .disabled(self.batch_cancel.as_ref().is_none_or(|c| c.load(Ordering::Relaxed)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(cancel) = &s.batch_cancel { cancel.store(true, Ordering::Relaxed); }
                        cx.notify();
                    })))
                .child(Button::new("export-batch-wav").outline().label(self.tr("ZIP WAV", "WAV ZIP"))
                    .disabled(!can_export)
                    .on_click(cx.listener(|s, _, _, cx| s.export_batch(batch::ArchiveAudio::Wav, cx))))
                .child(Button::new("export-batch-mp3").outline().label(self.tr("ZIP MP3", "MP3 ZIP"))
                    .disabled(!can_export)
                    .on_click(cx.listener(|s, _, _, cx| s.export_batch(batch::ArchiveAudio::Mp3, cx))))
                .child(Button::new("reset-batch").ghost().label(self.tr("Xóa kết quả khỏi danh sách", "Clear result list"))
                    .disabled(self.busy || self.batch_snapshot.is_none())
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.batch_snapshot = None; s.batch_takes.clear(); s.batch_total = 0; s.message = None; cx.notify();
                    }))));
        if let Some((progress, total)) = &self.batch_archive {
            content = content.child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(div().text_sm().child(format!(
                        "{}: {} / {}",
                        self.tr("Đang ghi ZIP", "Writing ZIP"),
                        progress.complete.load(Ordering::Relaxed),
                        total
                    )))
                    .child(
                        Button::new("cancel-archive")
                            .outline()
                            .label(self.tr("Hủy xuất ZIP", "Cancel ZIP"))
                            .disabled(progress.cancelled.load(Ordering::Relaxed))
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some((p, _)) = &s.batch_archive {
                                    p.cancelled.store(true, Ordering::Relaxed);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        if self.batch_total > 0 {
            content = content.child(div().text_sm().child(format!(
                "{}: {} / {}",
                if same {
                    self.tr("Đã lưu", "Saved")
                } else {
                    self.tr("Lần chạy trước", "Previous run")
                },
                self.batch_takes.len(),
                self.batch_total
            )));
        }
        for item in &self.batch_takes {
            let (index, label, take) = (item.index, &item.label, &item.take);
            let selected = take.clone();
            content = content.child(
                h_flex()
                    .gap_3()
                    .child(div().child(format!("{label} · {:.1} s", take.duration)))
                    .child(
                        Button::new(("batch-take", index))
                            .outline()
                            .label(self.tr("Chọn", "Select"))
                            .on_click(
                                cx.listener(move |s, _, _, cx| s.select(selected.clone(), cx)),
                            ),
                    ),
            );
        }
        content
    }

    fn select(&mut self, take: Take, cx: &mut Context<Self>) {
        self.playback = None;
        self.selected = Some(take);
        self.message = None;
        cx.notify();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        if let Some(playback) = self.playback.as_ref().filter(|p| !p.sink.empty()) {
            if playback.sink.is_paused() {
                playback.sink.play();
            } else {
                playback.sink.pause();
            }
            cx.notify();
            return;
        }
        let (Some(store), Some(take)) = (&self.store, &self.selected) else {
            return;
        };
        self.playback = None;
        match Playback::open(store.wav(take)) {
            Ok(playback) => {
                self.playback = Some(playback);
                self.message = None;
                self.watch_playback(cx);
            }
            Err(err) => self.message = Some(format!("{err:#}")),
        }
        cx.notify();
    }

    fn watch_playback(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(400))
                    .await;
                let done = this.update(cx, |state, cx| {
                    let done = state.playback.as_ref().is_none_or(|p| p.sink.empty());
                    if done {
                        cx.notify();
                    }
                    done
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    fn export(&mut self, subtitle: bool, cx: &mut Context<Self>) {
        let (Some(store), Some(take)) = (&self.store, &self.selected) else {
            return;
        };
        let source = if subtitle {
            store.subtitle_file(take)
        } else {
            store.wav(take)
        };
        let (name, extension) = if subtitle {
            ("vie-take.srt", "srt")
        } else {
            ("vie-take.wav", "wav")
        };
        let directory = dirs::download_dir().unwrap_or_else(|| store.root().to_owned());
        let picker = cx.prompt_for_new_path(&directory, Some(name));
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok::<_, anyhow::Error>(false);
                };
                let path = if path.extension().is_none() {
                    path.with_extension(extension)
                } else {
                    path
                };
                if path == source
                    || path
                        .canonicalize()
                        .ok()
                        .zip(source.canonicalize().ok())
                        .is_some_and(|(a, b)| a == b)
                {
                    return Ok(false);
                }
                cx.background_executor()
                    .spawn(async move {
                        let parent = path
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .unwrap_or_else(|| std::path::Path::new("."));
                        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
                        std::io::copy(&mut File::open(source)?, &mut tmp)?;
                        tmp.persist(path).map_err(|err| err.error)?;
                        Ok::<_, std::io::Error>(())
                    })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |state, cx| {
                match result {
                    Ok(true) => {
                        state.message = Some(if subtitle {
                            state.tr("Đã xuất SRT.", "SRT exported.").into()
                        } else {
                            state.tr("Đã xuất WAV.", "WAV exported.").into()
                        })
                    }
                    Ok(false) => return,
                    Err(err) => state.message = Some(format!("{err:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn studio(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let card = cx.theme().background;
        let text_value = self.text.read(cx).value();
        let char_count = text_value.chars().count();
        let speed_label = format!("{:.2}×", self.speed as f32 / 100.0);
        let speed_enabled = self.engine.supports_speed() && !self.busy;
        let mut voices = h_flex().flex_wrap().gap_2();
        for (index, voice) in self.engine.voices().iter().enumerate() {
            let id = voice.id;
            let button = Button::new(("voice", index))
                .label(voice.label)
                .disabled(self.busy)
                .on_click(cx.listener(move |state, _, _, cx| {
                    state.voice = id;
                    state.save_preferences();
                    cx.notify();
                }));
            voices = voices.child(if id == self.voice {
                button.primary()
            } else {
                button.outline()
            });
        }
        let mut languages = h_flex().flex_wrap().gap_2();
        for (index, language) in self.engine.languages().iter().enumerate() {
            let code = language.code;
            let button = Button::new(("lang", index))
                .label(language.label)
                .disabled(self.busy)
                .on_click(cx.listener(move |state, _, _, cx| {
                    state.language = code;
                    state.save_preferences();
                    cx.notify();
                }));
            languages = languages.child(if code == self.language {
                button.primary()
            } else {
                button.outline()
            });
        }
        v_flex()
            .gap_5()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_2xl()
                            .font_semibold()
                            .child(self.tr("Tạo giọng nói", "Create speech")),
                    )
                    .child(div().text_sm().text_color(muted).child(self.tr(
                        "Chuyển văn bản thành giọng nói ngay trên máy.",
                        "Turn text into speech on this computer.",
                    ))),
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .bg(card)
                    .border_1()
                    .border_color(border)
                    .rounded_lg()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_2()
                            .child(div().font_semibold().child(self.tr("Văn bản", "Script")))
                            .child(
                                Button::new("import-text")
                                    .outline()
                                    .label(self.tr("Thay bằng TXT…", "Replace with TXT…"))
                                    .on_click(cx.listener(|s, _, window, cx| {
                                        s.import_text(false, window, cx)
                                    })),
                            )
                            .child(div().text_xs().text_color(muted).child(format!(
                                "{} {char_count}",
                                self.tr("Ký tự:", "Characters:")
                            ))),
                    )
                    .child(Textarea::new(&self.text).h(px(230.))),
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .bg(card)
                    .border_1()
                    .border_color(border)
                    .rounded_lg()
                    .child(div().font_semibold().child(self.tr("Giọng đọc", "Voice")))
                    .child(voices)
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(self.tr("Ngôn ngữ", "Language")),
                    )
                    .child(languages)
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(self.tr("Tốc độ", "Speed")),
                            )
                            .child(
                                Button::new("slower")
                                    .outline()
                                    .label("−")
                                    .disabled(!speed_enabled || self.speed <= 75)
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.speed = (s.speed - 5).max(75);
                                        s.save_preferences();
                                        cx.notify();
                                    })),
                            )
                            .child(div().child(speed_label))
                            .child(
                                Button::new("faster")
                                    .outline()
                                    .label("+")
                                    .disabled(!speed_enabled || self.speed >= 150)
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.speed = (s.speed + 5).min(150);
                                        s.save_preferences();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }
}

impl Render for Studio {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let background = cx.theme().background;
        let foreground = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let sidebar = cx.theme().muted;
        let mut navigation = v_flex().gap_2();
        for (index, (page, name)) in [
            (Page::Studio, self.tr("Phòng thu", "Studio")),
            (Page::Batch, self.tr("Hàng loạt", "Batch")),
            (Page::Dialogue, self.tr("Hội thoại", "Dialogue")),
            (Page::Subtitles, self.tr("Phụ đề", "Subtitles")),
            (Page::Documents, self.tr("Tài liệu", "Documents")),
            (Page::Lecture, self.tr("Bài giảng", "Lecture")),
            (Page::Compose, self.tr("Dựng video", "Compose")),
            (Page::Dictionary, self.tr("Từ điển", "Dictionary")),
            (Page::History, self.tr("Lịch sử", "History")),
            (Page::Setup, self.tr("Thiết lập", "Setup")),
        ]
        .into_iter()
        .enumerate()
        {
            let button = Button::new(("page", index))
                .label(name)
                .on_click(cx.listener(move |state, _, _, cx| {
                    state.page = page;
                    cx.notify();
                }));
            navigation = navigation.child(if self.page == page {
                button.primary()
            } else {
                button.ghost()
            });
        }
        let mut models = v_flex().gap_2().child(
            div()
                .text_xs()
                .text_color(muted)
                .child(self.tr("BỘ MÁY", "ENGINE")),
        );
        for (i, &engine) in Engine::ALL.iter().enumerate() {
            let button = Button::new(("engine", i))
                .label(engine.label())
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, _, cx| this.set_engine(engine, cx)));
            models = models.child(if self.engine == engine {
                button.primary()
            } else {
                button.outline()
            });
        }
        let (play_label, detail) = {
            let p = self.playback.as_ref();
            let playing = p.is_some_and(|p| !p.sink.empty() && !p.sink.is_paused());
            let label = if playing {
                self.tr("Tạm dừng", "Pause")
            } else {
                self.tr("Phát", "Play")
            };
            let detail = self
                .selected
                .as_ref()
                .map(|take| format!("{} · {:.1} s", take.engine, take.duration))
                .unwrap_or_else(|| self.tr("Chưa chọn bản thu", "No take selected").into());
            (label, detail)
        };
        let body = match self.page {
            Page::Studio => self.studio(cx).into_any_element(),
            Page::Batch => self.batch_page(cx).into_any_element(),
            Page::Dialogue => self.dialogue_page(cx).into_any_element(),
            Page::Subtitles => self.subtitle_page(cx).into_any_element(),
            Page::Documents => self.document_page(cx).into_any_element(),
            Page::Lecture => self.lecture_page(cx).into_any_element(),
            Page::Compose => self.compose_page(cx).into_any_element(),
            Page::Dictionary => self.dictionary_page(cx).into_any_element(),
            Page::History => self.history(cx).into_any_element(),
            Page::Setup => self.setup(cx).into_any_element(),
        };
        let generate = if self.page == Page::Studio {
            let disabled = self.busy
                || self.text.read(cx).value().trim().is_empty()
                || self.worker.is_none()
                || self.store.is_none();
            Some(
                Button::new("generate")
                    .primary()
                    .label(if self.busy {
                        self.tr("Đang tạo…", "Generating…")
                    } else {
                        self.tr("Tạo giọng nói", "Generate speech")
                    })
                    .disabled(disabled)
                    .on_click(cx.listener(|s, _, _, cx| s.generate(cx))),
            )
        } else {
            None
        };
        let (appearance_icon, appearance_label) = match self.appearance {
            Appearance::System => (
                gpui_kit::assets::IconName::Monitor,
                self.tr("Hệ thống", "System"),
            ),
            Appearance::Light => (gpui_kit::assets::IconName::Sun, self.tr("Sáng", "Light")),
            Appearance::Dark => (gpui_kit::assets::IconName::Moon, self.tr("Tối", "Dark")),
        };
        let theme_button = Button::new("toggle-appearance")
            .outline()
            .icon(appearance_icon)
            .label(appearance_label)
            .tooltip(self.tr(
                "Đổi giao diện: Hệ thống, Sáng, Tối",
                "Cycle appearance: System, Light, Dark",
            ))
            .on_click(cx.listener(|s, _, window, cx| {
                s.appearance = s.appearance.next();
                appearance::apply(s.appearance, window, cx);
                s.save_preferences();
                cx.notify();
            }));
        let can_play = self.selected.is_some() && self.store.is_some();
        let export_subtitle = self.selected.as_ref().filter(|t| t.has_subtitles).map(|_| {
            Button::new("export-srt")
                .outline()
                .label(self.tr("Xuất SRT", "Export SRT"))
                .on_click(cx.listener(|s, _, _, cx| s.export(true, cx)))
        });
        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(
                h_flex()
                    .px_5()
                    .py_3()
                    .justify_between()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_3()
                            .child(div().text_lg().font_semibold().child("Vie Studio"))
                            .child(
                                div().text_xs().text_color(muted).child(
                                    self.tr("GIỌNG ĐỌC NGOẠI TUYẾN", "OFFLINE VOICE STUDIO"),
                                ),
                            ),
                    )
                    .child(
                        h_flex().gap_2().child(theme_button).child(
                            Button::new("toggle-language")
                                .outline()
                                .label(if self.english { "VI" } else { "EN" })
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.english = !s.english;
                                    s.save_preferences();
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(
                        v_flex()
                            .id("sidebar")
                            .w(px(186.))
                            .overflow_y_scroll()
                            .h_full()
                            .flex_shrink_0()
                            .gap_6()
                            .p_4()
                            .bg(sidebar)
                            .border_r_1()
                            .border_color(border)
                            .child(navigation)
                            .child(models),
                    )
                    .child(
                        div()
                            .id("workspace")
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .overflow_y_scroll()
                            .p_6()
                            .child(body),
                    ),
            )
            .child(
                v_flex()
                    .px_5()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_3()
                            .child(
                                Button::new("play")
                                    .outline()
                                    .label(play_label)
                                    .disabled(!can_play)
                                    .on_click(cx.listener(|s, _, _, cx| s.play(cx))),
                            )
                            .child(div().flex_1().text_sm().text_color(muted).child(detail))
                            .child(
                                Button::new("export")
                                    .outline()
                                    .label(self.tr("Xuất WAV", "Export WAV"))
                                    .disabled(!can_play)
                                    .on_click(cx.listener(|s, _, _, cx| s.export(false, cx))),
                            )
                            .child(self.export_mp3_button(cx))
                            .children(export_subtitle)
                            .children(generate),
                    )
                    .children(
                        self.message
                            .clone()
                            .map(|message| div().text_sm().text_color(muted).child(message)),
                    ),
            )
    }
}

fn run_smoke(engine: Engine, output: &std::path::Path) -> Result<()> {
    use std::io::Write as _;
    anyhow::ensure!(
        output
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav")),
        "Choose a .wav output filename."
    );
    anyhow::ensure!(
        output
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        "Choose a new WAV filename; existing files are not replaced."
    );
    let take = backend::Backend::from_env()?.synthesize(engine.smoke_request())?;
    let directory = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(&take.wav)?;
    file.persist_noclobber(output)?;
    println!(
        "{} generated {:.2} s of mono PCM at {} Hz",
        engine.label(),
        take.duration_seconds,
        take.sample_rate
    );
    Ok(())
}

#[derive(Clone)]
enum StartupProject {
    Document(PathBuf),
    Compose(compose::Project),
}

fn main() -> Result<()> {
    runtime_privacy::before_runtime()?;
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let open = match arguments.as_slice() {
        [flag, output] if flag == "--smoke" => return run_smoke(Engine::Kokoro, output.as_ref()),
        [flag, model, output] if flag == "--smoke" => {
            let engine = Engine::ALL
                .into_iter()
                .find(|engine| model == engine.model_id())
                .ok_or_else(|| anyhow!("Choose vieneu-turbo, kokoro, or supertonic-3."))?;
            return run_smoke(engine, output.as_ref());
        }
        [flag, path] if flag == "--open" => Some(StartupProject::Document(PathBuf::from(path))),
        [flag, path] if flag == "--open-compose" => Some(StartupProject::Compose(
            compose_project::open(path.as_ref())?,
        )),
        [] => None,
        _ => anyhow::bail!(
            "Usage: vie-desktop [--open DOCUMENT | --open-compose PROJECT.json | --smoke [MODEL] OUTPUT.wav]"
        ),
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.activate(true);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(980.), px(760.)), cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Vie Studio".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(580.), px(420.))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    let mut studio = Studio::new(window, cx);
                    if let Some(path) = open.clone() {
                        match path {
                            StartupProject::Document(path) => {
                                studio.page = Page::Documents;
                                studio.open_document(Some(path), cx);
                            }
                            StartupProject::Compose(project) => {
                                studio.set_compose_project(project, window, cx)
                            }
                        }
                    }
                    studio
                })
            })
            .expect("Could not open Vie Studio");
        });
    Ok(())
}
