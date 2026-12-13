use super::*;
use gpui_kit::component::{WindowExt as _, input::Input, progress::Progress};

impl Studio {
    pub(super) fn dub_source_name(&self) -> Option<String> {
        if let Some(title) = &self.library.title {
            return Some(title.clone());
        }
        self.dub_source
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
    }

    pub(super) fn dub_video_preview(&self) -> impl IntoElement + use<> {
        let mut preview = div()
            .flex()
            .items_center()
            .justify_center()
            .size_full()
            .bg(rgb(0x111520))
            .text_color(rgb(0xf5f5f5));
        if let Some(frame) = &self.dub_player.frame {
            return preview.child(
                img(frame.clone())
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain),
            );
        }
        preview = match self.dub_preview.as_ref() {
            Some(Ok(frame)) => preview.child(
                img(frame.image())
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Contain),
            ),
            Some(Err(error)) => preview.child(div().p_4().text_sm().child(error.clone())),
            None if self.dub_preview_cancel.is_some() => {
                preview.child(self.tr("Đang tải khung hình…", "Loading video frame…"))
            }
            None => preview.child(self.tr("Chọn video nguồn", "Choose a source video")),
        };
        preview
    }

    pub(super) fn video_source_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = self.dub_source_name().unwrap_or_else(|| {
            self.tr(
                "Không có video. Bạn vẫn có thể xuất âm thanh.",
                "No video selected. You can still export audio.",
            )
            .into()
        });
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(match self.dub_preview.as_ref() {
                        Some(Ok(frame)) => {
                            format!("{name} · {}", subtitles::stamp(frame.duration_ms))
                        }
                        _ => name,
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("dub-inspector-import-video")
                            .outline()
                            .disabled(
                                self.busy
                                    || self.dub_choosing
                                    || self.dub_download.is_some()
                                    || self.dub_transcribe.is_some(),
                            )
                            .label(self.tr("Nhập video nguồn…", "Import source video…"))
                            .on_click(
                                cx.listener(|s, _, window, cx| s.open_dub_import(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("clear-dub-source")
                            .ghost()
                            .label(self.tr("Bỏ video", "Clear video"))
                            .disabled(
                                self.busy
                                    || self.dub_choosing
                                    || self.dub_download.is_some()
                                    || self.dub_transcribe.is_some()
                                    || self.dub_source.is_none(),
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                if !s.save_video(cx) {
                                    return;
                                }
                                s.reset_dub_player(window, cx);
                                s.speakers = Default::default();
                                s.dub_source = None;
                                s.clear_dub_preview();
                                s.library.detach();
                                cx.notify();
                            })),
                    ),
            )
            .child(self.whisper_button(cx))
    }

    pub(super) fn whisper_button(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
        use ocr::Mode;
        let existing = !self.subtitle_text.read(cx).value().trim().is_empty();
        let mode = self.library.mode;
        let owner = cx.entity().downgrade();
        let labels = [
            (Mode::Whisper, self.tr("Chỉ Whisper", "Whisper only")),
            (Mode::Ocr, self.tr("Chỉ OCR", "OCR only")),
            (Mode::Combined, "Whisper + OCR"),
            (Mode::Vision, "Whisper + OCR + Vision AI"),
        ];
        let label = labels.iter().find(|(m, _)| *m == mode).unwrap().1;
        let locked = self.video_locked();
        let ocr = mode != Mode::Whisper;
        let count = self.library.evidence.len();
        let muted = cx.theme().muted_foreground;
        v_flex().gap_2()
            .child(div().font_semibold().child(self.tr("Cách tạo phụ đề","Extraction mode")))
            .child(Button::new("dub-extraction-mode").outline().dropdown_caret(true).label(label)
                .disabled(locked).dropdown_menu(move |mut menu,_,_|{
                    for (choice,name) in labels{
                        let weak=owner.clone();
                        menu=menu.item(PopupMenuItem::new(name).checked(choice==mode).on_click(move|_,_,cx|{
                            let _=weak.update(cx,|s,cx|{
                                s.library.mode=choice;
                                if choice==Mode::Vision{s.dub_translation_uses_api=true;}
                                s.save_video(cx);cx.notify();
                            });
                        }));
                    }
                    menu
                }))
            .child(Button::new("dub-transcribe").outline()
                .label(if existing && ocr{self.tr("Đọc chữ trên video","Scan screen text")}else{self.tr("Tạo phụ đề","Extract captions")})
                .disabled(locked || self.dub_source.is_none() || (existing && !ocr) || self.store.is_none())
                .on_click(cx.listener(|state,_,window,cx|state.transcribe_dub(window,cx))))
            .when(existing && !ocr,|el|el.child(div().text_sm().text_color(muted).child(self.tr("Xóa phụ đề để chạy lại Whisper.","Clear captions to run Whisper again."))))
            .when(ocr,|el|el.child(div().text_sm().text_color(muted).child(if existing{
                self.tr("Giữ phụ đề hiện có. Dùng chữ trên video khi dịch và duyệt bằng AI.","Keeps existing captions. AI translation and review can use screen text.")
            }else if mode==Mode::Ocr{
                self.tr("Đọc phụ đề ở giữa phía dưới video. Hỗ trợ tiếng Trung và Anh.","Reads bottom-center captions in Chinese and English.")
            }else{self.tr("Whisper giữ lời thoại. OCR bổ sung ngữ cảnh cho AI.","Whisper supplies dialogue. OCR adds context for AI.")})))
            .when(ocr && count>0,|el|el.child(div().text_sm().child(format!("{} {count}",self.tr("Dòng OCR đã lưu:","Cached OCR lines:")))))
            .when(mode==Mode::Vision,|el|el.child(div().text_sm().child(self.tr("Khi dịch hoặc duyệt bằng AI, gửi tối đa 2 ảnh mỗi 12 câu đến nhà cung cấp AI. Chỉ áp dụng trong phiên này.","AI translation and review send up to 2 frames per 12 cues to your AI route. This session only."))))
    }

    pub(super) fn whisper_progress(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        self.dub_transcribe.as_ref().map(|progress| {
            let label = if progress.cancelled.load(Ordering::Relaxed) {
                self.tr("Đang hủy…", "Cancelling…")
            } else {
                match progress.phase.load(Ordering::Relaxed) {
                    speech::OCR => self.tr("Đang đọc chữ trên video…", "Reading screen text…"),
                    speech::TRANSFERRING => self.tr("Đang tải mô hình…", "Downloading model…"),
                    speech::DETECTING if progress.percent() == Some(0) => {
                        self.tr("Đang tìm đoạn có lời thoại…", "Finding speech segments…")
                    }
                    speech::DETECTING => self.tr("Phân tích giọng…", "Detecting speakers…"),
                    speech::EXTRACTING => self.tr("Đang chuẩn bị âm thanh…", "Preparing audio…"),
                    speech::TRANSCRIBING => self.tr("Đang tạo phụ đề…", "Transcribing…"),
                    _ => self.tr(
                        "Đang kiểm tra video và mô hình…",
                        "Checking the video and model…",
                    ),
                }
            };
            let percent = progress
                .percent()
                .filter(|v| *v != 0 || progress.phase.load(Ordering::Relaxed) != speech::DETECTING);
            let label = if matches!(
                progress.phase.load(Ordering::Relaxed),
                speech::DETECTING | speech::TRANSCRIBING | speech::OCR
            ) {
                format!("{} · {}", progress.device(), label)
            } else {
                label.to_owned()
            };
            v_flex()
                .gap_2()
                .child(div().text_sm().child(
                    percent.map_or_else(|| label.to_owned(), |value| format!("{label} {value}%")),
                ))
                .children(percent.map(|value| {
                    Progress::new("whisper-progress")
                        .value(f32::from(value))
                        .accessibility_label(self.tr("Tiến độ Whisper", "Whisper progress"))
                }))
                .child(
                    Button::new("whisper-cancel")
                        .outline()
                        .label(self.tr("Hủy", "Cancel"))
                        .disabled(progress.cancelled.load(Ordering::Relaxed))
                        .on_click(cx.listener(|state, _, _, cx| {
                            if let Some(progress) = &state.dub_transcribe {
                                progress.cancelled.store(true, Ordering::Relaxed);
                                cx.notify();
                            }
                        })),
                )
        })
    }

    fn transcribe_dub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.library.mode;
        let initial = self.subtitle_text.read(cx).value();
        let existing = !initial.trim().is_empty();
        if self.video_locked() || (existing && mode == ocr::Mode::Whisper) {
            return;
        }
        let (Some(video), Some(store)) = (self.dub_source.clone(), self.store.as_ref()) else {
            return;
        };
        let root = store.root().to_owned();

        let progress = Arc::new(speech::Progress::new(!self.whisper_cpu));
        self.dub_transcribe = Some(progress.clone());
        self.message = None;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let worker_progress = progress.clone();
            let job = cx
                .background_executor()
                .spawn(async move { ocr::run(mode, existing, &video, &root, &worker_progress) });
            let result = job.await;
            let _ = this.update_in(cx, |state, window, cx| {
                state.dub_transcribe = None;
                if progress.cancelled.load(Ordering::Relaxed) {
                    state.message = Some(
                        state
                            .tr("Đã hủy tạo phụ đề.", "Transcription cancelled.")
                            .into(),
                    );
                } else {
                    match result {
                        Ok(output)
                            if state.subtitle_cue_draft.is_none()
                                && state.subtitle_text.read(cx).value() == initial =>
                        {
                            state.library.evidence = output.evidence;
                            let count = state.library.evidence.len();
                            if count > 0 && state.ai_profiles.has_selection() {
                                state.dub_translation_uses_api = true;
                            }
                            if let Some(transcript) = output.transcript {
                                let text = subtitles::srt(&transcript.cues);
                                state
                                    .subtitle_text
                                    .update(cx, |input, cx| input.set_value(text, window, cx));
                                state.subtitle_show_source = false;
                                state.dub_original_transcript = None;
                                state.dub_reviewed_text = None;
                                state.dub_caption_language =
                                    (transcript.language != "auto").then_some(transcript.language);
                                state.dub_inspector = subtitles_view::DubInspector::Transcript;
                                if state
                                    .selected
                                    .as_ref()
                                    .is_some_and(|take| take.has_subtitles)
                                {
                                    state.stop_dub_player(window);
                                    state.playback = None;
                                    state.selected = None;
                                    state.refresh_dub_take();
                                }
                            }
                            state.message = Some(output.warning.unwrap_or_else(|| {
                                if mode == ocr::Mode::Whisper {
                                    state
                                        .tr("Đã tạo phụ đề.", "Transcription complete.")
                                        .to_string()
                                } else {
                                    format!("{} {count}", state.tr("Dòng OCR:", "OCR lines:"))
                                }
                            }));
                            state.save_video(cx);
                        }
                        Ok(_) => {
                            state.message = Some(
                                state
                                    .tr(
                                        "Phụ đề đã thay đổi khi đang xử lý.",
                                        "Subtitles changed during extraction.",
                                    )
                                    .into(),
                            )
                        }
                        Err(error) => state.message = Some(format!("{error:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();

        self.watch_speech(cx);
    }
    pub(super) fn watch_speech(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                if !this
                    .update(cx, |state, cx| {
                        if state.dub_transcribe.is_none() {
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

    pub(super) fn open_dub_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.dub_choosing
            || self.dub_download.is_some()
            || self.dub_transcribe.is_some()
        {
            return;
        }
        self.message = None;
        let studio = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let Some(studio) = studio.upgrade() else {
                return dialog;
            };
            studio.update(cx, |state, cx| {
                let pending = state.dub_choosing
                    || state.dub_download.is_some()
                    || state.dub_transcribe.is_some();
                dialog
                    .title(state.tr("Nhập video", "Import video"))
                    .width(px(480.))
                    .overlay_closable(!pending)
                    .keyboard(!pending)
                    .close_button(!pending)
                    .child(state.dub_import_form(cx))
            })
        });
    }

    fn dub_import_form(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pending = self.busy
            || self.dub_choosing
            || self.dub_download.is_some()
            || self.dub_transcribe.is_some();
        let border = cx.theme().border;
        let muted = cx.theme().muted;
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .id("dub-video-drop-zone")
                    .items_center()
                    .gap_2()
                    .p_4()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .when(!pending, |zone| {
                        zone.drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(muted))
                            .on_drop(cx.listener(|state, paths: &ExternalPaths, window, cx| {
                                if state.busy
                                    || state.dub_choosing
                                    || state.dub_download.is_some()
                                    || state.dub_transcribe.is_some()
                                {
                                    return;
                                }
                                match paths.paths() {
                                    [path] => state.use_local_dub_source(path.clone(), window, cx),
                                    _ => {
                                        state.message = Some(
                                            state
                                                .tr(
                                                    "Hãy thả một tệp video.",
                                                    "Drop one video file.",
                                                )
                                                .into(),
                                        );
                                        window.refresh();
                                        cx.notify();
                                    }
                                }
                            }))
                    })
                    .child(div().font_semibold().child(self.tr(
                        "Thả video MP4 hoặc MOV vào đây",
                        "Drop an MP4 or MOV video here",
                    )))
                    .child(
                        Button::new("choose-dub-source")
                            .outline()
                            .label(self.tr("Chọn tệp…", "Browse files…"))
                            .disabled(pending)
                            .on_click(cx.listener(|state, _, window, cx| {
                                state.choose_dub_source(window, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Liên kết YouTube hoặc Douyin", "YouTube or Douyin link")),
            )
            .child(Input::new(&self.dub_link).disabled(
                self.busy
                    || self.dub_choosing
                    || self.dub_download.is_some()
                    || self.dub_transcribe.is_some(),
            ))
            .child(
                Button::new("dub-cookies")
                    .ghost()
                    .label(if self.dub_douyin_cookies.is_some() {
                        self.tr("Bỏ tệp cookie Douyin", "Clear Douyin cookies file")
                    } else {
                        self.tr(
                            "Tệp cookie Douyin (tùy chọn)…",
                            "Douyin cookies file (optional)…",
                        )
                    })
                    .disabled(
                        self.busy
                            || self.dub_choosing
                            || self.dub_download.is_some()
                            || self.dub_transcribe.is_some(),
                    )
                    .on_click(cx.listener(|state, _, window, cx| {
                        if state.dub_douyin_cookies.take().is_some() {
                            window.refresh();
                            cx.notify();
                        } else {
                            state.choose_dub_cookies(window, cx);
                        }
                    })),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("dub-download-link")
                            .primary()
                            .label(
                                if self.dub_download.is_some() || self.dub_transcribe.is_some() {
                                    self.tr("Đang tải video…", "Downloading video…")
                                } else {
                                    self.tr("Tải YouTube / Douyin", "Download YouTube / Douyin")
                                },
                            )
                            .disabled(
                                self.busy
                                    || self.dub_choosing
                                    || self.dub_download.is_some()
                                    || self.dub_transcribe.is_some(),
                            )
                            .on_click(cx.listener(|state, _, window, cx| {
                                state.download_dub_source(window, cx)
                            })),
                    )
                    .children(self.dub_download.as_ref().map(|download| {
                        Button::new("dub-download-cancel")
                            .ghost()
                            .label(self.tr("Hủy tải", "Cancel download"))
                            .disabled(download.cancelled.load(Ordering::Relaxed))
                            .on_click(cx.listener(|state, _, window, cx| {
                                if let Some(download) = &state.dub_download {
                                    download.cancelled.store(true, Ordering::Relaxed);
                                    window.refresh();
                                    cx.notify();
                                }
                            }))
                    })),
            )
            .children(self.dub_download.as_ref().map(|download| {
                let percent = download.percent();
                let cancelled = download.cancelled.load(Ordering::Relaxed);
                let loading_transcript = download.loading_transcript.load(Ordering::Relaxed);
                let label = if cancelled {
                    self.tr("Đang hủy…", "Cancelling…")
                } else if loading_transcript {
                    self.tr("Đang lấy phụ đề YouTube…", "Fetching YouTube transcript…")
                } else if percent == Some(100) {
                    self.tr("Đang hoàn tất…", "Finishing…")
                } else if percent.is_some() {
                    self.tr("Đang tải video…", "Downloading video…")
                } else {
                    self.tr("Đang kết nối…", "Connecting…")
                };
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .text_sm()
                            .child(label)
                            .children(percent.map(|percent| format!("{percent}%"))),
                    )
                    .child(
                        Progress::new("dub-download-progress")
                            .accessibility_label(
                                self.tr("Tiến độ tải video", "Video download progress"),
                            )
                            .loading(percent.is_none() && !cancelled)
                            .value(f32::from(percent.unwrap_or_default())),
                    )
            }))
            .children(
                self.message
                    .as_ref()
                    .map(|message| div().text_sm().child(message.clone())),
            )
    }

    fn download_dub_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.dub_choosing
            || self.dub_download.is_some()
            || self.dub_transcribe.is_some()
        {
            return;
        }
        let url = match dubbing::video_link(&self.dub_link.read(cx).value()) {
            Ok(url) => url,
            Err(error) => {
                self.message = Some(format!("{error:#}"));
                window.refresh();
                cx.notify();
                return;
            }
        };
        let download = Arc::new(dubbing::DownloadProgress::default());
        let cookies = self.dub_douyin_cookies.clone();
        let Some(store) = &self.store else { return };
        let downloads = store.root().join("Dubbing/downloads");
        let import_transcript = self.library.visible
            || self.dub_source.is_some()
            || (self.subtitle_cue_draft.is_none()
                && self.subtitle_text.read(cx).value().trim().is_empty());
        self.dub_download = Some(download.clone());
        self.message = None;
        window.refresh();
        cx.notify();
        let watched = download.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut displayed = (None, false);
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let current = (
                    watched.percent(),
                    watched.loading_transcript.load(Ordering::Relaxed),
                );
                let active = this
                    .update_in(cx, |state, window, _| {
                        let active = state
                            .dub_download
                            .as_ref()
                            .is_some_and(|job| Arc::ptr_eq(job, &watched));
                        if active && displayed != current {
                            window.refresh();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
                displayed = current;
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let task_progress = download.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    dubbing::download(
                        url,
                        cookies.as_deref(),
                        import_transcript,
                        &task_progress,
                        &downloads,
                    )
                })
                .await;
            let _ = this.update_in(cx, |state, window, cx| {
                state.dub_download = None;
                if download.cancelled.load(Ordering::Relaxed) {
                    state.message = Some(
                        state
                            .tr("Đã hủy tải video.", "Video download cancelled.")
                            .into(),
                    );
                } else {
                    match result {
                        Ok(video) => {
                            if !state.open_video(video.path, video.title, window, cx) {
                                return;
                            }
                            match video.transcript {
                                Ok(Some(transcript))
                                    if state.subtitle_cue_draft.is_none()
                                        && state
                                            .subtitle_text
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .is_empty() =>
                                {
                                    let text = subtitles::srt(&transcript.cues);
                                    state
                                        .subtitle_text
                                        .update(cx, |input, cx| input.set_value(text, window, cx));
                                    state.subtitle_show_source = false;
                                    state.dub_inspector = subtitles_view::DubInspector::Transcript;
                                    state.dub_caption_language = Some(transcript.language);
                                    state.message = Some(format!(
                                        "{} {}",
                                        state.tr(
                                            "Đã nhập số câu từ YouTube:",
                                            "YouTube transcript cues imported:"
                                        ),
                                        transcript.cues.len()
                                    ));
                                }
                                Err(error) => {
                                    let notice = state.tr(
                                        "Đã nhập video. Không lấy được phụ đề YouTube.",
                                        "Video imported. Could not fetch the YouTube transcript.",
                                    );
                                    state.message = Some(format!("{notice} {error:#}"));
                                }
                                _ => {}
                            }
                            state.save_video(cx);
                            window.close_dialog(cx);
                        }
                        Err(error) => state.message = Some(format!("{error:#}")),
                    }
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_dub_cookies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                self.tr(
                    "Chọn tệp cookies.txt của Douyin",
                    "Choose a Douyin cookies.txt file",
                )
                .into(),
            ),
        });
        self.dub_choosing = true;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = picker
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = this.update_in(cx, |state, window, cx| {
                state.dub_choosing = false;
                match result {
                    Ok(Some(paths)) => {
                        state.dub_douyin_cookies = paths.into_iter().next();
                        state.message = None;
                    }
                    Ok(None) => {}
                    Err(error) => state.message = Some(format!("{error:#}")),
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_dub_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.dub_choosing
            || self.dub_download.is_some()
            || self.dub_transcribe.is_some()
        {
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                self.tr("Chọn video MP4 hoặc MOV", "Choose an MP4 or MOV video")
                    .into(),
            ),
        });
        self.dub_choosing = true;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = picker
                .await
                .map_err(anyhow::Error::from)
                .and_then(|paths| paths)
                .map(|paths| paths.and_then(|files| files.into_iter().next()));
            let _ = this.update_in(cx, |s, window, cx| {
                s.dub_choosing = false;
                match result {
                    Ok(Some(path)) => s.use_local_dub_source(path, window, cx),
                    Err(error) => s.message = Some(format!("{error:#}")),
                    Ok(None) => {}
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
    }

    fn use_local_dub_source(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if path.is_file()
            && path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("mov")
            })
        {
            if !self.open_video(path, String::new(), window, cx) {
                return;
            }
            window.close_dialog(cx);
        } else {
            self.message = Some(
                self.tr("Hãy chọn tệp MP4 hoặc MOV.", "Choose an MP4 or MOV file.")
                    .into(),
            );
        }
        window.refresh();
        cx.notify();
    }

    pub(super) fn clear_dub_preview(&mut self) {
        if let Some(cancel) = self.dub_preview_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.dub_preview = None;
    }

    pub(super) fn load_dub_preview(&mut self, at_ms: u64, cx: &mut Context<Self>) {
        let Some(video) = self.dub_source.clone() else {
            return;
        };
        if let Some(cancel) = self.dub_preview_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.dub_preview_cancel = Some(cancel.clone());
        let thumbnail = self.thumbnail_path();

        cx.spawn(async move |this, cx| {
            let task_cancel = cancel.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let frame = dubbing::preview(&video, at_ms, &task_cancel)?;
                    if let Some(path) = thumbnail
                        && !path.exists()
                    {
                        let _ = std::fs::copy(frame.image(), path);
                    }
                    Ok::<_, anyhow::Error>(frame)
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                if state
                    .dub_preview_cancel
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &cancel))
                {
                    state.dub_preview_cancel = None;
                    if state.library.visible {
                        state.refresh_cards();
                    }
                    state.dub_preview = Some(result.map_err(|error| format!("{error:#}")));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn video_export_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let current = self.selected.as_ref().filter(|t| t.has_subtitles);
        let hint = if let Some(take) = current {
            format!(
                "{}: “{}” · {:.1} s",
                self.tr("Bản đang chọn", "Selected take"),
                take.excerpt,
                take.duration
            )
        } else {
            self.tr(
                "Tạo hoặc chọn một bản lồng tiếng trong Lịch sử.",
                "Generate audio or select a subtitle take in History.",
            )
            .into()
        };
        v_flex().gap_2()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Chọn MP4/MOV để thay âm gốc bằng bản đang chọn và thêm phụ đề có thể bật/tắt. Giữ khung hình cuối nếu lời thoại dài hơn. Cần FFmpeg và ffprobe.",
                "Choose an MP4/MOV to replace its audio with the selected take and add selectable captions. If speech runs longer, the last frame holds. Requires FFmpeg and ffprobe.",
            )))
            .child(div().text_sm().text_color(muted).child(hint))
            .when(current.is_some(), |panel| panel.child(h_flex().gap_2().flex_wrap()
                .child(Button::new("dub-export-wav").outline()
                    .label(self.tr("Xuất WAV", "Export WAV"))
                    .on_click(cx.listener(|state, _, _, cx| state.export(false, cx))))
                .child(self.export_mp3_button(cx))
                .child(Button::new("dub-export-srt").outline()
                    .label(self.tr("Xuất SRT", "Export SRT"))
                    .on_click(cx.listener(|state, _, _, cx| state.export(true, cx))))))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("video-export").outline()
                    .label(if self.video_export.is_some() { self.tr("Đang xuất video…", "Exporting video…") }
                        else if self.dub_source.is_some() { self.tr("Xuất MP4…", "Export MP4…") }
                        else { self.tr("Chọn video và xuất MP4…", "Choose video and export MP4…") })
                    .disabled(self.busy || self.dub_choosing || self.dub_download.is_some() || self.dub_transcribe.is_some() || self.deleting || current.is_none() || self.store.is_none())
                    .on_click(cx.listener(|s, _, _, cx| s.export_dubbed_video(cx))))
                .child(Button::new("video-stop").ghost().label(self.tr("Dừng xuất", "Cancel video export"))
                    .disabled(self.video_export.as_ref().is_none_or(|c| c.load(Ordering::Relaxed)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(cancel) = &s.video_export { cancel.store(true, Ordering::Relaxed); }
                        cx.notify();
                    }))))
    }

    fn export_dubbed_video(&mut self, cx: &mut Context<Self>) {
        if self.busy
            || self.deleting
            || self.dub_download.is_some()
            || self.dub_transcribe.is_some()
        {
            return;
        }
        let Some(take) = self.selected.as_ref().filter(|t| t.has_subtitles) else {
            return;
        };
        let Some(store) = &self.store else {
            return;
        };
        let wav = store.wav(take);
        let captions = store.subtitle_file(take);
        let selected_video = self.dub_source.clone();
        let picker = selected_video.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(
                    self.tr("Chọn video MP4 hoặc MOV", "Choose an MP4 or MOV video")
                        .into(),
                ),
            })
        });
        let cancel = Arc::new(AtomicBool::new(false));
        self.video_export = Some(cancel.clone());
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let video = if let Some(video) = selected_video {
                    video
                } else if let Some(picker) = picker {
                    let Some(video) = picker.await??.and_then(|paths| paths.into_iter().next())
                    else {
                        return Ok::<_, anyhow::Error>(None);
                    };
                    video
                } else {
                    return Ok(None);
                };
                media::check(&cancel)?;
                let suggested = video
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("{s}-dubbed.mp4"))
                    .unwrap_or_else(|| String::from("vie-dubbed.mp4"));
                let parent = video
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(PathBuf::from)
                    .or_else(dirs::video_dir)
                    .unwrap_or_else(std::env::temp_dir);
                let dest_picker = this.update(cx, |_, cx| {
                    cx.prompt_for_new_path(&parent, Some(&suggested))
                })?;
                let Some(destination) = dest_picker.await?? else {
                    return Ok(None);
                };
                let destination = if destination.extension().is_none() {
                    destination.with_extension("mp4")
                } else {
                    destination
                };
                let path = destination.clone();
                cx.background_executor()
                    .spawn(async move { dubbing::export(&video, &wav, &captions, &path, &cancel) })
                    .await?;
                Ok(Some(destination))
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.video_export = None;
                s.busy = false;
                s.message = match result {
                    Ok(Some(path)) => Some(format!(
                        "{}: {}",
                        s.tr("Đã xuất video lồng tiếng", "Dubbed video exported"),
                        path.display()
                    )),
                    Ok(None) => None,
                    Err(error) => Some(format!("{error:#}")),
                };
                cx.notify();
            });
        })
        .detach();
    }
}
