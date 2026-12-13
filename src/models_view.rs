use super::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};

#[derive(Clone, Copy)]
enum SpeechTask {
    Synthesis,
    Whisper,
    Speakers,
}

impl Studio {
    fn device_picker(&self, task: SpeechTask, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (id, title, auto) = match task {
            SpeechTask::Synthesis => (
                "settings-compute-device",
                self.tr("Tổng hợp giọng", "Synthesis"),
                self.synthesis_auto,
            ),
            SpeechTask::Whisper => ("whisper-device", "Whisper", !self.whisper_cpu),
            SpeechTask::Speakers => (
                "speakers-device",
                self.tr("Người nói", "Speakers"),
                !self.speakers_cpu,
            ),
        };
        let automatic = self.tr("GPU tự động", "Auto GPU");
        let label = if auto { automatic } else { "CPU" };
        let studio = cx.entity().downgrade();
        let disabled = match task {
            SpeechTask::Synthesis => self.busy || self.cuda_checking || self.worker.is_none(),
            _ => self.dub_transcribe.is_some(),
        };
        Button::new(id)
            .outline()
            .dropdown_caret(true)
            .label(format!("{title} · {label}"))
            .disabled(disabled)
            .dropdown_menu(move |mut menu, _, _| {
                for (use_gpu, name) in [(true, automatic), (false, "CPU")] {
                    let owner = studio.clone();
                    menu = menu.item(PopupMenuItem::new(name).checked(use_gpu == auto).on_click(
                        move |_, _, cx| {
                            let _ = owner.update(cx, |s, cx| {
                                match task {
                                    SpeechTask::Synthesis => {
                                        return s.select_compute_device(use_gpu, cx);
                                    }
                                    SpeechTask::Whisper => s.whisper_cpu = !use_gpu,
                                    SpeechTask::Speakers => s.speakers_cpu = !use_gpu,
                                }
                                s.save_preferences();
                                cx.notify();
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn compute_device_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (whisper, speakers) = gpu_speech::installed();
        let mut fallback = Vec::new();
        if self.synthesis_auto && !self.cuda_checking && !backend::using_cuda() {
            fallback.push(self.tr("Tổng hợp giọng", "Synthesis"));
        }
        if !self.whisper_cpu && !whisper {
            fallback.push("Whisper");
        }
        if !self.speakers_cpu && !speakers {
            fallback.push(self.tr("Người nói", "Speakers"));
        }
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_2()
            .pt_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Thiết bị xử lý giọng nói", "Speech device")),
            )
            .child(self.device_picker(SpeechTask::Synthesis, cx))
            .child(self.device_picker(SpeechTask::Whisper, cx))
            .child(self.device_picker(SpeechTask::Speakers, cx))
            .child(div().text_sm().text_color(muted).child(self.tr(
                "GPU tự động ưu tiên CUDA. Nếu không dùng được, tác vụ đó sẽ dùng CPU.",
                "Auto GPU tries CUDA first. If it fails, only that task switches to CPU.",
            )))
            .when(self.cuda_checking, |v| {
                v.child(
                    div()
                        .text_sm()
                        .child(self.tr("Đang kiểm tra thiết bị…", "Checking device…")),
                )
            })
            .when(!fallback.is_empty(), |v| {
                v.child(div().text_sm().child(format!(
                    "{} · {}",
                    self.tr("Đang dùng CPU", "Using CPU"),
                    fallback.join(", ")
                )))
            })
            .children(self.cuda_error.as_ref().map(|error| {
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error.clone())
            }))
    }

    pub(super) fn select_compute_device(&mut self, cuda: bool, cx: &mut Context<Self>) {
        if self.busy
            || self.cuda_checking
            || (self.synthesis_auto == cuda
                && (!cuda || backend::using_cuda())
                && self.cuda_error.is_none())
        {
            return;
        }
        let Some(worker) = &self.worker else { return };
        self.audition.stop();
        self.cuda_error = None;
        let response = match worker.compute_device(cuda) {
            Ok(response) => response,
            Err(error) => {
                self.cuda_error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.cuda_checking = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = response
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|result| result);
            let _ = this.update(cx, |state, cx| {
                state.cuda_checking = false;
                match result {
                    Ok(()) => {
                        state.synthesis_auto = cuda;
                        state.save_preferences();
                    }
                    Err(error) => state.cuda_error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn setup(&mut self, wide: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let roots = self
            .store
            .as_ref()
            .and_then(|store| models::Roots::from_env(store.root().to_owned()).ok());
        let mut view = v_flex().gap_3()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Tải bộ máy và giọng chính thức. Văn bản và âm thanh vẫn ở trên máy.",
                "Install official engine and voice packs. Your scripts and audio stay on this computer.",
            )));
        if roots.as_ref().is_some_and(models::Roots::has_override) {
            view = view.child(div().text_sm().text_color(muted).child(self.tr(
                "Đang dùng VIE_MODELS_DIR. Bỏ biến này và khởi động lại để tải bản do Vie quản lý.",
                "VIE_MODELS_DIR is set. Unset it and restart to use app-managed packs.",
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
            let managed = roots
                .as_ref()
                .filter(|r| !r.has_override())
                .map(|r| r.managed_pack(engine));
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
                        .child(
                            Button::new(("download-model", index))
                                .primary()
                                .label(self.tr("Tải và cài đặt", "Download and install"))
                                .disabled(
                                    managed != Some(models::ManagedPack::Vacant)
                                        || self.busy
                                        || self.model_install.is_some()
                                        || self.model_remove
                                        || source != models::Source::Missing,
                                )
                                .on_click(cx.listener(move |state, _, _, cx| {
                                    state.download_model(engine, cx)
                                })),
                        ),
                );
            if managed.is_some_and(models::ManagedPack::can_remove) {
                row = row.child(
                    Button::new(("remove-model", index))
                        .outline()
                        .label(if damaged {
                            self.tr("Xóa bản tải bị lỗi", "Remove damaged pack")
                        } else {
                            self.tr("Xóa bản tải xuống", "Remove installed pack")
                        })
                        .disabled(
                            self.busy
                                || self.model_remove
                                || self.model_install.is_some()
                                || self.worker.is_none(),
                        )
                        .on_click(cx.listener(move |state, _, window, cx| {
                            state.remove_model(engine, window, cx)
                        })),
                );
            }
            if damaged {
                row = row.child(div().text_sm().text_color(muted).child(self.tr(
                    "Xóa bản tải bị lỗi để có thể tải lại.",
                    "Remove the damaged pack before downloading it again.",
                )));
            } else if managed == Some(models::ManagedPack::Blocked) {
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
        let settings = v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Giao diện", "Appearance")),
            )
            .child(h_flex().child(self.appearance_control("settings-theme", cx)))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Ngôn ngữ giao diện", "Interface language")),
            )
            .child(h_flex().child(self.interface_language_control("settings-language", false, cx)))
            .child(self.compute_device_controls(cx));
        workspace::split(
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
        )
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
        if roots.has_override() || !roots.managed_pack(engine).can_remove() {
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
        let roots = match models::Roots::from_env(store.root().to_owned()) {
            Ok(roots) if !roots.has_override() => roots,
            _ => return,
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
