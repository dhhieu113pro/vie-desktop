//! Linux headless native GPUI navigation and local workflow checks.
use super::*;
use gpui_kit::test::TestWindowExt;

// Keep workflow coverage for pages that are hidden in the first release.
pub(super) fn visit_page(studio: &Entity<Studio>, page: Page, window: &mut Window, app: &mut App) {
    let id = ("page", page as usize);
    match page {
        Page::Lecture | Page::Dialogue | Page::Documents | Page::Batch | Page::Compose => {
            assert!(window.try_find(id).is_none(), "hidden sidebar item {id:?}");
            studio.update(app, |state, cx| {
                state.audition.stop();
                state.page = page;
                cx.notify();
            });
            window.render_frame(app);
        }
        _ => {
            window.click(id, app);
        }
    }
}

pub(super) fn fixture_audio(_request: Request) -> Result<backend::Artifact> {
    let mut wav = Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(
            &mut wav,
            hound::WavSpec {
                channels: 1,
                sample_rate: 24000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )?;
        for sample in 0..2400 {
            writer.write_sample((sample % 64) as i16)?;
        }
        writer.finalize()?;
    }
    Ok(backend::Artifact {
        wav: wav.into_inner(),
        duration_seconds: 0.1,
        sample_rate: 24000,
    })
}

#[::core::prelude::v1::test]
#[ignore = "native GPUI render; use scripts/smoke-ui.sh for isolated data"]
fn cit_workspace_smoke() {
    let data = PathBuf::from(
        std::env::var_os("VIE_DESKTOP_DATA_DIR").expect("run with scripts/smoke-ui.sh"),
    );
    assert!(
        data.is_dir() && data.read_dir().unwrap().next().is_none(),
        "must use an empty scratch directory"
    );
    let take = TakeStore::open()
        .unwrap()
        .save(
            &Engine::Kokoro.smoke_request(),
            fixture_audio(Engine::Kokoro.smoke_request()).unwrap(),
            SourceKind::Text,
            "Synthetic fixture",
            None,
        )
        .unwrap();
    let capture = std::env::var_os("VIE_UI_SMOKE_SCREENSHOTS").map(PathBuf::from);
    if let Some(capture) = &capture {
        std::fs::create_dir_all(capture).unwrap();
    }
    let mut app = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(gpui_kit::assets::AllAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    app.update(gpui_kit::init);
    for (layout, width, height, english) in [
        ("wide-en-light", 1240., 860., true),
        ("compact-vi-dark", 660., 820., false),
    ] {
        let (handle, entity) = app
            .update(|app| {
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds {
                            origin: Default::default(),
                            size: size(px(width), px(height)),
                        })),
                        focus: false,
                        show: false,
                        ..Default::default()
                    },
                    app,
                    |window, app| {
                        app.new(|cx| {
                            let mut studio = Studio::new(window, cx);
                            studio.worker =
                                Some(StudioWorker::start_fixture(fixture_audio).unwrap());
                            studio.english = english;
                            studio.appearance = if english {
                                Appearance::Light
                            } else {
                                Appearance::Dark
                            };
                            appearance::apply(studio.appearance, window, cx);
                            studio
                                .text
                                .update(cx, |text, cx| text.set_value("Xin chào Vie.", window, cx));
                            studio.batch_text.update(cx, |text, cx| {
                                text.set_value("[P1] Xin chào!\n[P2] Chào mừng.", window, cx)
                            });
                            studio.dialogue_text.update(cx, |text, cx| {
                                text.set_value("[Linh]: Xin chào!\n[Nam]: Chào Linh.", window, cx)
                            });
                            studio.subtitle_text.update(cx, |text, cx| {
                                text.set_value(
                                    "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nXin chào.",
                                    window,
                                    cx,
                                )
                            });
                            studio.document = Some(documents::Imported::render_fixture());
                            studio
                        })
                    },
                )
            })
            .unwrap();
        let pages: [(Page, &str, ElementId); 12] = [
            (Page::Studio, "studio", "generate".into()),
            (Page::Batch, "batch", "run-batch".into()),
            (Page::Dialogue, "dialogue", "dialogue-add-speaker".into()),
            (Page::Subtitles, "subtitles", "open-srt".into()),
            (Page::Documents, "documents", "open-document".into()),
            (Page::Lecture, "lecture", "lecture-open-outline".into()),
            (Page::Compose, "compose", "compose-add".into()),
            (Page::Dictionary, "dictionary", "dict-save".into()),
            (Page::History, "history", ("take", 0usize).into()),
            (Page::Setup, "setup", ("download-model", 0usize).into()),
            (Page::About, "about", "about-engines".into()),
            (Page::Clone, "custom-voices", "custom-voices-presets".into()),
        ];
        for (page, slug, control) in pages {
            let mut expected_takes = 0usize;
            let mut initial_takes = 0usize;
            let mut saved: Option<PathBuf> = None;
            app.update_window(handle, |_, window, app| {
                window.render_frame(app);
                visit_page(&entity, page, window, app);
                assert!(entity.read(app).page == page, "navigation failed: {slug}");
                if page == Page::Subtitles {
                    window.click("video-subtitles", app);
                }
                initial_takes = entity.read(app).takes.len();
                let rect = window.find(control).bounds();
                assert!(
                    rect.size.width > px(0.) && rect.size.height > px(0.),
                    "empty control: {slug}"
                );
                assert!(
                    rect.origin.x >= px(0.)
                        && rect.origin.x + rect.size.width <= px(width) + px(1.),
                    "horizontal overflow: {slug}: {rect:?}"
                );
                match page {
                    Page::Studio => {
                        assert_ne!(window.find("generate").disabled(), Some(true));
                        window.click("generate", app);
                        expected_takes = 1;
                    }
                    Page::Batch => {
                        window.click("batch-captions", app);
                        assert!(entity.read(app).batch_captions);
                        assert_eq!(
                            batch::parse(&entity.read(app).batch_text.read(app).value())
                                .items
                                .len(),
                            2
                        );
                        window.click("run-batch", app);
                        expected_takes = 2;
                    }
                    Page::Subtitles => {
                        assert_ne!(window.find("generate-srt").disabled(), Some(true));
                        assert_ne!(window.find("dub-import-video").disabled(), Some(true));
                        if english {
                            window.click("generate-srt", app);
                            expected_takes = 1;
                        }
                    }
                    Page::Documents => {
                        window.click("next-document-page", app);
                        assert_eq!(entity.read(app).document_page, 1);
                        assert_ne!(window.find("read-document-page").disabled(), Some(true));
                        window.click("read-document-page", app);
                        expected_takes = 1;
                    }
                    Page::Dictionary => {
                        window.click("dict-sample", app);
                        window.click(("dict-delete-rule", 0usize), app);
                        assert_eq!(
                            dictionary::parse(&entity.read(app).dictionary_text.read(app).value())
                                .unwrap()
                                .len(),
                            1
                        );
                        window.click("dict-save", app);
                        saved = Some(data.join("pronunciation.csv"));
                    }
                    Page::History => {
                        let index = entity
                            .read(app)
                            .takes
                            .iter()
                            .position(|entry| entry.id == take.id)
                            .unwrap();
                        // The newest row is visible even on compact windows.
                        let newest = entity.read(app).takes[0].id.clone();
                        window.click(("take", 0usize), app);
                        assert_eq!(entity.read(app).selected.as_ref().unwrap().id, newest);
                        assert_ne!(window.find(("restore", 0usize)).disabled(), Some(true));
                        assert_ne!(window.find(("take", index)).disabled(), Some(true));
                    }
                    Page::Setup => {
                        window.click("settings-language", app);
                        window.render_frame(app);
                        window
                            .within("popup-menu")
                            .click(usize::from(!english), app);
                        assert_eq!(entity.read(app).english, !english);
                        window.render_frame(app);
                        window.click("settings-language", app);
                        window.render_frame(app);
                        window.within("popup-menu").click(usize::from(english), app);
                        assert_eq!(entity.read(app).english, english);
                    }
                    Page::Dialogue => {
                        window.click("dialogue-add-speaker", app);
                        window.input(" A third line.", app);
                        assert_eq!(
                            dialogue::parse(&entity.read(app).dialogue_text.read(app).value())
                                .unwrap()
                                .speakers
                                .len(),
                            3
                        );
                        window.click("generate-dialogue", app);
                        expected_takes = 1;
                    }
                    Page::Lecture => {
                        window.click("lecture-save", app);
                        saved = Some(lecture::draft_path(&data));
                        window.click("lecture-open-outline", app);
                        window.click("lecture-add", app);
                        assert_ne!(window.find("lecture-remove").disabled(), Some(true));
                    }
                    Page::Compose => {
                        window.click("compose-add", app);
                        window.click("compose-save", app);
                        saved = Some(compose::draft_path(&data));
                        assert_ne!(window.find("compose-remove").disabled(), Some(true));
                    }
                    _ => {}
                }
            })
            .unwrap();
            if let Some(saved) = saved {
                for _ in 0..200 {
                    app.run_until_parked();
                    if saved.is_file() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert!(
                    saved.metadata().unwrap().len() > 0,
                    "{slug}: draft was not saved"
                );
            }
            if expected_takes != 0 {
                for _ in 0..200 {
                    app.run_until_parked();
                    if app.update(|app| !entity.read(app).busy) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                app.update(|app| {
                    let state = entity.read(app);
                    assert!(!state.busy, "{slug}: worker did not finish");
                    assert_eq!(
                        state.takes.len(),
                        initial_takes + expected_takes,
                        "{slug}: {:?}",
                        state.message
                    );
                    let newest = &state.takes[0];
                    assert!(
                        state.store.as_ref().unwrap().wav(newest).is_file(),
                        "{slug}: no saved WAV"
                    );
                    if page == Page::Subtitles || page == Page::Batch {
                        assert!(newest.has_subtitles, "{slug}: captioned take missing cues");
                        assert!(
                            state
                                .store
                                .as_ref()
                                .unwrap()
                                .subtitle_file(newest)
                                .is_file()
                        );
                    }
                });
            }
            if page == Page::Studio {
                app.update_window(handle, |_, window, app| {
                    window.render_frame(app);
                    let generate = window.find("generate");
                    assert!(generate.visible());
                    let bounds = generate.bounds();
                    assert!(
                        bounds.origin.y + bounds.size.height
                            <= px(height - if english { 94. } else { 0. }),
                        "Generate is obscured by the playback footer: {bounds:?}"
                    );
                })
                .unwrap();
            }
            if let Some(capture) = &capture {
                app.capture_screenshot(handle)
                    .unwrap()
                    .save(capture.join(format!("{layout}-{slug}.png")))
                    .unwrap();
            }
            println!("PASS {layout} / {slug}");
        }
    }
}
