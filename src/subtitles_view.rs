use super::*;

impl Studio {
    pub(super) fn subtitle_page(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let source = self.subtitle_text.read(cx).value();
        let parsed = subtitles::parse(&source);
        let count = parsed.as_ref().map_or(0, Vec::len);
        let enabled = !self.busy && count > 0 && self.worker.is_some() && self.store.is_some();
        let mut view = v_flex()
            .gap_4()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Dán hoặc mở SRT/WebVTT. Vie giữ mốc bắt đầu nếu có thể, dịch câu chồng nhau và xuất mốc thực tế.",
                "Paste or open SRT/WebVTT. Vie preserves start times where possible, shifts overlaps, and exports adjusted cues.",
            )))
            .child(Button::new("open-srt").outline().label(self.tr("Mở SRT/WebVTT…", "Open SRT/WebVTT…"))
                .on_click(cx.listener(|state, _, window, cx| state.import_srt(window, cx))))
            .child(Textarea::new(&self.subtitle_text).h(px(250.)))
            ;
        let mut controls = v_flex()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(format!(
                "{}: {count} · {}",
                self.tr("Câu phụ đề", "Cues"),
                self.engine.label()
            )))
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        Button::new("generate-srt")
                            .primary()
                            .label(self.tr("Tạo bản lồng tiếng", "Generate dubbed audio"))
                            .disabled(!enabled)
                            .on_click(cx.listener(|state, _, _, cx| state.run_srt(cx))),
                    )
                    .child(
                        Button::new("stop-srt")
                            .outline()
                            .label(self.tr("Dừng sau câu này", "Stop after this cue"))
                            .disabled(
                                self.subtitle_progress
                                    .as_ref()
                                    .is_none_or(|(p, _)| p.cancelled.load(Ordering::Relaxed)),
                            )
                            .on_click(cx.listener(|state, _, _, cx| {
                                if let Some((p, _)) = &state.subtitle_progress {
                                    p.cancelled.store(true, Ordering::Relaxed);
                                }
                                cx.notify();
                            })),
                    ),
            );
        if let Err(error) = parsed {
            view = view.child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(format!("{error:#}")),
            );
        }
        if let Some((p, total)) = &self.subtitle_progress {
            controls = controls.child(div().text_sm().child(format!(
                "{}: {} / {total}",
                self.tr("Đã tạo", "Rendered"),
                p.complete.load(Ordering::Relaxed)
            )));
        }
        let inspector = v_flex()
            .gap_3()
            .child(workspace::panel(
                "dub-voice-panel",
                self.tr("Giọng & tiến độ", "Voice and progress"),
                controls,
                cx,
            ))
            .child(workspace::panel(
                "dub-export-panel",
                self.tr("Xuất video", "Video export"),
                self.video_export_controls(cx),
                cx,
            ));
        let source = v_flex()
            .gap_3()
            .child(workspace::panel(
                "dub-source-panel",
                self.tr("Video nguồn", "Source video"),
                self.video_source_controls(cx),
                cx,
            ))
            .child(workspace::panel(
                "dub-cues-panel",
                self.tr("Phụ đề", "Subtitle cues"),
                view,
                cx,
            ));
        workspace::split(wide, 7., source, inspector)
    }

    fn import_srt(&mut self, window: &Window, cx: &mut Context<Self>) {
        let original = self.subtitle_text.read(cx).value();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.tr("Mở SRT", "Open subtitle file").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let Some(path) = picker.await??.and_then(|paths| paths.into_iter().next()) else {
                    return Ok::<_, anyhow::Error>(None);
                };
                let text = cx
                    .background_executor()
                    .spawn(async move {
                        let extension = path
                            .extension()
                            .and_then(|x| x.to_str())
                            .unwrap_or_default()
                            .to_ascii_lowercase();
                        if !matches!(extension.as_str(), "srt" | "vtt") {
                            anyhow::bail!("Choose an SRT or WebVTT file.");
                        }
                        let text = text_import::read_ext(&path, &extension)?;
                        if subtitles::parse(&text)?.is_empty() {
                            anyhow::bail!("This file has no subtitle cues.");
                        }
                        Ok::<_, anyhow::Error>(text)
                    })
                    .await?;
                Ok(Some(text))
            }
            .await;
            let _ =
                this.update_in(cx, |state, window, cx| {
                    match result {
                        Ok(Some(text)) if state.subtitle_text.read(cx).value() == original => {
                            state
                                .subtitle_text
                                .update(cx, |input, cx| input.set_value(text, window, cx));
                            state.message = None;
                        }
                        Ok(Some(_)) => state.message = Some(
                            state
                                .tr(
                                    "Phụ đề đã thay đổi. Hãy chọn lại tệp để thay thế.",
                                    "The subtitles changed. Choose the file again to replace them.",
                                )
                                .into(),
                        ),
                        Ok(None) => return,
                        Err(error) => state.message = Some(format!("{error:#}")),
                    }
                    cx.notify();
                });
        })
        .detach();
    }

    fn run_srt(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.store.is_none() {
            return;
        }
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        let source = self.subtitle_text.read(cx).value();
        let Ok(cues) = subtitles::parse(&source) else {
            return;
        };
        let Some(first) = cues.first() else {
            return;
        };
        let request = Request {
            engine: self.engine,
            voice: self.current_voice().to_owned(),
            language: Some(self.language.into()),
            speed: self.speed as f32 / 100.0,
            text: first.text.clone(),
        };
        let count = cues.len();
        let progress = Arc::new(dialogue::Progress::default());
        let receiver = match worker.subtitles(
            request,
            subtitles::Job {
                cues,
                progress: progress.clone(),
            },
            source.to_string(),
        ) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.subtitle_progress = Some((progress, count));
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = receiver
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|r| r);
            let _ = this.update(cx, |state, cx| {
                state.busy = false;
                state.subtitle_progress = None;
                match result {
                    Ok(take) => {
                        state.playback = None;
                        state.selected = Some(take.clone());
                        state.takes.insert(0, take);
                        state.message =
                            Some(state.tr("Đã lưu WAV và SRT.", "WAV and SRT saved.").into());
                    }
                    Err(error) => state.message = Some(format!("{error:#}")),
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
                    .update(cx, |state, cx| {
                        if state.subtitle_progress.is_none() {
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
