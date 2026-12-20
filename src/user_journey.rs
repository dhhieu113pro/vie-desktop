//! Sequential first-run acceptance using real Studio handlers and simulated OS
//! dialogs. Speech uses synthetic PCM: no network or engine setup required.
use super::*;
use gpui_kit::test::TestWindowExt;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

struct Journey {
    app: TestAppContext,
    window: AnyWindowHandle,
    studio: Entity<Studio>,
}

impl Journey {
    fn start() -> Self {
        Self::open_instance(true)
    }

    fn open_instance(synthetic: bool) -> Self {
        let app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            Some("offline user journey"),
            gpui_kit::platform::current_platform(true).text_system(),
        );
        let (window, studio) = app.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(1240.), px(920.)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, app| {
                    app.new(|cx| {
                        let mut studio = Studio::new(window, cx);
                        if synthetic {
                            studio.worker =
                                Some(StudioWorker::start_fixture(ui_smoke::fixture_audio).unwrap());
                        }
                        studio
                    })
                },
            )
            .unwrap()
        });
        Self {
            app,
            window,
            studio,
        }
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        self.app
            .update_window(self.window, |_, window, app| {
                window.render_frame(app);
                window.click(id, app);
            })
            .unwrap();
        self.app.run_until_parked();
    }

    fn visit(&mut self, page: Page) {
        self.app
            .update_window(self.window, |_, window, app| {
                window.render_frame(app);
                ui_smoke::visit_page(&self.studio, page, window, app);
            })
            .unwrap();
        self.app.run_until_parked();
        assert!(self.app.read(|cx| self.studio.read(cx).page == page));
    }

    fn select_menu_item(&mut self, trigger: &'static str, index: usize, label: &str) {
        self.click(trigger);
        self.app
            .update_window(self.window, |_, window, app| {
                window.render_frame(app);
                let mut menu = window.within("popup-menu");
                assert!(menu.try_find_by_label(label).is_some());
                menu.click(index, app);
            })
            .unwrap();
        self.app.run_until_parked();
    }

    fn select_engine(&mut self, engine: Engine) {
        let index = Engine::ALL.iter().position(|&item| item == engine).unwrap();
        self.select_menu_item("toggle-engine", index, engine.label());
        assert!(self.read(|s, _| s.engine == engine && !s.engine_picker_open));
    }

    fn text<T: 'static>(&mut self, input: impl FnOnce(&Studio) -> &Entity<T>, value: &str) {
        let id = self.app.read(|cx| input(self.studio.read(cx)).entity_id());
        self.app
            .update_window(self.window, |_, window, app| {
                window.render_frame(app);
                window.click(("input", id), app);
                window.input(value, app);
            })
            .unwrap();
    }

    fn open(&mut self, button: impl Into<ElementId>, path: Option<&Path>) {
        self.click(button);
        self.answer_open_picker(path);
    }

    fn answer_open_picker(&mut self, path: Option<&Path>) {
        assert!(self.app.did_prompt_for_paths());
        self.app.simulate_path_prompt_response(|opts| {
            assert!(opts.files && !opts.directories && !opts.multiple);
            path.map(|p| vec![p.to_owned()])
        });
        self.app.run_until_parked();
    }

    fn save_audio(&mut self, index: usize, label: &str, path: &Path) {
        self.select_menu_item("export", index, label);
        self.app
            .simulate_new_path_selection(|_| Some(path.to_owned()));
        self.until(|| path.is_file(), "audio export failed");
    }

    fn save_as(&mut self, button: impl Into<ElementId>, path: &Path) {
        self.click(button);
        self.app
            .simulate_new_path_selection(|_| Some(path.to_owned()));
        self.until(|| path.is_file(), "did not create the requested output");
    }

    fn read<T>(&self, f: impl FnOnce(&Studio, &App) -> T) -> T {
        self.app.read(|cx| f(self.studio.read(cx), cx))
    }

    fn until(&self, mut check: impl FnMut() -> bool, detail: &str) {
        let time = Instant::now();
        loop {
            self.app.run_until_parked();
            if check() {
                break;
            }
            assert!(
                time.elapsed() < Duration::from_secs(15),
                "{detail}; notice: {:?}",
                self.read(|s, _| s.message.clone())
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn take_count(&self) -> usize {
        self.read(|s, _| s.takes.len())
    }

    fn generate(&mut self, button: &'static str, expected: usize) {
        let before = self.take_count();
        self.click(button);
        self.until(
            || self.take_count() >= before + expected && self.read(|s, _| !s.busy),
            "generation did not finish",
        );
        assert_eq!(self.take_count(), before + expected);
    }
}

#[::core::prelude::v1::test]
#[ignore = "use scripts/test-user-journey.sh to isolate local drafts and enable FFmpeg"]
fn offline_user_journey() {
    let data = PathBuf::from(
        std::env::var_os("VIE_DESKTOP_DATA_DIR").expect("isolated test data directory"),
    );
    assert!(data.is_dir() && data.read_dir().unwrap().next().is_none());
    let user = tempfile::tempdir().unwrap();
    let dir = user.path();
    let input = dir.join("story.txt");
    let text = "Hello from the offline studio.";
    fs::write(&input, text).unwrap();
    let batch = dir.join("batch.txt");
    fs::write(&batch, "[P1] Xin chào.\n[P2] Chúc bạn vui.").unwrap();
    let caption = dir.join("captions.srt");
    fs::write(&caption, "1\n00:00:00,000 --> 00:00:01,000\nXin chào.\n\n2\n00:00:02,000 --> 00:00:03,000\nHẹn gặp lại.\n").unwrap();
    let video = dir.join("source.mp4");
    assert!(
        std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=gray:s=320x240:d=3",
                "-c:v",
                "libx264",
                "-threads",
                "1",
                "-pix_fmt",
                "yuv420p"
            ])
            .arg(&video)
            .status()
            .unwrap()
            .success()
    );
    let mut j = Journey::start();

    j.visit(Page::Setup);
    j.select_menu_item("settings-language", 1, "English");
    j.select_menu_item("settings-theme", 2, "Dark");
    assert!(Preferences::read(&data).english);
    assert_eq!(Preferences::read(&data).appearance, Appearance::Dark);
    println!("01 SETUP: locale and appearance saved on first run");

    j.visit(Page::Clone);
    j.click("custom-voices-presets");
    assert!(j.read(|s, _| s.page == Page::Studio));
    println!(
        "02 CUSTOM VOICES: opens and returns to presets; real enrollment is tested separately"
    );

    assert!(j.read(|s, cx| s.text.read(cx).value().is_empty()));
    j.open("import-text", None);
    assert!(j.read(|s, cx| s.text.read(cx).value().is_empty()));
    j.open("import-text", Some(&input));
    j.until(
        || j.read(|s, cx| s.text.read(cx).value() == text),
        "TXT was not imported",
    );
    j.click("voice-row-minh_quan_pro");
    assert_eq!(j.read(|s, _| s.voice), "minh_quan_pro");
    j.click("faster");
    assert_eq!(j.read(|s, _| s.speed), 100, "Turbo uses fixed speed");
    j.select_engine(Engine::Kokoro);
    j.click("faster");
    assert!(j.read(|s, _| s.speed) > 100);
    j.click("normal-speed");
    assert_eq!(j.read(|s, _| s.speed), 100);
    j.select_engine(Engine::Turbo);
    j.generate("generate", 1);
    let studio_take = j.read(|s, _| s.selected.as_ref().unwrap().id.clone());
    let wav = dir.join("studio.wav");
    j.save_audio(0, "WAV", &wav);
    assert!(hound::WavReader::open(&wav).unwrap().duration() > 0);
    j.save_audio(1, "MP3", &dir.join("studio.mp3"));
    println!(
        "03 STUDIO: canceled import, imported TXT, selected preset and adjusted speed, generated WAV/MP3"
    );

    let engine = Engine::Turbo;
    let index = Engine::ALL.iter().position(|&e| engine == e).unwrap();
    let roots = models::Roots::from_env(data.clone()).unwrap();
    assert!(!roots.has_override(), "run with VIE_MODELS_DIR unset");
    let broken = roots.managed(engine);
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join(".vie-pack-v1"), engine.model_id()).unwrap();
    let unmarked = roots.managed(Engine::Kokoro);
    fs::create_dir_all(&unmarked).unwrap();
    fs::write(unmarked.join("keep"), b"external").unwrap();
    let derived = custom_voices::save(
        &data,
        "Synthetic settings fixture",
        vie_core::vieneu::VoicePack {
            codes: vec![[1; 16]],
            emb: [0.025; 192],
            dir: PathBuf::new(),
        },
    )
    .unwrap();
    let kokoro = Engine::ALL
        .iter()
        .position(|&e| e == Engine::Kokoro)
        .unwrap();
    j.visit(Page::Setup);
    j.app
        .update_window(j.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(("download-model", index)).disabled(),
                Some(true)
            );
            assert_ne!(window.find(("remove-model", index)).disabled(), Some(true));
            assert_eq!(
                window.find(("download-model", kokoro)).disabled(),
                Some(true)
            );
            assert!(window.try_find(("remove-model", kokoro)).is_none());
        })
        .unwrap();
    j.click(("remove-model", index));
    j.app.simulate_prompt_answer("Cancel");
    j.until(
        || j.read(|s, _| !s.model_remove),
        "pack removal prompt did not close",
    );
    assert!(broken.is_dir());
    j.click(("remove-model", index));
    j.app.simulate_prompt_answer("Remove");
    j.until(
        || j.read(|s, _| !s.model_remove),
        "pack removal did not finish",
    );
    assert!(!broken.exists());
    assert_eq!(fs::read(unmarked.join("keep")).unwrap(), b"external");
    assert!(custom_voices::load(&data, &derived.id).is_ok());
    assert!(data.join(format!("{studio_take}.wav")).is_file());
    j.app
        .update_window(j.window, |_, window, cx| {
            window.render_frame(cx);
            assert_ne!(
                window.find(("download-model", index)).disabled(),
                Some(true)
            );
            assert!(window.try_find(("remove-model", index)).is_none());
        })
        .unwrap();
    println!(
        "SETUP RECOVERY: canceled and confirmed removal of a damaged owned pack; download is available and other files remain"
    );

    j.visit(Page::Batch);
    j.open("batch-import", Some(&batch));
    j.until(
        || j.read(|s, cx| s.batch_text.read(cx).value().starts_with("[P1]")),
        "batch TXT not imported",
    );
    j.click("batch-captions");
    j.generate("run-batch", 2);
    let zip = dir.join("batch.zip");
    j.save_as("export-batch-wav", &zip);
    let archive = zip::ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
    assert_eq!(archive.len(), 4);
    println!("04 BATCH: imported two items, generated in order and exported WAV/SRT ZIP");

    j.visit(Page::Dialogue);
    j.text(|s| &s.dialogue_text, "Linh: Xin chào.");
    j.click("dialogue-add-speaker");
    j.app
        .update_window(j.window, |_, window, cx| window.input(" Chào Linh.", cx))
        .unwrap();
    assert_eq!(
        j.read(|s, cx| dialogue::parse(&s.dialogue_text.read(cx).value())
            .unwrap()
            .turns
            .len()),
        2
    );
    j.generate("generate-dialogue", 1);
    j.save_audio(0, "WAV", &dir.join("dialogue.wav"));
    println!("05 DIALOGUE: typed a script, added a speaker, generated and saved joined audio");

    j.visit(Page::Subtitles);
    j.click("dub-import-video");
    j.open("choose-dub-source", Some(&video));
    j.open("open-srt", Some(&caption));
    j.until(
        || j.read(|s, cx| !s.subtitle_text.read(cx).value().is_empty()),
        "SRT not imported",
    );
    j.generate("generate-srt", 1);
    j.save_as("dub-export-srt", &dir.join("adjusted.srt"));
    j.save_as("video-export", &dir.join("dubbed.mp4"));
    println!(
        "06 SUBTITLES AND DUB: selected source MP4, imported SRT, generated and exported captioned MP4"
    );

    j.visit(Page::Documents);
    j.open("open-document", Some(&input));
    j.until(
        || j.read(|s, _| s.document.is_some()),
        "document did not open",
    );
    j.click("copy-document-text");
    assert_eq!(
        j.app.read_from_clipboard().unwrap().text().unwrap().trim(),
        text
    );
    let edited = "Tiếng Việt được chỉnh trong Vie.";
    j.click("edit-document-text");
    let document_input_id = j.read(|state, _| state.document_editor.entity_id());
    j.app
        .update_window(j.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(("input", document_input_id), cx);
            window.press("ctrl-a", cx);
            window.input("Cancel this", cx);
        })
        .unwrap();
    j.click("cancel-document-edit");
    assert!(j.read(|state, _| state.document.as_ref().unwrap().text(0) == text));

    j.click("edit-document-text");
    j.app
        .update_window(j.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(("input", document_input_id), cx);
            window.press("ctrl-a", cx);
            window.input(edited, cx);
        })
        .unwrap();
    j.click("save-document-edit");
    j.until(
        || j.read(|s, _| !s.document_editing),
        "did not save document edit",
    );
    assert_eq!(fs::read_to_string(&input).unwrap(), text);
    j.open("open-document", Some(&input));
    j.until(
        || j.read(|s, _| !s.document_loading),
        "did not reopen edited document",
    );
    assert!(j.read(|s, _| s.document.as_ref().unwrap().text(0) == edited));
    j.click("copy-document-text");
    assert_eq!(j.app.read_from_clipboard().unwrap().text().unwrap(), edited);
    j.generate("read-document-page", 1);
    assert!(j.read(|s, _| s.selected.as_ref().unwrap().excerpt == edited));
    println!(
        "07 DOCUMENTS: canceled an inline edit, saved and reopened a reading copy, and narrated the saved text"
    );

    j.visit(Page::Dictionary);
    j.text(|s| &s.dictionary_word, "VIE");
    j.text(|s| &s.dictionary_reading, "vi");
    j.click("dict-apply-rule");
    j.click("dict-save");
    j.until(
        || fs::read_to_string(data.join("pronunciation.csv")).is_ok_and(|s| s.contains("VIE,vi")),
        "dictionary not written",
    );
    println!("08 PRONUNCIATION: typed a rule, added it and verified saved CSV");

    j.visit(Page::Lecture);
    j.click("lecture-open-outline");
    j.click("lecture-add");
    j.click(("lecture-step", 0usize));
    j.click("lecture-save");
    let draft = lecture::draft_path(&data);
    j.until(|| draft.is_file(), "lecture draft not saved");
    assert_eq!(lecture::read(&draft).unwrap().slides.len(), 2);
    j.click(("lecture-step", 2usize));
    j.save_as("lecture-html", &dir.join("slides.html"));
    println!("09 LECTURE: edited outline, saved two slides and exported HTML");

    j.visit(Page::Compose);
    let project = dir.join("compose.json");
    fs::write(&project, r#"{"schema":"vie-compose/v1","portrait":false,"scenes":[{"title":"First scene","narration":""},{"title":"Second scene","narration":""}]}"#).unwrap();
    j.click("compose-open-project");
    j.app.simulate_prompt_answer("Open JSON");
    j.app.run_until_parked();
    j.answer_open_picker(Some(&project));
    j.until(
        || {
            j.read(|s, _| {
                s.message
                    .as_deref()
                    .is_some_and(|s| s.starts_with("Project opened."))
            })
        },
        "compose import did not complete",
    );
    j.click("compose-next");
    j.click("compose-earlier");
    j.click("compose-save");
    let draft = compose::draft_path(&data);
    j.until(|| draft.is_file(), "compose draft not saved");
    assert_eq!(
        compose::read_draft(&data).unwrap().scenes[0].title,
        "Second scene"
    );
    j.save_as("compose-export", &dir.join("compose.mp4"));
    println!("10 COMPOSE: imported two scenes, reordered them, saved and rendered MP4");

    j.visit(Page::History);
    let count = j.take_count();
    let original = j.read(|s, _| {
        s.takes
            .iter()
            .position(|take| take.id == studio_take)
            .unwrap()
    });
    j.text(|s| &s.history_query, "Hello from the offline studio");
    j.click(("take", original));
    j.click(("restore", original));
    j.app.simulate_prompt_answer("Replace");
    j.until(
        || j.read(|s, cx| s.page == Page::Studio && s.text.read(cx).value() == text),
        "restore did not reopen Studio with the script",
    );

    j.visit(Page::History);
    j.app
        .update_window(j.window, |_, window, cx| {
            let query = j.studio.read(cx).history_query.clone();
            window.render_frame(cx);
            window.click(("input", query.entity_id()), cx);
            window.press("ctrl-a", cx);
            window.press("backspace", cx);
        })
        .unwrap();
    assert!(j.read(|s, cx| s.history_query.read(cx).value().is_empty()));
    j.click(("take", 0usize));
    j.click(("delete", 0usize));
    j.app.simulate_prompt_answer("Cancel");
    j.until(
        || j.read(|s, _| !s.deleting),
        "delete confirmation did not close",
    );
    assert_eq!(j.take_count(), count);
    j.click(("delete", 0usize));
    j.app.simulate_prompt_answer("Delete take");
    j.until(|| j.take_count() == count - 1, "take was not deleted");
    assert!(
        wav.is_file(),
        "deleting a take removed a separately exported file"
    );
    println!(
        "11 HISTORY: searched and restored a script; canceled and confirmed scratch deletion without deleting exports"
    );

    j.visit(Page::About);
    j.click("about-engines");
    assert!(j.read(|s, _| s.page == Page::Setup));
    println!("12 ABOUT: information opens and engine shortcut goes to Setup");

    drop(j);
    let restarted = Journey::start();
    assert_eq!(restarted.take_count(), count - 1);
    assert!(restarted.read(|s, _| s.english && s.appearance == Appearance::Dark));
    println!("RESTART: saved takes, appearance and locale survived closing and reopening");
}

#[::core::prelude::v1::test]
#[ignore = "actual Turbo inference; only run in an independently verified no-egress environment"]
fn offline_custom_voice_journey() {
    let data = PathBuf::from(
        std::env::var_os("VIE_DESKTOP_DATA_DIR").expect("isolated test data directory"),
    );
    let reference = PathBuf::from(
        std::env::var_os("VIE_CLONE_TEST_WAV").expect("authorized synthetic reference WAV"),
    );
    assert!(data.is_dir() && data.read_dir().unwrap().next().is_none());
    assert_eq!(std::env::var("ORT_DISABLE_TELEMETRY").as_deref(), Ok("1"));
    let mut j = Journey::open_instance(false);
    j.visit(Page::Setup);
    j.select_menu_item("settings-language", 1, "English");
    j.visit(Page::Clone);
    j.open("clone-reference", None);
    assert!(j.read(|s, _| s.clone_source.is_none()));
    j.open("clone-reference", Some(&reference));
    j.until(
        || j.read(|s, _| !s.clone_choosing && s.clone_source.is_some()),
        "reference did not load",
    );
    const VOICE_NAME: &str = "Synthetic QA voice";
    j.text(|s| &s.clone_name, VOICE_NAME);
    j.app
        .update_window(j.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("clone-enroll").disabled(), Some(true));
        })
        .unwrap();
    j.click("clone-consent");
    j.click("clone-denoise");
    j.click("clone-enroll");
    j.until(
        || j.read(|s, _| !s.busy && s.custom_voices.len() == 1),
        "real Turbo enrollment did not complete",
    );
    let id = j.read(|s, _| s.custom_voices[0].id.clone());
    assert!(custom_voices::load(&data, &id).is_ok());
    let mut files = fs::read_dir(data.join("custom-voices")).unwrap();
    assert_eq!(
        files.next().unwrap().unwrap().path().extension().unwrap(),
        "json"
    );
    assert!(
        files.next().is_none(),
        "source recording must not be copied"
    );
    println!("PASS consent gating, user-driven enrollment and derived-only storage");
    j.click(SharedString::from(format!("use-{id}")));
    assert!(j.read(|s, _| s.page == Page::Studio && s.current_voice() == id));
    assert_eq!(Preferences::read(&data).voice, id);
    drop(j);

    let mut j = Journey::open_instance(false);
    assert!(j.read(|s, _| s.current_voice() == id));
    j.text(|s| &s.text, "Đây là câu mới dùng giọng thử nghiệm.");
    j.generate("generate", 1);
    let take_file = j.read(|s, _| {
        let take = s.selected.as_ref().unwrap();
        assert_eq!(take.voice, id);
        assert_eq!(take.voice_name.as_deref(), Some(VOICE_NAME));
        s.store.as_ref().unwrap().wav(take)
    });
    let mut speech = hound::WavReader::open(&take_file).unwrap();
    assert_eq!(speech.spec().sample_rate, 48000);
    assert!(speech.duration() >= 12_000);
    assert!(
        speech
            .samples::<i16>()
            .any(|sample| sample.unwrap().unsigned_abs() > 100)
    );
    println!(
        "PASS restored selection after restart and generated a new non-silent 48 kHz sentence"
    );
    j.visit(Page::History);
    j.text(|s| &s.history_query, "synthetic qa VOICE");
    j.click(("take", 0usize)); // The name is not in the script, engine, or voice ID.
    j.visit(Page::Clone);
    j.click(SharedString::from(format!("delete-{id}")));
    j.app.simulate_prompt_answer("Cancel");
    j.until(
        || j.read(|s, _| !s.busy),
        "delete cancellation not processed",
    );
    assert!(custom_voices::load(&data, &id).is_ok());
    j.click(SharedString::from(format!("delete-{id}")));
    j.app.simulate_prompt_answer("Delete voice");
    j.until(
        || j.read(|s, _| !s.busy && s.custom_voices.is_empty()),
        "delete not processed",
    );
    assert!(custom_voices::load(&data, &id).is_err());
    assert!(take_file.is_file() && reference.is_file());
    assert_ne!(Preferences::read(&data).voice, id);
    println!("PASS confirmed deletion is scoped to pack and falls back to a preset");
    drop(j);

    let mut j = Journey::open_instance(false);
    assert!(j.read(|s, _| s.custom_voices.is_empty() && s.takes.len() == 1));
    j.visit(Page::History);
    j.text(|s| &s.history_query, "synthetic qa VOICE");
    j.click(("take", 0usize));
    assert!(j.read(|s, _| {
        s.selected
            .as_ref()
            .is_some_and(|take| take.voice == id && take.voice_name.as_deref() == Some(VOICE_NAME))
    }));
    println!("PASS History finds the retained take by name after voice deletion and restart");
}

#[::core::prelude::v1::test]
#[ignore = "requires a working Linux audio device or a disposable ALSA null configuration"]
fn offline_document_playback_journey() {
    let data = PathBuf::from(
        std::env::var_os("VIE_DESKTOP_DATA_DIR").expect("isolated test data directory"),
    );
    assert!(data.is_dir() && data.read_dir().unwrap().next().is_none());
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("two-sections.txt");
    let first = format!("First section. {}", "a".repeat(4470));
    let second = "Second section. This is the end.";
    fs::write(&source, format!("{first}\n\n{second}")).unwrap();
    let mut j = Journey::start();
    j.visit(Page::Documents);
    j.open("open-document", Some(&source));
    j.until(
        || j.read(|s, _| s.document.as_ref().is_some_and(|doc| doc.pages.len() == 2)),
        "document did not open with two sections",
    );
    j.click("play-document-remaining");
    let clock = j.app.read(|cx| cx.background_executor().clone());
    j.until(
        || {
            clock.advance_clock(Duration::from_millis(250));
            j.read(|s, _| !s.busy)
        },
        "ordered document playback did not finish",
    );
    assert!(
        j.read(|s, _| {
            s.document_page == 1
                && s.playback.is_some()
                && s.takes.len() == 2
                && s.takes[0].excerpt == second
                && s.takes[1].excerpt.starts_with("First section.")
        }),
        "document failed to play both sections: {:?}",
        j.read(|s, _| s.message.clone())
    );
    println!("DOCUMENT PLAYBACK: generated and played two sections in order");

    j.click("previous-document-page");
    j.click("play-document-remaining");
    j.until(
        || {
            clock.advance_clock(Duration::from_millis(250));
            j.read(|s, _| !s.busy)
        },
        "cached document playback did not finish",
    );
    assert!(j.read(|s, _| s.document_page == 1 && s.takes.len() == 2));
    println!("DOCUMENT PLAYBACK: replay reused both sections without adding History takes");

    j.click("previous-document-page");
    j.click("edit-document-text");
    let document_input_id = j.read(|state, _| state.document_editor.entity_id());
    j.app
        .update_window(j.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(("input", document_input_id), cx);
            window.press("ctrl-a", cx);
            window.input("First section, edited.", cx);
        })
        .unwrap();
    j.click("save-document-edit");
    j.until(
        || j.read(|s, _| !s.document_editing),
        "did not save replay edit",
    );
    j.click("play-document-remaining");
    j.click("stop-document");
    j.until(
        || {
            clock.advance_clock(Duration::from_millis(250));
            j.read(|s, _| !s.busy)
        },
        "document did not finish stopping",
    );
    assert!(j.read(|s, _| {
        s.document_run.is_none()
            && s.playback.is_none()
            && s.document_page == 0
            && s.takes.len() == 3
            && s.takes[0].excerpt == "First section, edited."
    }));
    println!(
        "DOCUMENT PLAYBACK: Stop allowed one in-flight take to save and did not play the next section"
    );
}
