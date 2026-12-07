use super::*;

impl Studio {
    pub(super) fn setup(&mut self, wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let tabs = self.setup_tabs(cx);
        if self.ai.open {
            return v_flex()
                .gap_3()
                .child(tabs)
                .child(self.ai_router_panel(cx))
                .into_any_element();
        }
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let roots = self.model_roots();
        let mut view = v_flex().gap_3()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Tải bộ máy và giọng chính thức. Văn bản và âm thanh vẫn ở trên máy.",
                "Install official engine and voice packs. Your scripts and audio stay on this computer.",
            )));
        if roots.as_ref().is_some_and(models::Roots::has_override) {
            view = view.child(div().text_sm().text_color(muted).child(self.tr(
                "Vie dùng VIE_MODELS_DIR khi thư mục đó có mô hình phù hợp. Bạn có thể tải các bộ máy còn thiếu tại đây.",
                "Vie uses VIE_MODELS_DIR for the engines found there. You can install missing engines here.",
            )));
        }
        for (index, &engine) in Engine::ALL.iter().enumerate() {
            let active = self
                .model_install
                .as_ref()
                .filter(|(current, _)| engine == *current);
            let (source, path) = roots
                .as_ref()
                .map(|r| r.resolve(engine))
                .unwrap_or_else(|| (models::Source::Missing, PathBuf::new()));
            let managed = roots.as_ref().map(|r| r.managed_pack(engine));
            let damaged = managed == Some(models::ManagedPack::Damaged);
            let path = if damaged {
                roots
                    .as_ref()
                    .expect("damaged pack has a root")
                    .managed(engine)
            } else {
                path
            };
            let missing_runtime = models::runtime_missing(engine);
            let status = if damaged {
                self.tr("Bản tải xuống bị thiếu tệp", "Installed pack is incomplete")
            } else {
                match source {
                    models::Source::Configured => {
                        self.tr("Tệp mô hình đã cấu hình", "Configured files found")
                    }
                    models::Source::Installed => self.tr("Đã cài đặt vào Vie", "Installed by Vie"),
                    models::Source::Developer => {
                        self.tr("Tìm thấy mô hình cục bộ", "Local development files found")
                    }
                    models::Source::Missing => self.tr("Chưa có bộ máy", "Not installed"),
                }
            };
            let summary = format!(
                "{status} · {}",
                match engine {
                    Engine::Kokoro => "~316 MB",
                    Engine::Turbo => "~406 MB",
                    Engine::Supertonic => "~373 MB",
                }
            );
            let changing_packs = self.busy || self.model_install.is_some() || self.model_remove;
            let action = if managed.is_some_and(models::ManagedPack::can_remove) {
                Some(
                    Button::new(("remove-model", index))
                        .outline()
                        .label(if damaged {
                            self.tr("Xóa bản tải bị lỗi", "Remove damaged pack")
                        } else {
                            self.tr("Xóa bản đã cài", "Remove installed pack")
                        })
                        .disabled(changing_packs || self.worker.is_none())
                        .on_click(cx.listener(move |state, _, window, cx| {
                            state.remove_model(engine, window, cx)
                        })),
                )
            } else if source == models::Source::Missing {
                Some(
                    Button::new(("download-model", index))
                        .primary()
                        .label(self.tr("Tải và cài đặt", "Download and install"))
                        .disabled(changing_packs || managed != Some(models::ManagedPack::Vacant))
                        .on_click(
                            cx.listener(move |state, _, _, cx| state.download_model(engine, cx)),
                        ),
                )
            } else {
                None
            };
            let mut row = v_flex()
                .p_3()
                .gap_2()
                .border_1()
                .border_color(border)
                .rounded_lg()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(
                            v_flex()
                                .gap_1()
                                .child(div().font_semibold().child(engine.label()))
                                .child(div().text_sm().text_color(muted).child(summary)),
                        )
                        .children(action),
                );
            if damaged {
                row = row.child(div().text_sm().text_color(muted).child(self.tr(
                    "Xóa bản tải bị lỗi để có thể tải lại.",
                    "Remove the damaged pack before downloading it again.",
                )));
            } else if managed == Some(models::ManagedPack::Blocked)
                && source == models::Source::Missing
            {
                row = row.child(div().text_sm().text_color(muted).child(self.tr(
                    "Thư mục đích không khả dụng. Vie sẽ không thay thế tệp hiện có.",
                    "The install location is unavailable. Vie will not replace existing files.",
                )));
            }
            if let Some(name) = missing_runtime {
                row = row.child(div().text_sm().text_color(muted).child(format!(
                    "{} {name}",
                    self.tr(
                        "Để tạo giọng nói, hãy cấu hình",
                        "To generate speech, configure"
                    )
                )));
            }
            if !path.as_os_str().is_empty() {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(path.display().to_string()),
                );
            }
            if let Some((_, progress)) = active {
                let phase = progress.phase.load(Ordering::Relaxed);
                let received = progress.received.load(Ordering::Relaxed);
                let total = progress.total.load(Ordering::Relaxed);
                let cancel = progress.cancelled.load(Ordering::Relaxed);
                let action = if cancel {
                    self.tr("Đang hủy…", "Cancelling…")
                } else {
                    match phase {
                        models::TRANSFERRING => {
                            self.tr("Đang tải và kiểm tra…", "Downloading and verifying…")
                        }
                        models::EXTRACTING => self.tr("Đang giải nén…", "Extracting…"),
                        models::FINISHING => self.tr("Đang hoàn tất…", "Finishing…"),
                        _ => self.tr("Đang đọc danh mục…", "Reading catalog…"),
                    }
                };
                let message = if total == 0 {
                    action.to_owned()
                } else {
                    format!(
                        "{action} {:.1} / {:.1} MB",
                        received as f64 / 1_000_000.,
                        total as f64 / 1_000_000.
                    )
                };
                row = row.child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(div().text_sm().child(message))
                        .child(
                            Button::new("cancel-model")
                                .outline()
                                .label(self.tr("Hủy tải", "Cancel download"))
                                .disabled(cancel || phase == models::FINISHING)
                                .on_click(cx.listener(|state, _, _, cx| {
                                    if let Some((_, progress)) = &state.model_install {
                                        progress.cancelled.store(true, Ordering::Relaxed);
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }
            view = view.child(row);
        }
        let view = view.child(div().text_sm().text_color(muted).child(self.tr(
            "Thư viện ONNX Runtime và SEA G2P được cài riêng. Xem README để biết cách thiết lập.",
            "ONNX Runtime and Turbo’s G2P library are installed separately. See the README.",
        )));
        let mut theme_buttons = h_flex().gap_2().flex_wrap();
        for (index, theme) in Appearance::ALL.into_iter().enumerate() {
            let button = Button::new(("settings-theme", index))
                .label(self.appearance_option(theme).1)
                .on_click(cx.listener(move |s, _, window, cx| s.set_appearance(theme, window, cx)));
            theme_buttons = theme_buttons.child(if self.appearance == theme {
                button.primary()
            } else {
                button.outline()
            });
        }
        let settings = v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Giao diện", "Appearance")),
            )
            .child(theme_buttons)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Ngôn ngữ", "Language")),
            )
            .child(
                h_flex().gap_2().flex_wrap().children(
                    [(false, "Tiếng Việt"), (true, "English")]
                        .into_iter()
                        .enumerate()
                        .map(|(index, (english, label))| {
                            let button = Button::new(("settings-language", index))
                                .label(label)
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.set_interface_language(english, cx);
                                }));
                            if self.english == english {
                                button.primary()
                            } else {
                                button.outline()
                            }
                        }),
                ),
            );
        #[cfg(all(windows, target_arch = "x86_64"))]
        let settings = settings.child(self.cuda_settings(cx));
        let settings = workspace::split(
            wide,
            4.,
            workspace::panel(
                "setup-preferences",
                self.tr("Cài đặt chung", "Preferences"),
                settings,
                cx,
            ),
            workspace::panel(
                "setup-content",
                self.tr("Bộ máy & giọng đọc", "Engines and voices"),
                view,
                cx,
            ),
        );
        v_flex()
            .gap_3()
            .child(tabs)
            .child(settings)
            .into_any_element()
    }

    fn remove_model(&mut self, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.model_remove || self.model_install.is_some() {
            return;
        }
        let (Some(store), Some(worker)) = (self.store.as_ref(), self.worker.clone()) else {
            return;
        };
        let Ok(roots) = models::Roots::from_env(store.root().to_owned()) else {
            return;
        };
        if !roots.managed_pack(engine).can_remove() {
            return;
        }
        self.model_remove = true;
        // Prevent a generation queued from another page from reopening this pack
        // between eviction and removal. The reader remains usable after removal.
        self.busy = true;
        let title = format!("{} {}?", self.tr("Xóa bộ máy", "Remove"), engine.label());
        let confirm = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(self.tr(
                "Bản thu và mô hình riêng không bị xóa.",
                "Takes and externally managed models are kept.",
            )),
            &[self.tr("Hủy", "Cancel"), self.tr("Xóa", "Remove")],
            cx,
        );
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                if confirm.await != Ok(1) {
                    return Ok::<_, anyhow::Error>(false);
                }
                worker
                    .evict()?
                    .await
                    .map_err(|_| anyhow!("The synthesis worker stopped"))?;
                cx.background_executor()
                    .spawn(async move { models::remove_managed(&roots, engine) })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |state, cx| {
                state.busy = false;
                state.model_remove = false;
                match result {
                    Ok(true) => {
                        state.message =
                            Some(state.tr("Đã xóa bộ máy.", "Model pack removed.").into())
                    }
                    Ok(false) => {}
                    Err(error) => state.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn download_model(&mut self, engine: Engine, cx: &mut Context<Self>) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        if self.busy || self.model_install.is_some() || self.model_remove {
            return;
        }
        let Ok(roots) = models::Roots::from_env(store.root().to_owned()) else {
            return;
        };
        if roots.resolve(engine).0 != models::Source::Missing
            || roots.managed_pack(engine) != models::ManagedPack::Vacant
        {
            return;
        }
        let progress = Arc::new(models::Progress::default());
        self.model_install = Some((engine, progress.clone()));
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { models::install(&roots, engine, &progress) })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.model_install = None;
                state.message = Some(match result {
                    Ok(_) => format!(
                        "{}: {}",
                        state.tr("Đã cài bộ máy", "Model installed"),
                        engine.label()
                    ),
                    Err(error) => format!("{error:#}"),
                });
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
                    .update(cx, |state, cx| {
                        if state.model_install.is_none() {
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(all(test, windows, feature = "ui-smoke"))]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    #[ignore = "requires scratch app data, a Turbo-only VIE_MODELS_DIR and runtime paths"]
    fn setup_and_engine_picker_respect_model_availability() -> Result<()> {
        assert!(std::env::var_os("VIE_DESKTOP_DATA_DIR").is_some());
        let store = TakeStore::open()?;
        let roots = models::Roots::from_env(store.root().to_owned())?;
        assert_eq!(roots.resolve(Engine::Turbo).0, models::Source::Configured);
        assert_eq!(roots.resolve(Engine::Kokoro).0, models::Source::Missing);
        assert!(roots.readiness_issue(Engine::Turbo).is_none());
        Preferences {
            engine: Engine::Kokoro,
            ..Preferences::default()
        }
        .write(store.root())?;

        let supertonic = roots.managed(Engine::Supertonic);
        let model = supertonic.join(Engine::Supertonic.required_model_file());
        std::fs::create_dir_all(model.parent().unwrap())?;
        std::fs::write(model, b"fixture")?;
        std::fs::write(
            supertonic.join(".vie-pack-v1"),
            Engine::Supertonic.model_id(),
        )?;

        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            Some("Setup model actions test"),
            gpui_kit::platform::current_platform(true).text_system(),
        );
        let (window, studio) = app.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(1240.), px(1000.)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut studio = Studio::new(window, cx);
                        studio.page = Page::Setup;
                        studio
                    })
                },
            )
            .unwrap()
        });
        app.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(studio.read(cx).engine, Engine::Turbo);
            let index = |engine| Engine::ALL.iter().position(|&e| e == engine).unwrap();
            assert!(
                window
                    .try_find(("remove-model", index(Engine::Turbo)))
                    .is_none()
            );
            assert_ne!(
                window
                    .find(("download-model", index(Engine::Kokoro)))
                    .disabled(),
                Some(true)
            );
            assert_ne!(
                window
                    .find(("remove-model", index(Engine::Supertonic)))
                    .disabled(),
                Some(true)
            );
            window.click("toggle-engine", cx);
        })
        .unwrap();
        app.simulate_keystrokes(window, "down down enter");
        app.run_until_parked();
        app.read(|cx| assert_eq!(studio.read(cx).engine, Engine::Supertonic));

        app.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(("page", Page::Studio as usize), cx);
            window.click("toggle-engine", cx);
        })
        .unwrap();
        app.simulate_keystrokes(window, "down down down enter");
        app.run_until_parked();
        app.read(|cx| assert!(studio.read(cx).page == Page::Setup));
        Ok(())
    }
}
