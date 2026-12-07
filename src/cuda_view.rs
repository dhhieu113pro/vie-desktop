use super::*;

impl Studio {
    fn cuda_restart_required(&self) -> bool {
        self.prefer_gpu
            && backend::inference_runtime_initialized()
            && runtime_privacy::can_select_managed_cuda()
            && self
                .store
                .as_ref()
                .is_some_and(|store| cuda_runtime::installed(store.root()).is_some())
    }

    pub(super) fn cuda_settings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let installed = self
            .store
            .as_ref()
            .and_then(|store| cuda_runtime::installed(store.root()));
        let ort_path = std::env::var_os("ORT_DYLIB_PATH");
        let selected = installed.as_ref().is_some_and(|dir| {
            ort_path.as_deref() == Some(dir.join("onnxruntime.dll").as_os_str())
        });
        let status = if self.worker.is_some() && self.prefer_gpu != cuda_runtime::prefers_gpu() {
            self.tr(
                "Đang đổi thiết bị tạo giọng…",
                "Switching inference device…",
            )
        } else if self.prefer_gpu && self.engine == Engine::Kokoro {
            self.tr(
                "Kokoro dùng CPU trong phiên bản này.",
                "Kokoro uses CPU in this build.",
            )
        } else if self.cuda_restart_required() {
            self.tr(
                "Mở lại Vie Voices một lần để nạp CUDA vừa cài.",
                "Restart Vie Voices once to load the newly installed CUDA runtime.",
            )
        } else if vie_core::OrtEnv::gpu_enabled() {
            self.tr("Đang dùng NVIDIA CUDA.", "Using NVIDIA CUDA.")
        } else if self.prefer_gpu && installed.is_some() && !cuda_runtime::provider_checked() {
            self.tr(
                "Vie sẽ kiểm tra CUDA khi tạo giọng đọc.",
                "Vie will check CUDA when speech generation starts.",
            )
        } else if selected && self.prefer_gpu {
            self.tr(
                "Không dùng được CUDA. Đang dùng CPU.",
                "CUDA unavailable. Using CPU.",
            )
        } else {
            self.tr("Đang dùng CPU.", "Using CPU.")
        };

        let mut controls = h_flex().gap_2().flex_wrap();
        for (prefer_gpu, label) in [(true, self.tr("Ưu tiên GPU", "Prefer GPU")), (false, "CPU")]
        {
            let button = Button::new(("inference-device", u32::from(prefer_gpu)))
                .label(label)
                .on_click(cx.listener(move |state, _, _, cx| {
                    state.change_inference_device(prefer_gpu, cx);
                }));
            controls = controls.child(if self.prefer_gpu == prefer_gpu {
                button.primary()
            } else {
                button.outline()
            });
        }
        let muted = cx.theme().muted_foreground;
        let mut section = v_flex()
            .gap_2()
            .pt_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Thiết bị tạo giọng", "Inference device")),
            )
            .child(controls)
            .child(div().text_sm().text_color(muted).child(status));
        if let Some(progress) = &self.cuda_install {
            let phase = progress.phase.load(Ordering::Relaxed);
            let cancelled = progress.cancelled.load(Ordering::Relaxed);
            let action = if cancelled {
                self.tr("Đang hủy…", "Cancelling…")
            } else {
                match phase {
                    models::EXTRACTING => self.tr("Đang giải nén CUDA…", "Extracting CUDA…"),
                    models::FINISHING => self.tr("Đang hoàn tất…", "Finishing…"),
                    _ => self.tr(
                        "Đang tải và kiểm tra CUDA…",
                        "Downloading and verifying CUDA…",
                    ),
                }
            };
            let total = progress.total.load(Ordering::Relaxed);
            let received = progress.received.load(Ordering::Relaxed);
            let status = if total == 0 {
                action.to_owned()
            } else {
                format!(
                    "{action} {:.0} / {:.0} MB",
                    received as f64 / 1e6,
                    total as f64 / 1e6
                )
            };
            section = section.child(div().text_sm().child(status)).child(
                Button::new("cancel-cuda-download")
                    .outline()
                    .label(self.tr("Hủy tải CUDA", "Cancel CUDA download"))
                    .disabled(cancelled || phase == models::FINISHING)
                    .on_click(cx.listener(|state, _, _, cx| {
                        if let Some(progress) = &state.cuda_install {
                            progress.cancelled.store(true, Ordering::Relaxed);
                        }
                        cx.notify();
                    })),
            );
        } else if installed.is_none() && !cuda_runtime::cuda_available() {
            section = section
                .child(div().text_sm().text_color(muted).child(self.tr(
                    "Tùy chọn cho GPU NVIDIA trên Windows. Dung lượng tải khoảng 1,34 GB.",
                    "Optional for NVIDIA GPUs on Windows. About 1.34 GB to download.",
                )))
                .child(
                    Button::new("download-cuda")
                        .outline()
                        .label(self.tr("Tải hỗ trợ CUDA", "Download CUDA support"))
                        .disabled(self.store.is_none())
                        .on_click(cx.listener(|state, _, _, cx| state.download_cuda(cx))),
                );
        }
        section
    }

    fn change_inference_device(&mut self, prefer_gpu: bool, cx: &mut Context<Self>) {
        if self.prefer_gpu == prefer_gpu {
            return;
        }
        let changed = match self
            .worker
            .as_ref()
            .map(|worker| worker.set_inference_device(prefer_gpu))
        {
            Some(Ok(changed)) => Some(changed),
            Some(Err(error)) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
            None => None,
        };
        self.prefer_gpu = prefer_gpu;
        self.save_preferences();
        cx.notify();
        if let Some(changed) = changed {
            cx.spawn(async move |this, cx| {
                let _ = changed.await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    fn download_cuda(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.store.as_ref().filter(|_| self.cuda_install.is_none()) else {
            return;
        };
        let root = store.root().to_owned();
        let progress = Arc::new(models::Progress::default());
        self.cuda_install = Some(progress.clone());
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let task_progress = progress.clone();
            let result = cx
                .background_executor()
                .spawn(async move { cuda_runtime::install(&root, &task_progress) })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.cuda_install = None;
                state.message = Some(match result {
                    Ok(()) if state.cuda_restart_required() => state
                        .tr(
                            "Đã cài CUDA. Mở lại Vie Voices một lần để nạp CUDA.",
                            "CUDA installed. Restart Vie Voices once to load it.",
                        )
                        .into(),
                    Ok(()) => state.tr("Đã cài CUDA.", "CUDA installed.").into(),
                    Err(_) if progress.cancelled.load(Ordering::Relaxed) => state
                        .tr("Đã hủy tải CUDA.", "CUDA download cancelled.")
                        .into(),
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
                        if state.cuda_install.is_none() {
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
