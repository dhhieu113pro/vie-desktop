#![cfg_attr(windows, windows_subsystem = "windows")]

const APP_NAME: &str = "Vie Voices";

mod about_view;
mod ai_providers;
mod ai_providers_view;
mod appearance;
mod audio_export;
mod audio_export_view;
mod audition;
mod backend;
mod batch;
mod clone_audio;
mod clone_view;
mod compose;
mod compose_project;
mod compose_view;
mod custom_voices;
mod dialogue;
mod dialogue_view;
mod diarize;
mod dictionary;
mod dictionary_view;
mod documents;
mod documents_view;
mod dub_library;
mod dub_player;
mod dub_translation;
mod dubbing;
mod dubbing_view;
mod generation;
mod gpu_speech;
mod history_view;
mod lecture;
mod lecture_view;
mod live_audio;
mod media;
mod models;
mod models_view;
mod ocr;
mod preferences;
mod runtime_privacy;
mod script_editor;
mod speakers;
mod speech;
mod studio;
mod studio_layout;
mod subtitles;
mod subtitles_view;
mod text_import;
mod transport;
#[cfg(all(test, target_os = "linux", feature = "ui-smoke"))]
mod ui_smoke;
#[cfg(all(test, target_os = "linux", feature = "ui-smoke"))]
mod user_journey;
mod voice_catalog;
mod voice_match;
mod workspace;

use std::{
    fs::File,
    io::Cursor,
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
    prelude::FluentBuilder,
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
    About,
    Clone,
    AiProviders,
}

struct Playback {
    sink: Sink,
    duration: f64,
    preview: Arc<[f32]>,
    /// Fed while generating: unknown length and no seeking.
    live: bool,
    _stream: OutputStream,
}

impl Playback {
    fn open(path: PathBuf) -> Result<Self> {
        Self::with_source_from_file(path, false)
    }
    fn with_source_from_file(path: PathBuf, paused: bool) -> Result<Self> {
        Self::with_source(Decoder::try_from(File::open(path)?)?, paused)
    }

    fn from_wav(wav: Vec<u8>) -> Result<Self> {
        let preview = transport::envelope(Cursor::new(&wav)).unwrap_or_default();
        let mut p = Self::with_source(Self::decode_wav(wav)?, true)?;
        p.preview = preview;
        Ok(p)
    }

    fn decode_wav(wav: Vec<u8>) -> Result<Decoder<Cursor<Vec<u8>>>> {
        Ok(Decoder::try_from(Cursor::new(wav))?)
    }

    fn with_source(source: impl rodio::Source + Send + 'static, paused: bool) -> Result<Self> {
        let stream = OutputStreamBuilder::open_default_stream()?;
        let sink = Sink::connect_new(stream.mixer());
        if paused {
            sink.pause();
        }
        let duration = source.total_duration().unwrap_or_default().as_secs_f64();
        sink.append(source);
        Ok(Self {
            sink,
            duration,
            preview: Arc::default(),
            live: false,
            _stream: stream,
        })
    }
}

struct Studio {
    page: Page,
    english: bool,
    appearance: Appearance,
    synthesis_auto: bool,
    whisper_cpu: bool,
    speakers_cpu: bool,
    cuda_checking: bool,
    cuda_error: Option<String>,
    text: Entity<TextareaState>,
    batch_text: Entity<TextareaState>,
    dialogue_text: Entity<TextareaState>,
    subtitle_text: Entity<TextareaState>,
    subtitle_cue_text: Entity<TextareaState>,
    subtitle_cue_draft: Option<subtitles_view::CueDraft>,
    subtitle_show_source: bool,
    dub_original_transcript: Option<String>,
    dub_caption_language: Option<String>,
    dub_reviewed_text: Option<SharedString>,
    dub_translation_progress: Option<(Arc<dialogue::Progress>, usize, std::time::Instant)>,
    dub_translation_uses_api: bool,
    ai_profiles: ai_providers::Profiles,
    ai_provider_editor: ai_providers_view::ProviderEditor,
    dub_inspector: subtitles_view::DubInspector,
    dub_timeline_list: bool,
    dub_timeline_fit: bool,
    dub_filmstrip_scroll: ScrollHandle,
    dub_playhead_drag: Option<subtitles_view::PlayheadDrag>,
    dub_cue_list_scroll: ScrollHandle,
    document: Option<documents::Imported>,
    document_page: usize,
    document_loading: bool,
    document_editor: Entity<TextareaState>,
    document_editing: bool,
    document_saving: bool,
    document_run: Option<documents_view::ReadingRun>,
    lecture: lecture_view::Editor,
    compose: compose_view::Editor,
    slide_video: Option<(Page, Arc<compose::Progress>, usize)>,
    dictionary_text: Entity<TextareaState>,
    dictionary_saving: bool,
    dictionary_csv: bool,
    dictionary_word: Entity<InputState>,
    dictionary_reading: Entity<InputState>,
    dictionary_match_case: bool,
    dictionary_editing: Option<usize>,
    subtitle_progress: Option<(Arc<dialogue::Progress>, usize)>,
    video_export: Option<Arc<AtomicBool>>,
    dub_source: Option<PathBuf>,
    dub_link: Entity<InputState>,
    dub_douyin_cookies: Option<PathBuf>,
    dub_download: Option<Arc<dubbing::DownloadProgress>>,
    speakers: speakers::Cast,
    dub_transcribe: Option<Arc<speech::Progress>>,
    library: dub_library::Library,
    dub_preview: Option<Result<dubbing::Preview, String>>,
    dub_preview_cancel: Option<Arc<AtomicBool>>,
    dub_player: dub_player::Player,
    dub_choosing: bool,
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
    selected_clone: Option<String>,
    custom_voices: Vec<custom_voices::Voice>,
    clone_source: Option<PathBuf>,
    clone_ui: clone_audio::Editor,
    clone_name: Entity<InputState>,
    clone_choosing: bool,
    clone_enrolling: bool,
    clone_consent: bool,
    clone_denoise: bool,
    voice_query: Entity<InputState>,
    voice_filter: voice_catalog::VoiceFilter,
    inline_voice_page: Option<Page>,
    language_picker_open: bool,
    engine_picker_open: bool,
    language: &'static str,
    speed: i32,
    store: Option<TakeStore>,
    model_install: Option<(Engine, Arc<models::Progress>)>,
    model_remove: bool,
    worker: Option<StudioWorker>,
    takes: Vec<Take>,
    history_query: Entity<InputState>,
    history_cues: ScrollHandle,
    document_scroll: ScrollHandle,
    deleting: bool,
    selected: Option<Take>,
    playback: Option<Playback>,
    transport: transport::Transport,
    generation: Option<generation::Generation>,
    audition: audition::Audition,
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
        let document_editor = cx.new(|cx| TextareaState::new(window, cx).rows(10));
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
        let subtitle_cue_text = cx.new(|cx| TextareaState::new(window, cx).rows(5));
        let dub_link = cx.new(|cx| InputState::new(window, cx).placeholder("https://…"));
        let ai_provider_editor = ai_providers_view::ProviderEditor::new(window, cx);
        let mut _subscriptions = [&text, &batch_text, &dialogue_text]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect::<Vec<_>>();
        _subscriptions.push(cx.subscribe_in(
            &subtitle_text,
            window,
            |state, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    if state.dub_reviewed_text.as_ref() != Some(&input.read(cx).value()) {
                        state.dub_reviewed_text = None;
                    }
                    cx.notify();
                }
            },
        ));
        let dub_player = dub_player::Player::new(cx);
        _subscriptions.push(cx.subscribe_in(
            &dub_player.seek,
            window,
            |state, _, event: &gpui_kit::component::slider::SliderEvent, window, cx| {
                state.dub_slider_changed(event, window, cx);
            },
        ));
        let voice_query =
            cx.new(|cx| InputState::new(window, cx).placeholder("Tìm giọng / Find a voice…"));
        _subscriptions.push(cx.subscribe_in(
            &voice_query,
            window,
            |_, _, _: &InputEvent, _, cx| cx.notify(),
        ));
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
        let ai_profiles = store
            .as_ref()
            .map(|store| ai_providers::Profiles::read(store.root()))
            .transpose()
            .unwrap_or_else(|error| {
                message = Some(format!("Could not read AI providers: {error:#}"));
                None
            })
            .unwrap_or_default();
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
        _subscriptions.push(cx.subscribe_in(
            &dictionary_text,
            window,
            |_, _, _: &InputEvent, _, cx| cx.notify(),
        ));
        let dictionary_word = cx.new(|cx| InputState::new(window, cx).placeholder("Từ gốc / Word"));
        let dictionary_reading =
            cx.new(|cx| InputState::new(window, cx).placeholder("Cách đọc / Reading"));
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
        let custom_voices = store
            .as_ref()
            .and_then(|store| custom_voices::list(store.root()).ok())
            .unwrap_or_default();
        let selected_clone = (prefs.engine == Engine::Turbo
            && custom_voices.iter().any(|voice| voice.id == prefs.voice))
        .then(|| prefs.voice.clone());
        let clone_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Tên giọng / Voice name"));
        _subscriptions.push(
            cx.subscribe_in(&clone_name, window, |_, _, _: &InputEvent, _, cx| {
                cx.notify()
            }),
        );
        appearance::apply(prefs.appearance, window, cx);
        _subscriptions.push(cx.observe_window_appearance(window, |s, window, cx| {
            if s.appearance == Appearance::System {
                appearance::apply(s.appearance, window, cx);
                cx.notify();
            }
        }));
        let library = dub_library::Library::new(window, cx);
        _subscriptions.push(cx.subscribe_in(
            &library.query,
            window,
            |_, _, _: &InputEvent, _, cx| cx.notify(),
        ));
        _subscriptions.push(cx.on_release(|s, cx| {
            s.save_video(cx);
        }));
        let mut studio = Self {
            page: Page::Studio,
            english: prefs.english,
            appearance: prefs.appearance,
            synthesis_auto: false,
            whisper_cpu: prefs.whisper_cpu,
            speakers_cpu: prefs.speakers_cpu,
            cuda_checking: false,
            cuda_error: None,
            text,
            batch_text,
            dialogue_text,
            subtitle_text,
            subtitle_cue_text,
            subtitle_cue_draft: None,
            subtitle_show_source: false,
            dub_original_transcript: None,
            dub_caption_language: None,
            dub_reviewed_text: None,
            dub_translation_progress: None,
            dub_translation_uses_api: ai_profiles.has_selection(),
            ai_profiles,
            ai_provider_editor,
            dub_inspector: subtitles_view::DubInspector::Video,
            dub_timeline_list: false,
            dub_timeline_fit: false,
            dub_filmstrip_scroll: ScrollHandle::new(),
            dub_playhead_drag: None,
            dub_cue_list_scroll: ScrollHandle::new(),
            document: None,
            document_page: 0,
            document_loading: false,
            document_editor,
            document_editing: false,
            document_saving: false,
            document_run: None,
            lecture,
            compose,
            slide_video: None,
            dictionary_text,
            dictionary_saving: false,
            dictionary_csv: false,
            dictionary_word,
            dictionary_reading,
            dictionary_match_case: true,
            dictionary_editing: None,
            subtitle_progress: None,
            video_export: None,
            dub_source: None,
            dub_link,
            dub_douyin_cookies: None,
            dub_download: None,
            speakers: Default::default(),
            dub_transcribe: None,
            library,
            dub_preview: None,
            dub_preview_cancel: None,
            dub_player,
            dub_choosing: false,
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
            voice: voice_catalog::voice_for_language(prefs.engine, prefs.voice(), prefs.language()),
            selected_clone,
            custom_voices,
            clone_source: None,
            clone_ui: clone_audio::Editor::new(window, prefs.english, cx),
            clone_name,
            clone_choosing: false,
            clone_enrolling: false,
            clone_consent: false,
            clone_denoise: true,
            voice_query,
            voice_filter: voice_catalog::VoiceFilter::All,
            inline_voice_page: None,
            language_picker_open: false,
            engine_picker_open: false,
            language: prefs.language(),
            speed: prefs.speed(),
            store,
            model_install: None,
            model_remove: false,
            worker,
            takes,
            history_query,
            history_cues: ScrollHandle::new(),
            document_scroll: ScrollHandle::new(),
            deleting: false,
            selected: None,
            playback: None,
            transport: transport::Transport::new(window, cx),
            generation: None,
            audition: audition::Audition::default(),
            busy: false,
            message,
            _subscriptions,
        };
        if prefs.synthesis_auto {
            studio.select_compute_device(true, cx);
        }
        studio
    }

    fn tr(&self, vi: &'static str, en: &'static str) -> &'static str {
        if self.english { en } else { vi }
    }

    fn set_engine(&mut self, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.engine != engine {
            self.audition.stop();
            self.language_picker_open = false;
            self.voice_filter = voice_catalog::VoiceFilter::All;
            self.voice_query
                .update(cx, |query, cx| query.set_value("", window, cx));
            self.engine = engine;
            self.dialogue_voices.clear();
            self.dialogue_picker = None;
            self.voice = engine.default_voice();
            self.selected_clone = None;
            self.language = engine.default_language();
            self.speed = 100;
            self.message = None;
            self.save_preferences();
        }
        cx.notify();
    }

    fn save_preferences(&mut self) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let prefs = Preferences {
            english: self.english,
            appearance: self.appearance,
            engine: self.engine,
            voice: self.current_voice().to_owned(),
            language: self.language.into(),
            speed: self.speed,
            synthesis_auto: self.synthesis_auto,
            whisper_cpu: self.whisper_cpu,
            speakers_cpu: self.speakers_cpu,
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
        self.audition.stop();
        let request = Request {
            engine: self.engine,
            voice: self.current_voice().to_owned(),
            language: Some(self.language.into()),
            speed: self.speed as f32 / 100.0,
            text: text.to_owned(),
        };
        let control = Arc::new(generation::Control::default());
        let receiver = self
            .worker
            .as_ref()
            .ok_or_else(|| anyhow!("No synthesis worker"))
            .and_then(|worker| worker.render_tracked(request, control.clone()));
        let receiver = match receiver {
            Ok(receiver) => receiver,
            Err(err) => {
                self.message = Some(err.to_string());
                cx.notify();
                return;
            }
        };
        self.busy = true;
        self.begin_generation(
            control.clone(),
            text,
            format!(
                "{} · {:.2}× · WAV / MP3",
                self.current_voice_label(),
                self.speed as f32 / 100.
            ),
            false,
            cx,
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = receiver
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|result| result);
            let _ = this.update(cx, |state, cx| {
                state.busy = false;
                state.generation = None;
                if control.stopped() {
                    state.message = Some(
                        state
                            .tr("Đã dừng tạo. Không lưu bản thu.", "Stopped. No take saved.")
                            .into(),
                    );
                    cx.notify();
                    return;
                }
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
            voice: self.current_voice().to_owned(),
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
            snapshot.voice.clone(),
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
                    voice: voice.clone(),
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

    fn batch_page(&mut self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let value = self.batch_text.read(cx).value();
        let parsed = batch::parse(&value);
        let count = parsed.items.len();
        let same = self.batch_snapshot.as_ref().is_some_and(|p| {
            p.text == value.as_str()
                && p.engine == self.engine
                && p.voice == self.current_voice()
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
        let script = v_flex().gap_3()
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
            .child(self.inline_voice(Page::Batch, cx))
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
                    }))));
        let mut queue = v_flex().gap_3().child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("export-batch-wav")
                        .outline()
                        .label(self.tr("ZIP WAV", "WAV ZIP"))
                        .disabled(!can_export)
                        .on_click(
                            cx.listener(|s, _, _, cx| s.export_batch(batch::ArchiveAudio::Wav, cx)),
                        ),
                )
                .child(
                    Button::new("export-batch-mp3")
                        .outline()
                        .label(self.tr("ZIP MP3", "MP3 ZIP"))
                        .disabled(!can_export)
                        .on_click(
                            cx.listener(|s, _, _, cx| s.export_batch(batch::ArchiveAudio::Mp3, cx)),
                        ),
                )
                .child(
                    Button::new("reset-batch")
                        .ghost()
                        .label(self.tr("Xóa kết quả khỏi danh sách", "Clear result list"))
                        .disabled(self.busy || self.batch_snapshot.is_none())
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.batch_snapshot = None;
                            s.batch_takes.clear();
                            s.batch_total = 0;
                            s.message = None;
                            cx.notify();
                        })),
                ),
        );
        if let Some((progress, total)) = &self.batch_archive {
            queue = queue.child(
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
            queue = queue.child(div().text_sm().child(format!(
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
        if count == 0 && self.batch_takes.is_empty() {
            queue = queue.child(div().text_sm().text_color(muted).child(self.tr(
                "Nhập văn bản để xem các đoạn ở đây.",
                "Add a script to see its items here.",
            )));
        }
        for (index, item) in parsed.items.iter().enumerate().take(100) {
            if same && let Some(take) = self.batch_takes.iter().find(|take| take.index == index) {
                queue = queue.child(self.batch_result_row(take, cx));
                continue;
            }
            let excerpt = item
                .text
                .split_whitespace()
                .take(12)
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(100)
                .collect::<String>();
            queue = queue.child(
                v_flex()
                    .id(("batch-queued", index))
                    .p_3()
                    .gap_1()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_between()
                            .child(div().text_sm().font_semibold().child(item.label.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(self.tr("Chờ", "Queued")),
                            ),
                    )
                    .child(div().text_sm().text_color(muted).child(excerpt)),
            );
        }
        if !same {
            for take in &self.batch_takes {
                queue = queue.child(self.batch_result_row(take, cx));
            }
        }
        workspace::split(
            wide,
            5.,
            workspace::panel(
                "batch-script-panel",
                self.tr("Tạo hàng loạt", "Batch script"),
                script,
                cx,
            ),
            workspace::panel(
                "batch-queue-panel",
                &format!("{} ({count})", self.tr("Danh sách tệp", "File queue")),
                queue,
                cx,
            ),
        )
    }

    fn batch_result_row(
        &self,
        item: &batch::ResultItem,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (index, label, take) = (item.index, &item.label, &item.take);
        let selected = take.clone();
        h_flex()
            .gap_3()
            .justify_between()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .child(div().child(format!("{label} · {:.1} s", take.duration)))
            .child(
                Button::new(("batch-take", index))
                    .outline()
                    .label(self.tr("Chọn", "Select"))
                    .on_click(cx.listener(move |s, _, _, cx| s.select(selected.clone(), cx))),
            )
    }

    fn select(&mut self, take: Take, cx: &mut Context<Self>) {
        self.stop_document(cx);
        self.playback = None;
        self.selected = Some(take);
        self.message = None;
        cx.notify();
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        if self.playback.is_none() && self.document_run.as_ref().is_some_and(|run| run.preparing) {
            return;
        }
        if self.audition.active() {
            self.audition.stop();
            cx.notify();
            return;
        }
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
                playback.sink.set_volume(self.transport.gain());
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
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let done = this.update(cx, |state, cx| {
                    let done = state.playback.as_ref().is_none_or(|p| p.sink.empty());
                    if done || state.playback.as_ref().is_some_and(|p| !p.sink.is_paused()) {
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
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_wave(cx);
        let viewport = window.viewport_size();
        if self.page == Page::Subtitles && self.dub_player.fullscreen && window.is_fullscreen() {
            return v_flex()
                .size_full()
                .child(self.dub_video_player(cx))
                .into_any_element();
        }
        if self.page != Page::Subtitles && self.dub_player.is_playing() {
            self.stop_dub_player(window);
        }
        let wide = viewport.width >= px(930.);
        let generate_in_panel = wide && viewport.height >= px(720.);
        let border = cx.theme().border;
        let background = cx.theme().background;
        let foreground = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let sidebar = cx.theme().muted;
        let rail = viewport.width < px(700.);
        let navigation = self.cit_navigation(rail, cx);
        let (play_label, detail, playing) = {
            let p = self.playback.as_ref();
            let playing = p.is_some_and(|p| !p.sink.empty() && !p.sink.is_paused());
            let label = if self.audition.active() {
                self.tr("Dừng giọng mẫu", "Stop preview")
            } else if playing {
                self.tr("Tạm dừng", "Pause")
            } else {
                self.tr("Phát", "Play")
            };
            let detail = self
                .selected
                .as_ref()
                .map(|take| format!("{} · {}", self.take_voice_label(take), take.engine))
                .unwrap_or_else(|| self.tr("Chưa chọn bản thu", "No take selected").into());
            (label, self.audition_detail().unwrap_or(detail), playing)
        };
        let body = match self.page {
            Page::Studio => self
                .cit_studio(wide, viewport.height, generate_in_panel, cx)
                .into_any_element(),
            Page::Batch => self.batch_page(wide, cx).into_any_element(),
            Page::Dialogue => self.dialogue_page(wide, cx).into_any_element(),
            Page::Subtitles if self.library.visible => {
                self.video_grid(viewport, cx).into_any_element()
            }
            Page::Subtitles => self.subtitle_page(viewport, cx).into_any_element(),
            Page::Documents => self.document_page(wide, cx).into_any_element(),
            Page::Lecture => self.lecture_page(wide, cx).into_any_element(),
            Page::Compose => self.compose_page(wide, cx).into_any_element(),
            Page::Dictionary => self.dictionary_page(cx).into_any_element(),
            Page::History => self.history(wide, cx).into_any_element(),
            Page::Setup => self.setup(wide, cx).into_any_element(),
            Page::About => self.about(cx).into_any_element(),
            Page::AiProviders => self.ai_providers_page(cx).into_any_element(),
            Page::Clone => self.clone_info(wide, cx).into_any_element(),
        };
        let generate =
            (self.page == Page::Studio && !generate_in_panel).then(|| self.generate_button(cx));
        let can_play_take = self.selected.is_some() && self.store.is_some();
        let live = self.playback.as_ref().is_some_and(|p| p.live);
        let can_play = (can_play_take || live || self.audition.active())
            && (live || !self.document_run.as_ref().is_some_and(|run| run.preparing));
        let player = self.generation_bar(cx).unwrap_or_else(|| {
            self.audio_row(play_label, playing, can_play, window, cx)
                .into_any_element()
        });
        let actions = self.generation_actions(cx);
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
                            .child(div().text_lg().font_semibold().child(APP_NAME))
                            .when(wide, |row| {
                                row.child(div().text_xs().text_color(muted).child(
                                    self.tr("GIỌNG ĐỌC NGOẠI TUYẾN", "OFFLINE VOICE STUDIO"),
                                ))
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(self.engine_control(cx))
                            .child(self.appearance_control("toggle-appearance", cx))
                            .child(self.interface_language_control("toggle-language", true, cx)),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .when(self.page != Page::Subtitles, |row| {
                        row.child(
                            v_flex()
                                .id("sidebar")
                                .w(px(if rail { 58. } else { 186. }))
                                .overflow_y_scroll()
                                .h_full()
                                .flex_shrink_0()
                                .gap_6()
                                .p(px(if rail { 7. } else { 16. }))
                                .bg(sidebar)
                                .border_r_1()
                                .border_color(border)
                                .child(navigation),
                        )
                    })
                    .child(
                        div()
                            .id("workspace")
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .min_h_0()
                            .when(self.page == Page::Subtitles, |workspace| {
                                workspace.overflow_hidden()
                            })
                            .when(self.page != Page::Subtitles, |workspace| {
                                workspace.overflow_y_scroll().p_4()
                            })
                            .child(body),
                    ),
            )
            .when(self.page == Page::Subtitles, |root| {
                root.children(self.message.clone().map(|message| {
                    div()
                        .id("dub-status")
                        .flex_shrink_0()
                        .max_h(px(54.))
                        .overflow_y_scroll()
                        .px_4()
                        .py_1()
                        .text_sm()
                        .text_color(muted)
                        .child(message)
                }))
            })
            .when(self.page != Page::Subtitles, |root| {
                root.child(
                    v_flex()
                        .flex_shrink_0()
                        .px_4()
                        .py_2()
                        .gap_1()
                        .border_t_1()
                        .border_color(border)
                        .child(player)
                        .children(actions)
                        .when(self.generation.is_none(), |row| {
                            row.child(
                                h_flex()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .text_xs()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .text_color(muted)
                                            .child(detail),
                                    )
                                    .children(generate),
                            )
                        })
                        .children(self.audition_error().map(|message| {
                            div().text_sm().text_color(muted).child(message.to_owned())
                        }))
                        .children(
                            self.message
                                .clone()
                                .map(|message| div().text_sm().text_color(muted).child(message)),
                        ),
                )
            })
            .into_any_element()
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
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    if !arguments.is_empty() {
        attach_parent_console();
    }
    runtime_privacy::before_runtime()?;
    let open = match arguments.as_slice() {
        [flag, output] if flag == "--smoke" => return run_smoke(Engine::Kokoro, output.as_ref()),
        [flag, model, output] if flag == "--smoke" || flag == "--smoke-cuda" => {
            if flag == "--smoke-cuda" {
                backend::select_cuda(true)?;
            }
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
            "Usage: vie-desktop [--open DOCUMENT | --open-compose PROJECT.json | --smoke [MODEL] OUTPUT.wav | --smoke-cuda MODEL OUTPUT.wav]"
        ),
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.activate(true);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(980.), px(760.)), cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_NAME.into()),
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
            .expect("Could not open Vie Voices");
        });
    Ok(())
}

#[cfg(windows)]
fn attach_parent_console() {
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }

    // SAFETY: ATTACH_PARENT_PROCESS is the documented sentinel and requires no pointers.
    // A launch without a parent console can continue normally.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}
