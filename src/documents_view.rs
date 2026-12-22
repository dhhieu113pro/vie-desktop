use super::*;
use anyhow::Context as _;
use gpui_kit::{HighlightStyle, StyledText};
use std::{collections::VecDeque, time::Duration};

impl ReadingRun {
    /// Samples the listener has yet to hear.
    fn unheard(&self) -> u64 {
        let waited = self.drained.map_or(Duration::ZERO, |at| at.elapsed());
        (self.delay.saturating_sub(waited).as_secs_f64() * f64::from(live_audio::RATE)) as u64
    }
}

pub(super) struct ReadingRun {
    token: Arc<()>,
    pending: VecDeque<(usize, String)>,
    request: Request,
    pub(super) preparing: bool,
    /// Sentence of the page where this section's audio starts.
    first: usize,
    /// Sentence to start this run's first section at.
    skip: usize,
    /// Sentence to restart at once the worker gives up this section.
    jump: Option<usize>,
    /// Sentence times of the section being read.
    times: studio::SentenceTimes,
    /// Samples heard so far from the live player.
    played: Arc<std::sync::atomic::AtomicU64>,
    /// Audio handed over but not yet audible.
    delay: Duration,
    /// When the section's last audio was handed over.
    drained: Option<std::time::Instant>,
    /// Tells the worker to give up on this run.
    stop: Arc<std::sync::atomic::AtomicBool>,
    /// The sentence last scrolled into view.
    shown: std::cell::Cell<Option<usize>>,
    cancelled: bool,
}

impl Studio {
    pub(super) fn document_page(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let active = self.document_run.is_some();
        let editing = self.document_editing;
        let changing = self.document_loading || self.document_saving;
        let can_navigate = !active && !editing && !changing;
        let mut view = v_flex()
            .gap_4()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Đọc PDF có văn bản, DOCX hoặc TXT ngay trên máy. PDF quét cần OCR trước.",
                "Read a text PDF, DOCX, or TXT locally. Scanned PDFs need OCR first.",
            )))
            .child(
                Button::new("open-document")
                    .outline()
                    .label(if self.document_loading {
                        self.tr("Đang mở…", "Opening…")
                    } else {
                        self.tr("Mở PDF, DOCX hoặc TXT…", "Open PDF, DOCX or TXT…")
                    })
                    .disabled(!can_navigate)
                    .on_click(cx.listener(|state, _, _, cx| state.open_document(None, cx))),
            );
        let Some(document) = &self.document else {
            return workspace::split(
                wide,
                5.,
                workspace::panel(
                    "document-source-panel",
                    self.tr("Đọc tài liệu", "Read a document"),
                    view,
                    cx,
                ),
                workspace::panel(
                    "document-text-panel",
                    self.tr("Nội dung", "Extracted text"),
                    div().text_sm().text_color(muted).child(self.tr(
                        "Mở tài liệu để xem văn bản ở đây.",
                        "Open a document to see its text here.",
                    )),
                    cx,
                ),
            );
        };
        let count = document.pages.len();
        let page = self.document_page;
        let text = document.text(page);
        let can_speak = can_navigate
            && !self.busy
            && self.worker.is_some()
            && self.store.is_some()
            && !text.is_empty()
            && text.chars().count() <= 30_000;
        let is_pdf = document.pdf;
        view = view.child(
            h_flex()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .child(div().font_semibold().child(document.name.clone()))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("previous-document-page")
                                .outline()
                                .label("‹")
                                .disabled(page == 0 || !can_navigate)
                                .on_click(cx.listener(|state, _, _, cx| {
                                    state.document_page = state.document_page.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(div().text_sm().child(format!(
                            "{} {} / {count}",
                            if is_pdf {
                                self.tr("Trang", "Page")
                            } else {
                                self.tr("Phần", "Section")
                            },
                            page + 1
                        )))
                        .child(
                            Button::new("next-document-page")
                                .outline()
                                .label("›")
                                .disabled(page + 1 == count || !can_navigate)
                                .on_click(cx.listener(|state, _, _, cx| {
                                    if let Some(doc) = &state.document {
                                        state.document_page =
                                            (state.document_page + 1).min(doc.pages.len() - 1);
                                    }
                                    cx.notify();
                                })),
                        ),
                ),
        );
        if document.unreadable_pages > 0 {
            view = view.child(div().text_sm().text_color(muted).child(format!(
                "{}: {}",
                self.tr("Trang không đọc được", "Pages that could not be extracted"),
                document.unreadable_pages
            )));
        }
        view = view.child(self.inline_voice(Page::Documents, cx));
        let spoken = self.spoken_sentence();
        let mut preview = v_flex()
            .id("document-preview")
            .gap_1()
            .text_sm()
            .h(px(230.))
            .overflow_y_scroll()
            .track_scroll(&self.document_scroll)
            .border_1()
            .border_color(border)
            .rounded_lg()
            .p_3();
        if text.is_empty() {
            preview = preview.child(div().text_color(muted).child(self.tr(
                "Không có văn bản để đọc.",
                "No text was extracted from this page.",
            )));
        } else {
            // One row per sentence, so each can be followed and clicked.
            // shortcut: at most 1,000 rows are built; virtualize for longer pages.
            let sentences = documents::sentences(text);
            let shortened = sentences.len() > 1_000;
            let mut end = 0;
            for (index, range) in sentences.into_iter().take(1_000).enumerate() {
                let paragraph = index > 0 && text[end..range.start].matches('\n').count() > 1;
                end = range.end;
                let current = spoken.filter(|&(at, ..)| at == index);
                preview = preview.child(
                    div()
                        .id(("sentence", index))
                        .px_1()
                        .rounded_md()
                        .cursor_pointer()
                        .when(paragraph, |row| row.mt(px(10.)))
                        .hover(|row| row.bg(cx.theme().muted))
                        .when(current.is_some(), |row| row.bg(cx.theme().accent))
                        .child({
                            let sentence = &text[range];
                            let word = current
                                .and_then(|(_, elapsed, length)| {
                                    documents::spoken_word(sentence, elapsed, length)
                                })
                                .map(|word| {
                                    let style = HighlightStyle {
                                        color: Some(cx.theme().primary_foreground),
                                        background_color: Some(cx.theme().primary),
                                        ..Default::default()
                                    };
                                    (word, style)
                                });
                            StyledText::new(sentence.to_owned()).with_highlights(word)
                        })
                        .on_click(
                            cx.listener(move |state, _, _, cx| state.jump_to_sentence(index, cx)),
                        ),
                );
            }
            if let Some((current, ..)) = spoken
                && self
                    .document_run
                    .as_ref()
                    .is_some_and(|run| run.shown.replace(Some(current)) != Some(current))
            {
                self.document_scroll.scroll_to_item(current);
            }
            if shortened {
                preview = preview.child(
                    div()
                        .text_color(muted)
                        .child(self.tr("Bản xem trước đã rút gọn.", "Preview shortened.")),
                );
            }
        }
        let display = if editing && !self.document_saving {
            Textarea::new(&self.document_editor)
                .h(px(230.))
                .into_any_element()
        } else {
            preview.into_any_element()
        };
        let play_remaining = can_navigate
            && !self.busy
            && self.worker.is_some()
            && self.store.is_some()
            && document.queued_sections(page, true).next().is_some();
        let playing = self.playback.as_ref().is_some_and(|p| !p.sink.is_paused());
        // While generating there is no take yet, so only elapsed time is known.
        let position = self.playback.as_ref().and_then(|p| {
            let at = p.sink.get_pos().as_secs_f64();
            match &self.selected {
                Some(take) => Some(format!(
                    "{:.1} / {:.1} s",
                    at.min(take.duration),
                    take.duration
                )),
                // Seconds of speech heard, not counting the wait for it.
                None => self.document_run.as_ref().filter(|_| p.live).map(|run| {
                    let played = run.played.load(std::sync::atomic::Ordering::Relaxed);
                    let heard = played.saturating_sub(run.unheard());
                    format!("{:.1} s", heard as f64 / f64::from(live_audio::RATE))
                }),
            }
        });
        let content = v_flex()
            .gap_3()
            .child(display)
            .when(document.edited(page), |view| {
                view.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(self.tr("Bản chỉnh sửa lưu trong Vie", "Edits saved in Vie")),
                )
            })
            .when(editing, |view| {
                view.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("save-document-edit")
                                .primary()
                                .label(if self.document_saving {
                                    self.tr("Đang lưu…", "Saving…")
                                } else {
                                    self.tr("Lưu văn bản", "Save text")
                                })
                                .disabled(self.document_saving)
                                .on_click(
                                    cx.listener(|state, _, _, cx| state.save_reader_edit(cx)),
                                ),
                        )
                        .child(
                            Button::new("cancel-document-edit")
                                .outline()
                                .label(self.tr("Bỏ thay đổi", "Discard changes"))
                                .disabled(self.document_saving)
                                .on_click(cx.listener(|state, _, _, cx| {
                                    state.document_editing = false;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(!editing, |view| {
                view.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("edit-document-text")
                                .outline()
                                .label(self.tr("Chỉnh sửa văn bản", "Edit text"))
                                .disabled(!can_navigate || self.store.is_none())
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.begin_reader_edit(window, cx);
                                })),
                        )
                        .child(
                            Button::new("play-document-page")
                                .primary()
                                .label(self.tr("Phát trang/phần này", "Play this section"))
                                .disabled(!can_speak)
                                .on_click(
                                    cx.listener(|state, _, _, cx| state.start_reading(false, cx)),
                                ),
                        )
                        .child(
                            Button::new("play-document-remaining")
                                .outline()
                                .label(self.tr("Phát từ đây", "Play from here"))
                                .disabled(!play_remaining)
                                .on_click(
                                    cx.listener(|state, _, _, cx| state.start_reading(true, cx)),
                                ),
                        )
                        .when(active, |row| {
                            row.child(
                                Button::new("stop-document")
                                    .outline()
                                    .label(self.tr("Dừng đọc", "Stop reading"))
                                    .disabled(
                                        self.document_run.as_ref().is_some_and(|run| run.cancelled),
                                    )
                                    .on_click(
                                        cx.listener(|state, _, _, cx| state.stop_document(cx)),
                                    ),
                            )
                        }),
                )
            })
            .when(
                self.document_run.as_ref().is_some_and(|run| run.preparing),
                |view| {
                    view.child(div().text_sm().text_color(muted).child(
                        if self.document_run.as_ref().is_some_and(|run| {
                            run.played.load(std::sync::atomic::Ordering::Relaxed) == 0
                        }) {
                            self.tr(
                                "Đang chuẩn bị giọng đọc…",
                                "Preparing the voice. No sound yet…",
                            )
                        } else {
                            self.tr("Đang tạo âm thanh…", "Preparing audio…")
                        },
                    ))
                },
            )
            .when(active && position.is_some(), |view| {
                view.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("toggle-document-pause")
                                .outline()
                                .label(if playing {
                                    self.tr("Tạm dừng", "Pause")
                                } else {
                                    self.tr("Tiếp tục", "Resume")
                                })
                                .on_click(cx.listener(|state, _, _, cx| state.play(cx))),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(position.unwrap_or_default()),
                        ),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("read-document-page")
                            .primary()
                            .label(
                                self.tr("Tạo giọng cho trang/phần", "Generate page/section audio"),
                            )
                            .disabled(!can_speak)
                            .on_click(cx.listener(|state, _, _, cx| {
                                if let Some(doc) = &state.document {
                                    let text = doc.text(state.document_page).to_owned();
                                    state.generate_text(&text, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("copy-document-text")
                            .outline()
                            .label(self.tr("Sao chép", "Copy text"))
                            .disabled(text.is_empty() || !can_navigate)
                            .on_click(cx.listener(|state, _, _, cx| {
                                if let Some(doc) = &state.document {
                                    let text = doc.text(state.document_page).to_owned();
                                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                                    state.message =
                                        Some(state.tr("Đã sao chép.", "Copied.").into());
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        Button::new("send-page-to-studio")
                            .outline()
                            .label(self.tr("Chỉnh sửa trong Phòng thu", "Edit in Studio"))
                            .disabled(text.is_empty() || !can_navigate)
                            .on_click(cx.listener(|state, _, window, cx| {
                                state.edit_document_page(window, cx)
                            })),
                    ),
            );
        workspace::split(
            wide,
            5.,
            workspace::panel(
                "document-source-panel",
                self.tr("Đọc tài liệu", "Read a document"),
                view,
                cx,
            ),
            workspace::panel(
                "document-text-panel",
                self.tr("Nội dung", "Document text"),
                content,
                cx,
            ),
        )
    }

    pub(super) fn open_document(&mut self, requested: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.document_loading || self.document_editing || self.document_run.is_some() {
            return;
        }
        let store = self.store.clone();
        let picker = requested.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(self.tr("Mở tài liệu", "Open document").into()),
            })
        });
        self.document_loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let path = match (requested, picker) {
                    (Some(path), _) => Some(path),
                    (_, Some(picker)) => picker.await??.and_then(|paths| paths.into_iter().next()),
                    _ => None,
                };
                let Some(path) = path else {
                    return Ok::<_, anyhow::Error>(None);
                };
                let doc = cx
                    .background_executor()
                    .spawn(async move {
                        let mut doc = documents::open(&path)?;
                        let warning = store.and_then(|store| doc.restore_edits(store.root()).err());
                        Ok::<_, anyhow::Error>((doc, warning))
                    })
                    .await?;
                Ok(Some(doc))
            }
            .await;
            let _ = this.update(cx, |state, cx| {
                state.document_loading = false;
                match result {
                    Ok(Some((doc, warning))) => {
                        state.document = Some(doc);
                        state.document_page = 0;
                        state.page = Page::Documents;
                        state.message = warning.map(|error| format!("{error:#}"));
                        if state.engine == Engine::Turbo
                            && let Some(worker) = &state.worker
                        {
                            worker.preload(Request {
                                engine: state.engine,
                                voice: state.current_voice().to_owned(),
                                language: Some(state.language.into()),
                                speed: state.speed as f32 / 100.0,
                                text: "Xin chào.".into(),
                            });
                        }
                    }
                    Ok(None) => {}
                    Err(err) => state.message = Some(format!("{err:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn begin_reader_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document_loading || self.document_editing || self.document_run.is_some() {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let text = document.text(self.document_page).to_owned();
        self.document_editor
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.document_editing = true;
        self.message = None;
        cx.notify();
    }

    fn save_reader_edit(&mut self, cx: &mut Context<Self>) {
        if !self.document_editing || self.document_saving {
            return;
        }
        let (Some(document), Some(store)) = (&self.document, &self.store) else {
            return;
        };
        let text = self.document_editor.read(cx).value().to_string();
        let edit = match document.prepare_edit(store.root(), self.document_page, text) {
            Ok(edit) => edit,
            Err(error) => {
                self.message = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        self.document_saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { edit.write() })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.document_saving = false;
                match result {
                    Ok(saved) => {
                        if let Some(doc) = &mut state.document {
                            doc.apply_edit(saved);
                        }
                        state.document_editing = false;
                        state.message = Some(
                            state
                                .tr(
                                    "Đã lưu trong Vie. Tệp gốc không thay đổi.",
                                    "Saved in Vie. The original file is unchanged.",
                                )
                                .into(),
                        );
                    }
                    Err(error) => state.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The sentence of the shown page being heard, how far into it, and its
    /// length once known. Positions are in samples.
    fn spoken_sentence(&self) -> Option<(usize, u64, Option<u64>)> {
        let run = self.document_run.as_ref()?;
        let playback = self.playback.as_ref()?;
        let at = if playback.live {
            run.played.load(std::sync::atomic::Ordering::Relaxed)
        } else {
            (playback.sink.get_pos().as_secs_f64() * f64::from(live_audio::RATE)) as u64
        };
        let at = at.saturating_sub(run.unheard());
        if playback.live && at == 0 {
            return None;
        }
        let times = run.times.lock().ok()?;
        let index = times.iter().rposition(|&(start, _)| start <= at)?;
        let (start, end) = times[index];
        let length = (end > start).then(|| end - start);
        Some((run.first + index, at - start, length))
    }

    /// Play the shown page from the clicked sentence.
    fn jump_to_sentence(&mut self, sentence: usize, cx: &mut Context<Self>) {
        if let Some(run) = &mut self.document_run {
            // Already generated and saved: move within the audio.
            let target = sentence
                .checked_sub(run.first)
                .filter(|_| !run.preparing)
                .and_then(|index| run.times.lock().ok()?.get(index).map(|&(start, _)| start));
            let duration = self.selected.as_ref().map(|take| take.duration);
            if let (Some(start), Some(duration)) = (target, duration) {
                run.drained = None;
                let seconds = start as f64 / f64::from(live_audio::RATE);
                self.seek_audio((seconds / duration.max(0.001)) as f32, cx);
                if let Some(playback) = &self.playback {
                    playback.sink.play();
                }
                cx.notify();
                return;
            }
            if run.preparing {
                // The worker finishes its sentence first; restart after that.
                run.jump = Some(sentence);
                self.stop_document(cx);
                return;
            }
            self.stop_document(cx);
        }
        self.start_reading_from(false, sentence, cx);
    }

    fn start_reading(&mut self, to_end: bool, cx: &mut Context<Self>) {
        self.start_reading_from(to_end, 0, cx);
    }

    fn start_reading_from(&mut self, to_end: bool, skip: usize, cx: &mut Context<Self>) {
        if self.busy
            || self.document_loading
            || self.document_editing
            || self.store.is_none()
            || self.worker.is_none()
        {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let pending: VecDeque<_> = document
            .queued_sections(self.document_page, to_end)
            .map(|(index, text)| (index, text.to_owned()))
            .collect();
        if pending.is_empty() {
            return;
        }
        if pending
            .iter()
            .any(|(_, text)| text.chars().count() > 30_000)
        {
            self.message = Some(
                self.tr(
                    "Hãy rút gọn phần dài hơn 30.000 ký tự trước khi phát.",
                    "Shorten sections longer than 30,000 characters before playing.",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        self.playback = None;
        self.audition.stop();
        self.busy = true;
        self.document_run = Some(ReadingRun {
            token: Arc::new(()),
            pending,
            request: Request {
                engine: self.engine,
                voice: self.current_voice().to_owned(),
                language: Some(self.language.into()),
                speed: self.speed as f32 / 100.0,
                text: String::new(),
            },
            preparing: false,
            first: 0,
            skip,
            jump: None,
            times: Arc::default(),
            played: Arc::default(),
            delay: Duration::ZERO,
            drained: None,
            stop: Arc::default(),
            shown: Default::default(),
            cancelled: false,
        });
        if let Some(run) = &self.document_run {
            self.watch_output_delay(run.token.clone(), cx);
        }
        self.next_reading_section(cx);
    }

    /// Keep the run's output delay current while it is reading.
    fn watch_output_delay(&self, token: Arc<()>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut wait = Duration::from_millis(300);
            loop {
                cx.background_executor().timer(wait).await;
                wait = Duration::from_secs(1);
                let delay = cx
                    .background_executor()
                    .spawn(async { live_audio::output_delay() })
                    .await;
                let reading = this.update(cx, |state, _| {
                    let run = state.document_run.as_mut();
                    let Some(run) = run.filter(|run| Arc::ptr_eq(&run.token, &token)) else {
                        return false;
                    };
                    // Keep the last value between two sections' streams.
                    run.delay = delay.unwrap_or(run.delay);
                    true
                });
                if !reading.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn stop_document(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &mut self.document_run else {
            return;
        };
        // Inference is synchronous on the worker: live reading gives up before
        // its next sentence, and no second job races the first.
        run.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if run.preparing {
            run.cancelled = true;
        } else {
            self.document_run = None;
            self.busy = false;
        }
        self.playback = None;
        cx.notify();
    }

    fn finish_document_run(&mut self, cx: &mut Context<Self>) {
        self.document_run = None;
        self.busy = false;
        cx.notify();
    }

    fn next_reading_section(&mut self, cx: &mut Context<Self>) {
        let Some(run) = &mut self.document_run else {
            return;
        };
        let Some((index, text)) = run.pending.pop_front() else {
            self.finish_document_run(cx);
            return;
        };
        run.first = std::mem::take(&mut run.skip);
        run.times = Arc::default();
        run.played = Arc::default();
        run.drained = None;
        run.shown.set(None);
        let times = run.times.clone();
        let stop = run.stop.clone();
        let mut request = run.request.clone();
        request.text = match documents::sentences(&text).get(run.first) {
            Some(range) => text[range.start..].to_owned(),
            None => text,
        };
        let token = run.token.clone();
        run.preparing = true;
        self.playback = None;
        self.document_page = index;
        self.message = None;
        // Turbo can be heard while it is generated. Without an audio device,
        // generate as before and report the error when opening the take.
        let mut live = None;
        if request.engine == Engine::Turbo {
            let (sender, audio) = live_audio::channel();
            let played = audio.played.clone();
            if let Ok(mut playback) = Playback::with_source(audio, false) {
                playback.live = true;
                playback.sink.set_volume(self.transport.gain());
                self.playback = Some(playback);
                self.selected = None;
                if let Some(run) = &mut self.document_run {
                    run.played = played;
                }
                live = Some(studio::Live {
                    audio: sender,
                    times,
                    stop,
                });
            }
        }
        if live.is_some() {
            self.watch_playback(cx);
        }
        let receiver = match self
            .worker
            .as_ref()
            .ok_or_else(|| anyhow!("No synthesis worker"))
            .and_then(|worker| worker.read_section(request, live))
        {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(format!("{error:#}"));
                self.finish_document_run(cx);
                return;
            }
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = receiver
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|result| result);
            let _ = this.update(cx, |state, cx| {
                let Some(run) = &mut state.document_run else {
                    return;
                };
                if !Arc::ptr_eq(&run.token, &token) {
                    return;
                }
                if run.cancelled {
                    if let Ok(result) = outcome
                        && result.fresh
                    {
                        state.takes.insert(0, result.take);
                    }
                    let jump = run.jump.take();
                    state.finish_document_run(cx);
                    if let Some(sentence) = jump {
                        state.start_reading_from(false, sentence, cx);
                    }
                    return;
                }
                run.preparing = false;
                match outcome {
                    Ok(result) => {
                        let audio = state.store.as_ref().map(|store| store.wav(&result.take));
                        state.selected = Some(result.take.clone());
                        if result.fresh {
                            state.takes.insert(0, result.take);
                        }
                        if result.streamed && state.playback.is_some() {
                            // Already playing; move on when it finishes.
                            state.watch_reading_section(token, cx);
                            cx.notify();
                            return;
                        }
                        // A saved take brings its sentence times with it.
                        let cues = state
                            .store
                            .as_ref()
                            .zip(state.selected.as_ref())
                            .filter(|(_, take)| take.has_subtitles)
                            .and_then(|(store, take)| {
                                std::fs::read_to_string(store.subtitle_file(take)).ok()
                            })
                            .and_then(|srt| subtitles::parse(&srt).ok());
                        if let (Some(cues), Some(run)) = (cues, &mut state.document_run) {
                            let samples = u64::from(live_audio::RATE) / 1000;
                            run.times = Arc::new(std::sync::Mutex::new(
                                cues.iter()
                                    .map(|cue| (cue.start_ms * samples, cue.end_ms * samples))
                                    .collect(),
                            ));
                        }
                        match audio.context("No take store").and_then(Playback::open) {
                            Ok(playback) => {
                                playback.sink.set_volume(state.transport.gain());
                                state.playback = Some(playback);
                                state.watch_reading_section(token, cx);
                            }
                            Err(error) => {
                                state.message = Some(format!("{error:#}"));
                                state.finish_document_run(cx);
                            }
                        }
                    }
                    Err(error) => {
                        state.message = Some(format!("{error:#}"));
                        state.finish_document_run(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn watch_reading_section(&self, token: Arc<()>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                let continue_waiting = this.update(cx, |state, cx| {
                    if !state
                        .document_run
                        .as_ref()
                        .is_some_and(|run| Arc::ptr_eq(&run.token, &token))
                    {
                        return false;
                    }
                    if let Some(playback) = &state.playback {
                        if !playback.sink.empty() {
                            cx.notify();
                            return true;
                        }
                        // Closing the stream now would cut off the unheard end.
                        if let Some(run) = &mut state.document_run {
                            run.drained.get_or_insert_with(std::time::Instant::now);
                            if run.unheard() > 0 {
                                cx.notify();
                                return true;
                            }
                        }
                        state.next_reading_section(cx);
                    } else {
                        state.finish_document_run(cx);
                    }
                    false
                });
                if !continue_waiting.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn edit_document_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = &self.document else {
            return;
        };
        let page = doc.text(self.document_page).to_owned();
        let initial = self.text.read(cx).value();
        let confirm = (!initial.trim().is_empty()).then(|| {
            window.prompt(
                PromptLevel::Info,
                self.tr(
                    "Thay bản nháp Phòng thu bằng nội dung này?",
                    "Replace the Studio draft with this page?",
                ),
                None,
                &[self.tr("Thay thế", "Replace"), self.tr("Hủy", "Cancel")],
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Some(confirm) = confirm
                && confirm.await != Ok(0)
            {
                return;
            }
            let _ = this.update_in(cx, |state, window, cx| {
                if state.text.read(cx).value() != initial {
                    state.message = Some(
                        state
                            .tr(
                                "Bản nháp đã thay đổi; không ghi đè.",
                                "The draft changed; it was not replaced.",
                            )
                            .into(),
                    );
                } else {
                    state
                        .text
                        .update(cx, |input, cx| input.set_value(page, window, cx));
                    state.page = Page::Studio;
                    state.message = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}
