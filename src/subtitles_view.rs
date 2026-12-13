use super::*;
use gpui_kit::component::{
    Selectable,
    menu::{DropdownMenu, PopupMenuItem},
    progress::Progress,
};

pub(super) enum CueDraft {
    New,
    Edit(usize),
}

const FILMSTRIP_PIXELS_PER_MS: f32 = 0.045;
const TIMELINE_LABEL_WIDTH: f32 = 52.;

const PLAYHEAD_COLOR: u32 = 0xe27477;

pub(super) struct PlayheadDrag {
    start_ms: u64,
    grab_offset: Pixels,
    resume: bool,
}

struct PlayheadGrip;

impl Render for PlayheadGrip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn active_cue(cues: &[subtitles::Cue], position: u64) -> Option<usize> {
    cues.iter()
        .take_while(|cue| cue.start_ms <= position)
        .position(|cue| position < cue.end_ms)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DubInspector {
    Video,
    Transcript,
    Speakers,
    Translate,
    Dub,
    Review,
}

impl Studio {
    pub(super) fn subtitle_page(
        &mut self,
        viewport: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let source = self.subtitle_text.read(cx).value();
        let parsed = subtitles::parse(&source);
        let count = parsed.as_ref().map_or(0, Vec::len);
        let editing = self.subtitle_cue_draft.is_some();
        let translated = self.dub_original_transcript.is_some();
        let reviewed = self.dub_reviewed_text.as_ref() == Some(&source);
        let transcribing = self.dub_transcribe.is_some();
        let enabled = !self.busy
            && !transcribing
            && !editing
            && count > 0
            && self.worker.is_some()
            && self.store.is_some()
            && self.dub_ready_to_generate(cx);
        let cues = parsed.as_deref().unwrap_or_default();
        let show_source = self.subtitle_show_source || parsed.is_err();
        let show_list = !show_source && self.dub_timeline_list && !cues.is_empty();
        let active = active_cue(cues, self.dub_player.position_ms);
        let border = cx.theme().border;
        let show_rail = viewport.width >= px(1050.);
        let compact = viewport.height < px(640.);
        let inspector_width = (viewport.width * 0.27).clamp(px(210.), px(300.));
        let title = self
            .dub_source_name()
            .unwrap_or_else(|| self.tr("Dự án mới", "New project").into());
        let mut view =
            v_flex()
                .gap_2()
                .when(show_list, |view| view.h_full().min_h_0())
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div()
                                .flex_1()
                                .font_semibold()
                                .child(self.tr("Mốc phụ đề", "Cue timeline")),
                        )
                        .when(!compact, |toolbar| {
                            toolbar.child(
                                Button::new("open-srt")
                                    .outline()
                                    .label(self.tr("Nhập phụ đề…", "Import subtitles…"))
                                    .disabled(self.busy || transcribing || editing)
                                    .on_click(cx.listener(|state, _, window, cx| {
                                        state.import_srt(window, cx)
                                    })),
                            )
                        })
                        .child(
                            Button::new("dub-timeline-mode")
                                .when(compact, |button| button.h(px(27.)).px_2().text_xs())
                                .ghost()
                                .selected(self.dub_timeline_list)
                                .label(if self.dub_timeline_list {
                                    self.tr("Dòng thời gian", "Filmstrip")
                                } else {
                                    self.tr("Danh sách", "Cue list")
                                })
                                .disabled(show_source)
                                .on_click(cx.listener(|state, _, _, cx| {
                                    state.dub_timeline_list = !state.dub_timeline_list;
                                    state.follow_dub_playhead(cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("dub-timeline-fit")
                                .when(compact, |button| button.h(px(27.)).px_2().text_xs())
                                .ghost()
                                .selected(self.dub_timeline_fit)
                                .label(self.tr("Vừa khung", "Fit"))
                                .disabled(show_source || self.dub_timeline_list)
                                .on_click(cx.listener(|state, _, _, cx| {
                                    state.dub_timeline_fit = !state.dub_timeline_fit;
                                    state.dub_filmstrip_scroll.set_offset(point(px(0.), px(0.)));
                                    state.follow_dub_playhead(cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("dub-source-text")
                                .when(compact, |button| button.h(px(27.)).px_2().text_xs())
                                .ghost()
                                .selected(show_source)
                                .label(self.tr("Văn bản SRT", "Subtitle text"))
                                .disabled(editing || parsed.is_err())
                                .on_click(cx.listener(|state, _, _, cx| {
                                    state.subtitle_show_source = !state.subtitle_show_source;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("dub-add-cue")
                                .when(compact, |button| button.h(px(27.)).px_2().text_xs())
                                .outline()
                                .label(self.tr("Thêm câu", "Add cue"))
                                .disabled(
                                    self.busy
                                        || transcribing
                                        || editing
                                        || show_source
                                        || count >= subtitles::MAX_CUES,
                                )
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.edit_dub_cue(CueDraft::New, window, cx)
                                })),
                        ),
                );
        if show_source {
            view = view.child(
                Textarea::new(&self.subtitle_text)
                    .h(px(200.))
                    .disabled(self.busy || transcribing),
            );
        } else if !self.dub_timeline_list || cues.is_empty() {
            let track_width = viewport.width
                - inspector_width
                - px(if show_rail { 176. } else { 0. })
                - px(TIMELINE_LABEL_WIDTH + 17.);
            view = view.child(self.dub_filmstrip(cues, compact, track_width, cx));
        } else {
            view = view.child(
                v_flex()
                    .id("dub-cue-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.dub_cue_list_scroll)
                    .gap_1()
                    .children(cues.iter().enumerate().map(|(index, cue)| {
                        let timing = format!(
                            "{} – {}",
                            subtitles::stamp(cue.start_ms),
                            subtitles::stamp(cue.end_ms)
                        );
                        let playing = active == Some(index);
                        let color = if playing { cx.theme().foreground } else { muted };
                        Button::new(("dub-cue", index))
                            .ghost()
                            .w_full()
                            .selected(playing || matches!(self.subtitle_cue_draft, Some(CueDraft::Edit(current)) if current == index))
                            .disabled(self.busy || transcribing || editing)
                            .accessibility_label(format!("{timing} {}", cue.text))
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(color)
                                            .flex_shrink_0()
                                            .child(timing),
                                    )
                                    .child(
                                        div().flex_1().min_w_0().truncate().text_color(color).child(self.speakers.caption(cue)),
                                    ),
                            )
                            .on_click(cx.listener(move |state, _, window, cx| {
                                state.edit_dub_cue(CueDraft::Edit(index), window, cx);
                            }))
                    })),
            );
        }
        let cue_editor = self.subtitle_cue_draft.as_ref().map(|draft| {
            let original = match (draft, self.dub_original_transcript.as_ref()) {
                (CueDraft::Edit(index), Some(text)) => cues.get(*index).and_then(|current| {
                    subtitles::parse(text)
                        .ok()?
                        .into_iter()
                        .find(|cue| cue.start_ms == current.start_ms)
                        .map(|cue| cue.text)
                }),
                _ => None,
            };
            v_flex()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(border)
                .children(original.map(|text| {
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(self.tr("Lời thoại gốc", "Original cue")),
                        )
                        .child(div().text_sm().child(text))
                }))
                .child(div().text_sm().font_semibold().child(self.tr(
                    "Mốc bắt đầu --> kết thúc, sau đó là lời thoại",
                    "Start --> end time, followed by the spoken text",
                )))
                .child(Textarea::new(&self.subtitle_cue_text).h(px(115.)))
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .children(match draft {
                            CueDraft::Edit(index) if self.dub_source.is_some() => {
                                cues.get(*index).map(|cue| {
                                    let (start, end) = (cue.start_ms, cue.end_ms);
                                    Button::new("dub-play-cue")
                                        .outline()
                                        .label(self.tr("Phát câu", "Play cue"))
                                        .on_click(cx.listener(move |state, _, window, cx| {
                                            state.play_dub_cue(start, end, window, cx);
                                        }))
                                })
                            }
                            _ => None,
                        })
                        .child(
                            Button::new("dub-save-cue")
                                .primary()
                                .label(self.tr("Lưu câu", "Save cue"))
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.save_dub_cue(false, window, cx)
                                })),
                        )
                        .child(
                            Button::new("dub-delete-cue")
                                .outline()
                                .label(self.tr("Xóa câu", "Delete cue"))
                                .disabled(matches!(draft, CueDraft::New))
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.save_dub_cue(true, window, cx)
                                })),
                        )
                        .child(
                            Button::new("dub-cancel-cue")
                                .ghost()
                                .label(self.tr("Hủy chỉnh sửa", "Cancel edit"))
                                .on_click(cx.listener(|state, _, _, cx| {
                                    state.subtitle_cue_draft = None;
                                    state.message = None;
                                    cx.notify();
                                })),
                        ),
                )
        });
        let import_subtitles = Button::new("dub-inspector-import-srt")
            .outline()
            .label(self.tr("Mở SRT/WebVTT…", "Import SRT/WebVTT…"))
            .disabled(self.busy || transcribing || editing)
            .on_click(cx.listener(|state, _, window, cx| state.import_srt(window, cx)));
        let mut controls = v_flex()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(format!(
                "{}: {count} · {}",
                self.tr("Câu phụ đề", "Cues"),
                self.engine.label()
            )))
            .when(translated && !reviewed, |controls| {
                controls.child(div().text_sm().text_color(muted).child(self.tr(
                    "Xem lại phụ đề tiếng Việt trước khi lồng tiếng.",
                    "Review the Vietnamese cues before dubbing.",
                )))
            })
            .when(self.dub_speech_language().is_none(), |controls| {
                let hint = if translated {
                    self.tr(
                        "Chọn bộ máy hỗ trợ tiếng Việt.",
                        "Choose a speech engine that supports Vietnamese.",
                    )
                } else {
                    self.tr(
                        "Hãy dịch phụ đề hoặc chọn bộ máy hỗ trợ ngôn ngữ gốc.",
                        "Translate the captions or choose an engine that supports their language.",
                    )
                };
                controls.child(div().text_sm().text_color(muted).child(hint))
            })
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
        if let Err(error) = &parsed {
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
        let tabs = h_flex()
            .flex_shrink_0()
            .gap_1()
            .flex_wrap()
            .px_2()
            .py_1()
            .children(
                [
                    (DubInspector::Video, self.tr("Video", "Video")),
                    (DubInspector::Transcript, self.tr("Phụ đề", "Transcript")),
                    (DubInspector::Speakers, self.tr("Người nói", "Speakers")),
                    (DubInspector::Translate, self.tr("Dịch", "Translate")),
                    (DubInspector::Review, self.tr("Duyệt", "Review")),
                    (DubInspector::Dub, self.tr("Giọng", "Dub")),
                ]
                .into_iter()
                .map(|(tab, label)| {
                    Button::new(("dub-tab", tab as usize))
                        .ghost()
                        .label(label)
                        .selected(self.dub_inspector == tab)
                        .on_click(cx.listener(move |state, _, _, cx| {
                            state.dub_inspector = tab;
                            cx.notify();
                        }))
                }),
            );
        let panel = match self.dub_inspector {
            DubInspector::Video => v_flex()
                .gap_3()
                .child(self.video_source_controls(cx))
                .when(!show_rail, |panel| panel.child(self.dub_project_takes(cx)))
                .into_any_element(),
            DubInspector::Transcript => v_flex()
                .gap_3()
                .child(import_subtitles)
                .child(self.whisper_button(cx))
                .children(cue_editor)
                .into_any_element(),
            DubInspector::Speakers => self.speakers_panel(cues, cx).into_any_element(),
            DubInspector::Review => self
                .dub_review_panel(translated, reviewed, editing, count, cx)
                .children(cue_editor)
                .into_any_element(),
            DubInspector::Translate => self.dub_translate_panel(count, cx).into_any_element(),
            DubInspector::Dub => v_flex()
                .gap_3()
                .child(self.inline_voice(Page::Subtitles, cx))
                .child(self.dub_mix_controls(cues, cx))
                .into_any_element(),
        };
        let inspector = v_flex()
            .w(inspector_width)
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .min_w_0()
            .border_l_1()
            .border_color(border)
            .child(tabs)
            .child(
                div()
                    .id("dub-inspector-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_3()
                            .p_3()
                            .child(panel)
                            .children(self.dub_ai_progress(cx))
                            .children(self.whisper_progress(cx))
                            .child(
                                div()
                                    .border_t_1()
                                    .border_color(border)
                                    .pt_3()
                                    .child(controls),
                            )
                            .child(self.video_export_controls(cx)),
                    ),
            );
        let center = v_flex()
            .flex_1()
            .h_full()
            .min_h_0()
            .min_w_0()
            .child(self.dub_video_player(cx))
            .child(
                div()
                    .id("dub-timeline-pane")
                    .flex_shrink_0()
                    .when(show_list, |pane| {
                        pane.h(relative(if compact { 0.48 } else { 0.40 }))
                    })
                    .when(!show_list, |pane| {
                        pane.max_h(relative(if compact { 0.48 } else { 0.40 }))
                            .overflow_y_scroll()
                    })
                    .border_t_1()
                    .border_color(border)
                    .p_2()
                    .child(view),
            );
        let panes = h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .children(show_rail.then(|| self.dub_project_rail(title.clone(), cx)))
            .child(center)
            .child(inspector);
        v_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .w_full()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        Button::new("dub-exit")
                            .disabled(self.video_locked())
                            .ghost()
                            .label(self.tr("← Video", "← Videos"))
                            .on_click(cx.listener(|state, _, window, cx| {
                                state.audition.stop();
                                state.stop_dub_player(window);
                                state.show_videos(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .font_semibold()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(title),
                    )
                    .child(
                        Button::new("dub-import-video")
                            .primary()
                            .disabled(
                                self.busy
                                    || self.dub_choosing
                                    || self.dub_download.is_some()
                                    || self.dub_transcribe.is_some(),
                            )
                            .label(self.tr("Nhập video…", "Import video…"))
                            .on_click(cx.listener(|state, _, window, cx| {
                                state.open_dub_import(window, cx)
                            })),
                    ),
            )
            .child(self.dub_workflow(count, cx))
            .child(panes)
    }

    fn dub_workflow(&self, count: usize, cx: &App) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let accent = rgb(0x587cd8);
        let has_take = self.has_video_take(cx);
        h_flex()
            .flex_shrink_0()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(border)
            .children(
                [
                    (
                        self.tr("Video nguồn", "Source video"),
                        self.dub_source.is_some(),
                    ),
                    (self.tr("Phụ đề", "Captions"), count > 0),
                    (
                        self.tr("Dịch", "Translate"),
                        self.dub_original_transcript.is_some(),
                    ),
                    (self.tr("Đã duyệt", "Reviewed"), self.dub_is_reviewed(cx)),
                    (self.tr("Lồng tiếng", "Dubbing"), has_take),
                ]
                .into_iter()
                .map(|(label, complete)| {
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(div().h(px(3.)).rounded_full().bg(if complete {
                            Hsla::from(accent)
                        } else {
                            border
                        }))
                        .child(div().text_xs().text_color(muted).child(label))
                }),
            )
    }

    fn dub_project_rail(&self, title: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        v_flex()
            .w(px(176.))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .gap_3()
            .p_3()
            .border_r_1()
            .border_color(border)
            .child(div().font_semibold().child(self.tr("Dự án", "Project")))
            .child(
                div()
                    .rounded_md()
                    .bg(cx.theme().muted)
                    .p_2()
                    .text_sm()
                    .truncate()
                    .child(title),
            )
            .child(self.dub_project_takes(cx))
    }

    fn dub_project_takes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let take_id = self.selected.as_ref().map(|take| take.id.as_str());
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(self.tr("Các bản lồng tiếng", "Dubbed takes")),
            )
            .child(
                div()
                    .id("dub-project-takes")
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .child(
                        v_flex().gap_1().children(
                            self.takes
                                .iter()
                                .filter(|take| {
                                    take.has_subtitles
                                        && (self.dub_source.is_none()
                                            || self.library.takes.contains(&take.id))
                                })
                                .enumerate()
                                .map(|(index, take)| {
                                    let current = take_id == Some(&take.id);
                                    let take = take.clone();
                                    Button::new(("dub-take", index))
                                        .ghost()
                                        .w_full()
                                        .selected(current)
                                        .accessibility_label(take.excerpt.clone())
                                        .child(div().min_w_0().truncate().child(
                                            if take.fit.is_some() {
                                                format!("✓ {}", take.excerpt)
                                            } else {
                                                take.excerpt.clone()
                                            },
                                        ))
                                        .on_click(cx.listener(move |state, _, _, cx| {
                                            state.select(take.clone(), cx);
                                            state.refresh_dub_take();
                                        }))
                                }),
                        ),
                    ),
            )
    }

    pub(super) fn follow_dub_playhead(&self, cx: &App) {
        if self.subtitle_show_source || self.dub_playhead_drag.is_some() {
            return;
        }
        let position = self.dub_player.position_ms;
        if self.dub_timeline_list {
            if let Ok(cues) = subtitles::parse(&self.subtitle_text.read(cx).value())
                && let Some(index) = active_cue(&cues, position)
            {
                self.dub_cue_list_scroll.scroll_to_item(index);
            }
        } else if !self.dub_timeline_fit {
            let scroll = &self.dub_filmstrip_scroll;
            let offset = scroll.offset();
            let width = scroll.bounds().size.width;
            if width > px(0.) {
                let playhead = px(position as f32 * FILMSTRIP_PIXELS_PER_MS);
                scroll.set_offset(point(
                    (width * 0.5 - playhead).clamp(-scroll.max_offset().x, px(0.)),
                    offset.y,
                ));
            }
        }
    }

    fn begin_playhead_drag(&mut self, pointer: Pixels, playhead: Pixels) {
        let scroll = &self.dub_filmstrip_scroll;
        self.dub_playhead_drag = Some(PlayheadDrag {
            start_ms: self.dub_player.position_ms,
            grab_offset: pointer - (scroll.bounds().left() + scroll.offset().x + playhead),
            resume: self.dub_player.is_playing(),
        });
        self.pause_dub_player();
    }

    fn move_playhead(
        &mut self,
        pointer: Pixels,
        pixels_per_ms: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &self.dub_playhead_drag else {
            return;
        };
        let scroll = &self.dub_filmstrip_scroll;
        let distance = pointer - drag.grab_offset - scroll.bounds().left() - scroll.offset().x;
        let time = (f32::from(distance) / pixels_per_ms).round() as u64;
        self.set_dub_position(time.min(self.dub_duration()), window, cx);
        cx.notify();
    }

    fn end_playhead_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.dub_playhead_drag.take() else {
            return;
        };
        let position = self.dub_player.position_ms;
        if drag.resume || position != drag.start_ms {
            self.seek_dub_player(position, drag.resume, window, cx);
        }
    }

    fn dub_filmstrip(
        &self,
        cues: &[subtitles::Cue],
        compact: bool,
        track_width: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let editing = self.subtitle_cue_draft.is_some() || self.dub_transcribe.is_some();
        let video_end = self
            .dub_preview
            .as_ref()
            .and_then(|value| value.as_ref().ok())
            .map_or(0, |preview| preview.duration_ms);
        let end = cues
            .iter()
            .map(|cue| cue.end_ms)
            .max()
            .unwrap_or(0)
            .max(self.dub_duration())
            .max(video_end)
            .max(1_000);
        let step = if self.dub_timeline_fit {
            end.div_ceil(4)
        } else {
            5_000
        };
        let width = if self.dub_timeline_fit {
            f32::from(track_width).max(1.)
        } else {
            (end as f32 * FILMSTRIP_PIXELS_PER_MS + 22.).max(480.)
        };
        let pixels_per_ms = if self.dub_timeline_fit {
            width / end as f32
        } else {
            FILMSTRIP_PIXELS_PER_MS
        };
        let position = |time| time as f32 * pixels_per_ms;
        let playhead = px(position(self.dub_player.position_ms.min(end)));
        let can_seek = self.dub_duration() > 0;
        let ruler_height = if compact { 19. } else { 24. };
        let video_height = if compact { 20. } else { 30. };
        let cue_height = if compact { 19. } else { 27. };
        let cue_gap = if compact { 3. } else { 5. };
        let cues_top = ruler_height + video_height + cue_gap;
        let cue_row = |index| cues_top + (index % 2) as f32 * (cue_height + cue_gap);
        let lane_height = cue_row(1) + cue_height + cue_gap;
        let active = match self.subtitle_cue_draft {
            Some(CueDraft::Edit(index)) => cues.get(index).map(|cue| cue.start_ms),
            _ => None,
        };
        h_flex()
            .items_start()
            .child(
                v_flex()
                    .w(px(TIMELINE_LABEL_WIDTH))
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(muted)
                    .child(div().h(px(ruler_height)).border_b_1().border_color(border))
                    .child(div().h(px(video_height)).child(self.tr("Video", "Video")))
                    .child(div().pt_1().child(self.tr("Câu", "Cues"))),
            )
            .child(
                div()
                    .id("dub-filmstrip-scroll")
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .track_scroll(&self.dub_filmstrip_scroll)
                    .on_drag_move(cx.listener(
                        move |state, event: &DragMoveEvent<PlayheadGrip>, window, cx| {
                            state.move_playhead(event.event.position.x, pixels_per_ms, window, cx);
                        },
                    ))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|state, _, window, cx| {
                            state.end_playhead_drag(window, cx);
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|state, _, window, cx| {
                            state.end_playhead_drag(window, cx);
                        }),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(width))
                            .h(px(lane_height))
                            .bg(cx.theme().muted)
                            .children((0..=end / step).map(|index| {
                                let time = index * step;
                                Button::new(("dub-tick", time))
                                    .ghost()
                                    .absolute()
                                    .left(px(position(time)))
                                    .top_0()
                                    .h(px(ruler_height))
                                    .px_1()
                                    .text_xs()
                                    .text_color(muted)
                                    .label(subtitles::stamp(time)[..8].to_owned())
                                    .disabled(!can_seek)
                                    .on_click(cx.listener(move |state, _, window, cx| {
                                        state.seek_dub_player(
                                            time,
                                            state.dub_player.is_playing(),
                                            window,
                                            cx,
                                        );
                                    }))
                            }))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(ruler_height + 2.))
                                    .w_full()
                                    .h(px(video_height - 3.))
                                    .border_y_1()
                                    .border_color(border),
                            )
                            .children((video_end > 0).then(|| {
                                div()
                                    .absolute()
                                    .top(px(ruler_height + 4.))
                                    .w(px(position(video_end)))
                                    .h(px(video_height - 7.))
                                    .bg(rgb(0x374252))
                                    .px_2()
                                    .text_xs()
                                    .text_color(rgb(0xe4edf9))
                                    .child(self.tr("Nguồn", "Source"))
                            }))
                            .children(cues.iter().enumerate().map(|(index, cue)| {
                                let width =
                                    (position(cue.end_ms) - position(cue.start_ms) - 2.).max(3.);
                                div()
                                    .absolute()
                                    .top(px(cue_row(index)))
                                    .left(px(position(cue.start_ms)))
                                    .w(px(width))
                                    .h(px(cue_height))
                                    .overflow_hidden()
                                    .rounded_md()
                                    .bg(rgb(if active == Some(cue.start_ms) {
                                        0x234388
                                    } else {
                                        0x375eb1
                                    }))
                                    .child(
                                        Button::new(("dub-cue", index))
                                            .ghost()
                                            .size_full()
                                            .px_1()
                                            .disabled(self.busy || editing)
                                            .accessibility_label(format!(
                                                "{} {}",
                                                subtitles::stamp(cue.start_ms),
                                                cue.text
                                            ))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0xffffff))
                                                    .truncate()
                                                    .child(self.speakers.caption(cue)),
                                            )
                                            .on_click(cx.listener(move |state, _, window, cx| {
                                                state.edit_dub_cue(
                                                    CueDraft::Edit(index),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                            }))
                            .child(
                                div()
                                    .absolute()
                                    .left(playhead)
                                    .top_0()
                                    .h_full()
                                    .w(px(1.))
                                    .bg(rgb(PLAYHEAD_COLOR)),
                            )
                            .children(can_seek.then(|| {
                                div()
                                    .id("dub-playhead-grip")
                                    .absolute()
                                    .top_0()
                                    .left((playhead - px(8.)).max(px(0.)))
                                    .w(px(17.))
                                    .h(px(14.))
                                    .rounded_b_md()
                                    .bg(rgb(PLAYHEAD_COLOR))
                                    .cursor_col_resize()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .w(px(5.))
                                            .h(px(6.))
                                            .border_x_1()
                                            .border_color(rgb(0x64232a)),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |state, event: &MouseDownEvent, _, cx| {
                                            state.begin_playhead_drag(event.position.x, playhead);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                                    .on_drag(PlayheadGrip, |_, _, _, cx| cx.new(|_| PlayheadGrip))
                            })),
                    ),
            )
    }

    fn edit_dub_cue(&mut self, draft: CueDraft, window: &mut Window, cx: &mut Context<Self>) {
        if self.dub_transcribe.is_some() {
            return;
        }
        let source = self.subtitle_text.read(cx).value();
        let Ok(cues) = subtitles::parse(&source) else {
            return;
        };
        let value = match draft {
            CueDraft::New => {
                let start = cues.iter().map(|cue| cue.end_ms).max().unwrap_or(0);
                let start = start.min(subtitles::MAX_MS - 1);
                let end = (start + 2000).min(subtitles::MAX_MS);
                format!(
                    "{} --> {}\n",
                    subtitles::stamp(start),
                    subtitles::stamp(end)
                )
            }
            CueDraft::Edit(index) => {
                let Some(cue) = cues.get(index) else {
                    return;
                };
                self.seek_dub_player(cue.start_ms, false, window, cx);
                format!(
                    "{} --> {}\n{}",
                    subtitles::stamp(cue.start_ms),
                    subtitles::stamp(cue.end_ms),
                    cue.text
                )
            }
        };
        self.subtitle_show_source = false;
        if self.dub_inspector != DubInspector::Review {
            self.dub_inspector = DubInspector::Transcript;
        }
        self.subtitle_cue_draft = Some(draft);
        self.subtitle_cue_text
            .update(cx, |input, cx| input.set_value(value, window, cx));
        cx.notify();
    }

    fn save_dub_cue(&mut self, delete: bool, window: &mut Window, cx: &mut Context<Self>) {
        let result = (|| -> Result<String> {
            let mut cues = subtitles::parse(&self.subtitle_text.read(cx).value())?;
            let Some(draft) = &self.subtitle_cue_draft else {
                anyhow::bail!("Open a cue first.");
            };
            if delete {
                let CueDraft::Edit(index) = *draft else {
                    anyhow::bail!("The cue has not been added yet.");
                };
                anyhow::ensure!(index < cues.len(), "The cue no longer exists.");
                cues.remove(index);
            } else {
                let edited = subtitles::parse(&self.subtitle_cue_text.read(cx).value())?;
                let [cue]: [subtitles::Cue; 1] = edited
                    .try_into()
                    .map_err(|_| anyhow!("Enter one cue with its time range and text."))?;
                match *draft {
                    CueDraft::New => {
                        anyhow::ensure!(
                            cues.len() < subtitles::MAX_CUES,
                            "The cue limit has been reached."
                        );
                        cues.push(cue);
                    }
                    CueDraft::Edit(index) => {
                        *cues
                            .get_mut(index)
                            .ok_or_else(|| anyhow!("The cue no longer exists."))? = cue;
                    }
                }
                cues.sort_by_key(|cue| cue.start_ms);
            }
            Ok(subtitles::srt(&cues))
        })();
        match result {
            Ok(value) => {
                self.subtitle_text
                    .update(cx, |input, cx| input.set_value(value, window, cx));
                self.subtitle_cue_draft = None;
                self.message = None;
            }
            Err(error) => self.message = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    fn dub_is_reviewed(&self, cx: &App) -> bool {
        self.dub_reviewed_text.as_ref() == Some(&self.subtitle_text.read(cx).value())
    }

    fn dub_ready_to_generate(&self, cx: &App) -> bool {
        self.dub_speech_language().is_some()
            && (self.dub_original_transcript.is_none() || self.dub_is_reviewed(cx))
    }

    fn dub_speech_language(&self) -> Option<&'static str> {
        let target = if self.dub_original_transcript.is_some() {
            "vi"
        } else if let Some(source) = self.dub_caption_language.as_deref() {
            source
        } else {
            return Some(self.language);
        };
        let target = target.split('-').next().unwrap_or_default();
        let matches = |code: &str| {
            code.split('-')
                .next()
                .is_some_and(|base| base.eq_ignore_ascii_case(target))
        };
        if matches(self.language) {
            Some(self.language)
        } else {
            self.engine
                .languages()
                .iter()
                .find(|language| matches(language.code))
                .map(|language| language.code)
        }
    }

    fn context_notice(&self, ai: bool) -> &'static str {
        if !ai {
            self.tr(
                "Google Dịch chỉ nhận lời thoại. Chọn AI để dùng ngữ cảnh.",
                "Google receives cue text only. Choose AI for context.",
            )
        } else if self.library.mode == ocr::Mode::Vision {
            self.tr(
                "Nhà cung cấp AI nhận lời thoại, chữ OCR và tối đa 2 ảnh mỗi 12 câu.",
                "Your AI route receives cues, OCR text and up to 2 video frames per 12 cues.",
            )
        } else if self.library.mode != ocr::Mode::Whisper && !self.library.evidence.is_empty() {
            self.tr(
                "AI nhận lời thoại và chữ OCR theo thời gian. Không gửi ảnh.",
                "AI receives captions and timed OCR text. No images are sent.",
            )
        } else {
            self.tr(
                "AI nhận lời thoại. Không gửi ảnh.",
                "AI receives cue text. No images are sent.",
            )
        }
    }

    fn dub_translate_panel(
        &self,
        count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let uses_api = self.dub_translation_uses_api;
        let google = self.tr("Google Dịch (trực tuyến)", "Google Translate (online)");
        let api = self.tr("Nhà cung cấp AI (ezRouter)", "AI provider (ezRouter)");
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_3()
            .child(
                div()
                    .font_semibold()
                    .child(self.tr("Dịch sang tiếng Việt", "Translate to Vietnamese")),
            )
            .child(
                Button::new("dub-translator")
                    .outline()
                    .dropdown_caret(true)
                    .label(if uses_api { api } else { google })
                    .disabled(self.busy)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (use_api, label) in [(false, google), (true, api)] {
                            let studio = studio.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .checked(uses_api == use_api)
                                    .on_click(move |_, _, cx| {
                                        let _ = studio.update(cx, |state, cx| {
                                            state.dub_translation_uses_api = use_api;
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .when(uses_api, |panel| {
                panel.child(self.dub_ai_provider("dub-translation-provider", cx))
            })
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(self.context_notice(uses_api)),
            )
            .child(
                Button::new("dub-translate")
                    .primary()
                    .label(self.tr("Dịch phụ đề", "Translate cues"))
                    .disabled(
                        self.busy
                            || self.dub_download.is_some()
                            || self.dub_transcribe.is_some()
                            || self.subtitle_cue_draft.is_some()
                            || count == 0
                            || (uses_api && !self.ai_profiles.has_selection()),
                    )
                    .on_click(cx.listener(|state, _, window, cx| {
                        state.start_dub_ai(false, false, window, cx)
                    })),
            )
            .when(self.dub_original_transcript.is_some(), |panel| {
                panel.child(
                    Button::new("dub-review-cues")
                        .outline()
                        .label(self.tr("Xem lại phụ đề đã dịch", "Review translated cues"))
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.dub_inspector = DubInspector::Review;
                            cx.notify();
                        })),
                )
            })
    }

    fn dub_review_panel(
        &self,
        translated: bool,
        reviewed: bool,
        editing: bool,
        count: usize,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let muted = cx.theme().muted_foreground;
        if !translated {
            return v_flex()
                .gap_3()
                .child(div().text_sm().text_color(muted).child(self.tr(
                    "Dịch phụ đề để xem lại bản tiếng Việt.",
                    "Translate the cues to start reviewing the Vietnamese draft.",
                )))
                .child(
                    Button::new("dub-review-translate")
                        .outline()
                        .label(self.tr("Mở bước dịch", "Go to Translate"))
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.dub_inspector = DubInspector::Translate;
                            cx.notify();
                        })),
                );
        }

        v_flex().gap_3()
            .child(self.dub_ai_provider("dub-review-provider", cx))
            .child(div().text_sm().text_color(muted).child(self.tr(
                "AI đối chiếu lời gốc, chữ trên video và thời lượng để sửa bản dịch, rút gọn câu dài.",
                "AI checks meaning, names and speaker context. It uses cue timing and available take lengths to shorten rushed lines before dubbing.",
            )))
            .child(div().text_sm().text_color(muted).child(self.context_notice(true)))
            .child(Button::new("dub-ai-review").primary()
                .label(self.tr("Duyệt bằng AI", "Review with AI"))
                .disabled(self.busy || self.dub_transcribe.is_some() || editing || count == 0 || !self.ai_profiles.has_selection())
                .on_click(cx.listener(|state, _, window, cx| state.start_dub_ai(true,false, window, cx))))
            .child(Button::new("dub-review-generate").outline()
                .label(self.tr("AI duyệt và lồng tiếng","AI review & dub"))
                .disabled(self.busy || self.dub_transcribe.is_some() || editing || count==0 || !self.ai_profiles.has_selection() || self.worker.is_none() || self.store.is_none() || self.dub_speech_language().is_none())
                .on_click(cx.listener(|s,_,window,cx|s.start_dub_ai(true,true,window,cx))))
            .child(Button::new("dub-mark-reviewed").outline()
                .label(if reviewed {
                    self.tr("Đã duyệt", "Reviewed")
                } else {
                    self.tr("Đánh dấu đã duyệt", "Mark reviewed")
                })
                .disabled(self.busy || self.dub_transcribe.is_some() || editing || count == 0 || reviewed)
                .on_click(cx.listener(|state, _, _, cx| {
                    state.dub_reviewed_text = Some(state.subtitle_text.read(cx).value());
                    state.save_video(cx);
                    cx.notify();
                })))
    }

    fn dub_ai_provider(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        v_flex()
            .gap_2()
            .child(self.ai_provider_picker(id, cx))
            .when(
                self.ai_profiles.has_selection() && self.ai_profiles.route().is_err(),
                |panel| {
                    panel.child(div().text_sm().child(self.tr(
                        "Nhập lại khóa API trong phần quản lý nhà cung cấp cho phiên này.",
                        "Re-enter the API key in Manage AI providers for this session.",
                    )))
                },
            )
            .child(
                Button::new((id, 1usize))
                    .ghost()
                    .label(self.tr("Quản lý nhà cung cấp AI…", "Manage AI providers…"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|state, _, _, cx| state.open_ai_providers(cx))),
            )
    }

    fn dub_ai_progress(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        self.dub_translation_progress
            .as_ref()
            .map(|(progress, count, started)| {
                let finished = progress.complete.load(Ordering::Relaxed);
                let percent = (finished * 100 / count) as f32;
                v_flex()
                    .gap_2()
                    .child(div().text_sm().child(format!(
                        "{finished}/{count} · {percent:.0}% · {}s",
                        started.elapsed().as_secs()
                    )))
                    .child(
                        div()
                            .text_sm()
                            .child(if progress.cancelled.load(Ordering::Relaxed) {
                                self.tr("Đang hủy…", "Cancelling…").to_string()
                            } else {
                                format!(
                                    "{} {}–{}",
                                    self.tr("Đang xử lý câu", "Processing cues"),
                                    (finished + 1).min(*count),
                                    (finished + 12).min(*count)
                                )
                            }),
                    )
                    .child(
                        Progress::new("dub-translation-progress")
                            .value(percent)
                            .accessibility_label(
                                self.tr("Tiến độ phụ đề", "Subtitle processing progress"),
                            ),
                    )
                    .child(
                        Button::new("dub-translation-cancel")
                            .ghost()
                            .label(self.tr("Hủy", "Cancel"))
                            .disabled(progress.cancelled.load(Ordering::Relaxed))
                            .on_click(cx.listener(|state, _, _, cx| {
                                if let Some((progress, _, _)) = &state.dub_translation_progress {
                                    progress.cancelled.store(true, Ordering::Relaxed);
                                    cx.notify();
                                }
                            })),
                    )
            })
    }

    fn start_dub_ai(
        &mut self,
        review: bool,
        auto_dub: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy
            || self.dub_download.is_some()
            || self.dub_transcribe.is_some()
            || self.subtitle_cue_draft.is_some()
        {
            return;
        }
        let current = self.subtitle_text.read(cx).value().to_string();
        let original = self
            .dub_original_transcript
            .clone()
            .unwrap_or_else(|| current.clone());
        let input = if review { &current } else { &original };
        let Ok(cues) = subtitles::parse(input) else {
            return;
        };
        if cues.is_empty() {
            return;
        }
        let work = if review {
            let Some(source) = &self.dub_original_transcript else {
                return;
            };
            let Ok(source) = subtitles::parse(source) else {
                return;
            };
            dub_translation::Work::Review(source)
        } else {
            dub_translation::Work::Translate
        };
        let provider = if review || self.dub_translation_uses_api {
            match self.ai_profiles.route() {
                Ok(route) => dub_translation::Provider::Routed(route),
                Err(error) => {
                    self.message = Some(error.to_string());
                    cx.notify();
                    return;
                }
            }
        } else {
            dub_translation::Provider::Google
        };
        let rendered = &self.dub_player.take_captions;
        let take = self
            .selected
            .as_ref()
            .filter(|t| self.library.takes.contains(&t.id));
        let spoken_ms = if review && take.is_some() && cues.len() == rendered.len() {
            let report = take.and_then(|t| t.fit.as_ref());
            cues.iter()
                .zip(rendered)
                .enumerate()
                .map(|(i, (draft, audio))| {
                    (draft.text == audio.text).then(|| {
                        report
                            .and_then(|r| r.natural_ms.get(i).copied())
                            .unwrap_or(audio.end_ms - audio.start_ms)
                    })
                })
                .collect()
        } else {
            vec![]
        };
        let evidence = dub_translation::Evidence {
            spoken_ms,
            lines: if self.library.mode == ocr::Mode::Whisper {
                vec![]
            } else {
                self.library.evidence.clone()
            },
            speakers: cues
                .iter()
                .map(|c| self.speakers.speaker(c).map(|id| id + 1))
                .collect(),
            vision: if self.library.mode == ocr::Mode::Vision {
                self.dub_source.clone()
            } else {
                None
            },
        };
        let progress = Arc::new(dialogue::Progress::default());
        self.dub_translation_progress =
            Some((progress.clone(), cues.len(), std::time::Instant::now()));
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let worker_progress = progress.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    dub_translation::process(cues, provider, work, evidence, &worker_progress)
                })
                .await;
            let _ = this.update_in(cx, |state, window, cx| {
                state.busy = false;
                state.dub_translation_progress = None;
                if progress.cancelled.load(Ordering::Relaxed) {
                    state.message = Some(
                        state
                            .tr("Đã hủy xử lý phụ đề.", "Subtitle processing cancelled.")
                            .into(),
                    );
                } else {
                    match result {
                        Ok(_)
                            if state.subtitle_text.read(cx).value().as_ref()
                                != current.as_str() =>
                        {
                            state.message = Some(
                                state
                                    .tr(
                                        "Phụ đề đã thay đổi, giữ bản hiện tại.",
                                        "Captions changed. Kept the current edit.",
                                    )
                                    .into(),
                            );
                        }
                        Ok(cues) => {
                            state.subtitle_text.update(cx, |input, cx| {
                                input.set_value(subtitles::srt(&cues), window, cx);
                            });
                            state.dub_original_transcript = Some(original);
                            state.dub_reviewed_text =
                                review.then(|| state.subtitle_text.read(cx).value());
                            state.subtitle_show_source = false;
                            state.save_video(cx);
                            state.dub_inspector = if review {
                                DubInspector::Dub
                            } else {
                                DubInspector::Review
                            };
                            if state
                                .selected
                                .as_ref()
                                .is_some_and(|take| take.has_subtitles)
                            {
                                state.playback = None;
                                state.selected = None;
                                if state.dub_player.uses_dubbed_audio() {
                                    state.refresh_dub_take();
                                }
                            }
                            if auto_dub {
                                state.run_srt(cx);
                                return;
                            }
                            state.message = Some(
                                if review {
                                    state.tr(
                                        "AI đã sửa và duyệt phụ đề. Có thể lồng tiếng.",
                                        "AI corrections approved. Ready to dub.",
                                    )
                                } else {
                                    state.tr(
                                        "Đã dịch. Hãy xem lại phụ đề.",
                                        "Translation ready. Review the Vietnamese cues.",
                                    )
                                }
                                .into(),
                            );
                        }
                        Err(error) => state.message = Some(format!("{error:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                if !this
                    .update(cx, |state, cx| {
                        if state.dub_translation_progress.is_none() {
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

    fn import_srt(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.dub_transcribe.is_some() {
            return;
        }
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
                        Ok(Some(text))
                            if state.subtitle_text.read(cx).value() == original
                                && state.subtitle_cue_draft.is_none()
                                && !state.busy
                                && state.dub_transcribe.is_none() =>
                        {
                            state
                                .subtitle_text
                                .update(cx, |input, cx| input.set_value(text, window, cx));
                            state.subtitle_show_source = false;
                            state.dub_original_transcript = None;
                            state.dub_caption_language = None;
                            state.dub_reviewed_text = None;
                            state.message = None;
                            state.save_video(cx);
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

    fn dub_mix_controls(
        &self,
        cues: &[subtitles::Cue],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let original = self.library.mix.original;
        let owner = cx.entity().downgrade();
        let muted = cx.theme().muted_foreground;
        let disabled = self.video_locked();
        let take = self
            .selected
            .as_ref()
            .filter(|t| self.library.takes.contains(&t.id));
        let rendered = &self.dub_player.take_captions;
        let matches = take.is_some()
            && !cues.is_empty()
            && cues.len() == rendered.len()
            && cues.iter().zip(rendered).all(|(a, b)| a.text == b.text);
        let late = cues
            .iter()
            .zip(rendered)
            .filter(|(a, b)| a.start_ms.abs_diff(b.start_ms) > 1 || b.end_ms > a.end_ms + 1)
            .count();
        let report = take.and_then(|t| t.fit.as_ref());
        let label = |v: u8| format!("{v}%  (−{}%)", 100 - v);
        v_flex()
            .gap_2()
            .child(
                div()
                    .font_semibold()
                    .child(self.tr("Âm lượng gốc khi lồng tiếng", "Original volume in dub")),
            )
            .child(
                Button::new("dub-mix-volume")
                    .outline()
                    .dropdown_caret(true)
                    .label(label(original))
                    .disabled(self.video_export.is_some())
                    .dropdown_menu(move |mut menu, _, _| {
                        for level in [100, 90, 75, 60, 50, 40, 30, 25, 20, 15, 10, 5, 0] {
                            let owner = owner.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label(level))
                                    .checked(original == level)
                                    .on_click(move |_, window, cx| {
                                        let _ = owner.update(cx, |s, cx| {
                                            s.library.mix.original = level;
                                            if s.dub_player.uses_dubbed_audio()
                                                && s.dub_player.is_playing()
                                            {
                                                s.seek_dub_player(
                                                    s.dub_player.position_ms,
                                                    true,
                                                    window,
                                                    cx,
                                                );
                                            }
                                            s.save_video(cx);
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .when(self.dub_source.is_some(), |panel| {
                panel
                    .child(
                        Checkbox::new("dub-fit")
                            .checked(self.library.mix.fit)
                            .disabled(disabled)
                            .label(self.tr("Khớp từng câu khi tạo", "Auto-fit new cues"))
                            .on_change(cx.listener(|s, value, _, cx| {
                                s.library.mix.fit = *value;
                                s.save_video(cx);
                                cx.notify();
                            })),
                    )
                    .child(div().text_sm().text_color(muted).child(self.tr(
                        "Tăng tốc câu dài, giữ cao độ. Cần FFmpeg.",
                        "Speeds up long lines without changing pitch. Requires FFmpeg.",
                    )))
            })
            .when(matches, |panel| {
                panel.child(div().text_sm().child(if late == 0 {
                    format!(
                        "{} · {}/{}",
                        self.tr("Khớp thời gian", "On time"),
                        cues.len(),
                        cues.len()
                    )
                } else {
                    format!(
                        "{} {late} / {}",
                        self.tr("Câu lệch thời gian:", "Outside timing:"),
                        cues.len()
                    )
                }))
            })
            .when(matches && late > 0, |panel| {
                panel.child(
                    Button::new("fit-existing-take")
                        .outline()
                        .disabled(disabled)
                        .label(self.tr("Tạo bản khớp thời gian", "Fit take to timeline"))
                        .on_click(cx.listener(|s, _, _, cx| s.fit_dub_take(cx))),
                )
            })
            .when(self.dub_original_transcript.is_some(), |panel| {
                panel
                    .child(
                        Button::new("dub-review-fit")
                            .outline()
                            .label(self.tr("AI duyệt và lồng tiếng", "AI review & dub"))
                            .disabled(
                                disabled
                                    || cues.is_empty()
                                    || !self.ai_profiles.has_selection()
                                    || self.dub_speech_language().is_none()
                                    || self.worker.is_none()
                                    || self.store.is_none(),
                            )
                            .on_click(cx.listener(|s, _, window, cx| {
                                s.start_dub_ai(true, true, window, cx)
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(self.context_notice(true)),
                    )
            })
            .children(report.filter(|r| matches && r.adjusted > 0).map(|r| {
                let mut summary = format!(
                    "{} {} · {} {:.2}×",
                    self.tr("Đã tăng tốc:", "Sped up:"),
                    r.adjusted,
                    self.tr("tối đa", "peak"),
                    r.fastest
                );
                if !r.rapid.is_empty() {
                    let ids = r
                        .rapid
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(", ");
                    summary.push_str(&format!(
                        " · {} {ids}",
                        self.tr("Kiểm tra câu trên 1,5×:", "Check lines over 1.5×:")
                    ));
                }
                div().text_sm().text_color(muted).child(summary)
            }))
    }

    fn fit_dub_take(&mut self, cx: &mut Context<Self>) {
        if self.video_locked() {
            return;
        }
        let (Some(store), Some(take)) = (self.store.clone(), self.selected.clone()) else {
            return;
        };
        if !self.library.takes.contains(&take.id) {
            return;
        }
        let script = self.subtitle_text.read(cx).value().to_string();
        let Ok(cues) = subtitles::parse(&script) else {
            return;
        };
        let ids = self
            .speakers
            .rendered
            .as_ref()
            .filter(|(id, _)| *id == take.id)
            .map(|(_, ids)| ids.clone())
            .unwrap_or_else(|| cues.iter().map(|c| self.speakers.speaker(c)).collect());
        let progress = Arc::new(dialogue::Progress::default());
        let worker = progress.clone();
        let (send, recv) = futures_channel::oneshot::channel();
        cx.background_executor()
            .spawn(async move {
                let _ = send.send(store.refit(take, &script, &worker));
            })
            .detach();
        self.await_dub(recv, progress, cues.len(), ids, cx);
    }

    fn run_srt(&mut self, cx: &mut Context<Self>) {
        if self.busy
            || self.dub_transcribe.is_some()
            || self.subtitle_cue_draft.is_some()
            || self.store.is_none()
            || !self.dub_ready_to_generate(cx)
        {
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
        let Some(language) = self.dub_speech_language() else {
            return;
        };
        let request = Request {
            engine: self.engine,
            voice: if language == self.language {
                self.current_voice().to_owned()
            } else {
                voice_catalog::voice_for_language(self.engine, self.voice, language).to_owned()
            },
            language: Some(language.into()),
            speed: self.speed as f32 / 100.0,
            text: first.text.clone(),
        };
        let count = cues.len();
        let progress = Arc::new(dialogue::Progress::default());
        let speaker_ids: Vec<_> = cues.iter().map(|c| self.speakers.speaker(c)).collect();
        let receiver = match worker.subtitles(
            request,
            subtitles::Job {
                voices: self.speakers.plan(&cues, self.engine, language),
                cues,
                progress: progress.clone(),
            },
            source.to_string(),
            self.dub_source.is_some() && self.library.mix.fit,
        ) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.await_dub(receiver, progress, count, speaker_ids, cx);
    }

    fn await_dub(
        &mut self,
        receiver: futures_channel::oneshot::Receiver<Result<Take>>,
        progress: Arc<dialogue::Progress>,
        count: usize,
        speaker_ids: Vec<Option<usize>>,
        cx: &mut Context<Self>,
    ) {
        self.pause_dub_player();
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
                        state.speakers.rendered = Some((take.id.clone(), speaker_ids));
                        state.selected = Some(take.clone());
                        state.library.takes.insert(0, take.id.clone());
                        state.library.rendered_text = Some(state.subtitle_text.read(cx).value());
                        state.takes.insert(0, take);
                        state.save_video(cx);
                        state.refresh_dub_take();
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

impl Studio {
    fn detect_speakers(&mut self, cx: &mut Context<Self>) {
        if self.busy
            || self.dub_transcribe.is_some()
            || self.dub_download.is_some()
            || self.dub_choosing
        {
            return;
        }
        let (Some(video), Some(store)) = (self.dub_source.clone(), self.store.as_ref()) else {
            return;
        };
        let requested = self.speakers.requested;
        let model = self.speakers.model;
        let root = store.root().to_owned();

        let p = Arc::new(speech::Progress::new(!self.speakers_cpu));
        self.dub_transcribe = Some(p.clone());
        self.message = None;
        self.watch_speech(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let progress = p.clone();
            let source = video.clone();
            let result = cx
                .background_executor()
                .spawn(async move { speakers::detect(&video, &root, &progress, requested, model) })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.dub_transcribe = None;
                if !p.cancelled.load(Ordering::Relaxed)
                    && state.dub_source.as_ref() == Some(&source)
                {
                    match result {
                        Ok(cast) => {
                            state.message = Some(format!(
                                "{} · {}",
                                state.tr("Người nói", "Speakers"),
                                p.device()
                            ));
                            state.speakers = cast;
                            state.save_video(cx);
                        }
                        Err(error) => state.message = Some(format!("{error:#}")),
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }

    fn speakers_panel(
        &self,
        cues: &[subtitles::Cue],
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let disabled = self.busy
            || self.dub_transcribe.is_some()
            || self.dub_download.is_some()
            || self.dub_choosing;
        let studio = cx.entity().downgrade();
        let requested = self.speakers.requested;
        let auto = self.tr("Tự động", "Auto");
        let count_label = self.tr("Số người nói", "Speaker count");
        let owner = studio.clone();
        let selected = self.speakers.model;
        let model_label = |m| match m {
            diarize::Model::CamPlus => "CAM++",
            diarize::Model::ERes2Net => "ERes2Net",
        };
        let model_picker = Button::new("speaker-model")
            .outline()
            .dropdown_caret(true)
            .disabled(disabled)
            .label(format!(
                "{} · {}",
                self.tr("Mô hình", "Model"),
                model_label(selected)
            ))
            .dropdown_menu(move |mut menu, _, _| {
                for model in [diarize::Model::CamPlus, diarize::Model::ERes2Net] {
                    let weak = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(model_label(model))
                            .checked(model == selected)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |s, cx| {
                                    s.speakers.model = model;
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });
        let mut panel = v_flex()
            .gap_2()
            .child(model_picker)
            .child(
                Button::new("speaker-count")
                    .outline()
                    .dropdown_caret(true)
                    .disabled(disabled)
                    .label(format!(
                        "{count_label} · {}",
                        requested.map_or_else(|| auto.to_owned(), |n| n.to_string())
                    ))
                    .dropdown_menu(move |mut menu, _, _| {
                        for value in std::iter::once(None).chain((1u8..=16).map(Some)) {
                            let owner = studio.clone();
                            menu = menu.item(
                                PopupMenuItem::new(
                                    value.map_or_else(|| auto.to_owned(), |n| n.to_string()),
                                )
                                .checked(value == requested)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |s, cx| {
                                        s.speakers.requested = value;
                                        cx.notify();
                                    });
                                }),
                            );
                        }
                        menu
                    }),
            )
            .child(
                Button::new("detect-speakers")
                    .primary()
                    .label(self.tr("Phân tích người nói", "Detect speakers"))
                    .disabled(disabled || self.dub_source.is_none())
                    .on_click(cx.listener(|s, _, _, cx| s.detect_speakers(cx))),
            );
        let cast = &self.speakers;
        if cast.count == 0 {
            let mb = if selected == diarize::Model::CamPlus {
                35
            } else {
                47
            };
            return panel.child(div().text_sm().child(format!(
                "{} {mb} MB.",
                self.tr(
                    "Phân tích trên máy. Lần đầu tải",
                    "Local analysis. First use downloads"
                )
            )));
        }
        if self.dub_transcribe.is_some() {
            return panel;
        }
        let prefix = self.tr("Người nói", "Speaker");
        let default = self.tr("Giọng mặc định", "Default voice");
        let choices = voice_catalog::visible(
            self.engine,
            self.dub_speech_language().unwrap_or(self.language),
            voice_catalog::VoiceFilter::All,
            "",
        );
        let count = cast.count;
        panel = panel.child(
            div()
                .text_sm()
                .child(format!("{} · {count}", self.tr("Đã phát hiện", "Detected"))),
        );
        panel = panel.child(
            Button::new("clear-speakers")
                .ghost()
                .label(self.tr("Xóa phân vai", "Clear assignments"))
                .disabled(disabled)
                .on_click(cx.listener(|s, _, _, cx| {
                    s.speakers = Default::default();
                    cx.notify()
                })),
        );
        if let Some(index) = active_cue(cues, self.dub_player.position_ms) {
            let c = &cues[index];
            let key = (c.start_ms, c.end_ms);
            let current = cast.speaker(c);
            let studio = cx.entity().downgrade();
            panel = panel.child(
                Button::new("cue-speaker")
                    .outline()
                    .dropdown_caret(true)
                    .disabled(disabled)
                    .label(format!(
                        "#{} · {}",
                        index + 1,
                        current
                            .map_or_else(|| default.to_string(), |i| format!("{prefix} {}", i + 1))
                    ))
                    .dropdown_menu(move |mut menu, _, _| {
                        for i in 0..count {
                            let owner = studio.clone();
                            menu = menu.item(
                                PopupMenuItem::new(format!("{prefix} {}", i + 1))
                                    .checked(current == Some(i))
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |s, cx| {
                                            s.speakers.assignments.insert(key, i);
                                            cx.notify()
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            );
        }
        let ids = cast
            .rendered
            .as_ref()
            .filter(|(key, _)| self.selected.as_ref().is_some_and(|t| &t.id == key))
            .map(|(_, ids)| ids.as_slice())
            .unwrap_or_default();
        let mut rows: Vec<_> = (0..count)
            .map(|id| {
                let total: u64 = cast
                    .turns
                    .iter()
                    .filter(|t| t.2 == id)
                    .map(|t| t.1 - t.0)
                    .sum();
                (id, total)
            })
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.1));
        for (id, total) in rows {
            let Some(&(start, end, _)) = cast
                .turns
                .iter()
                .filter(|t| t.2 == id)
                .max_by_key(|t| t.1 - t.0)
            else {
                continue;
            };
            let studio = cx.entity().downgrade();
            let engine = self.engine;
            let mut options = Vec::new();
            if engine == Engine::Turbo
                && let Some(suggestion) = cast.suggestions.get(id)
            {
                let auto = self.tr("Tự động", "Auto");
                let row = suggestion.row;
                let gender = row
                    .gender
                    .map(|g| format!(" · {}", g.label(self.english)))
                    .unwrap_or_default();
                options.push((None, format!("{auto} · {}{gender}", row.voice.label)));
            }
            options.push((Some(None), default.to_owned()));
            options.extend(
                choices
                    .iter()
                    .map(|r| (Some(Some(r.voice.id)), r.voice.label.to_owned())),
            );
            let selected = cast
                .voices
                .get(&(id, engine))
                .copied()
                .or_else(|| (engine != Engine::Turbo).then_some(None));
            let label = options
                .iter()
                .find(|r| r.0 == selected)
                .map(|r| r.1.clone())
                .unwrap_or_else(|| default.to_owned());
            let preview = ids
                .iter()
                .enumerate()
                .filter(|(_, v)| **v == Some(id))
                .filter_map(|(i, _)| self.dub_player.take_captions.get(i))
                .max_by_key(|c| c.end_ms - c.start_ms)
                .map(|c| (c.start_ms, c.end_ms));
            panel = panel.child(
                v_flex()
                    .gap_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(div().text_sm().font_semibold().child(format!(
                        "{prefix} {} · {}:{:02}",
                        id + 1,
                        total / 60000,
                        total / 1000 % 60
                    )))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new(("source-turn", id))
                                    .ghost()
                                    .label(self.tr("Gốc", "Original"))
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.speakers.solo = None;
                                        s.speakers.muted.remove(&id);
                                        s.switch_dub_version(false, w, cx);
                                        s.play_dub_cue(start, end.min(start + 8000), w, cx)
                                    })),
                            )
                            .child(
                                Button::new(("dub-turn", id))
                                    .ghost()
                                    .label(self.tr("Đã lồng", "Dubbed"))
                                    .disabled(preview.is_none())
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        if let Some((a, b)) = preview {
                                            s.speakers.solo = None;
                                            s.speakers.muted.remove(&id);
                                            s.switch_dub_version(true, w, cx);
                                            s.play_dub_cue(a, b, w, cx)
                                        }
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new(("solo-speaker", id))
                                    .ghost()
                                    .selected(cast.solo == Some(id))
                                    .label("Solo")
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.speakers.solo =
                                            (s.speakers.solo != Some(id)).then_some(id);
                                        s.speakers.muted.remove(&id);
                                        cx.notify()
                                    })),
                            )
                            .child(
                                Button::new(("mute-speaker", id))
                                    .ghost()
                                    .selected(cast.muted.contains(&id))
                                    .label(self.tr("Tắt tiếng", "Mute"))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if !s.speakers.muted.remove(&id) {
                                            s.speakers.muted.insert(id);
                                        }
                                        if s.speakers.solo == Some(id) {
                                            s.speakers.solo = None
                                        }
                                        cx.notify()
                                    })),
                            ),
                    )
                    .child(
                        Button::new(("speaker-voice", id))
                            .when(engine == Engine::Turbo && selected.is_none(), |button| {
                                let hint = cast.suggestions.get(id).and_then(|s| s.pitch_hz);
                                let label = match hint {
                                    Some(hz) if !(156..190).contains(&hz) => format!(
                                        "{} {hz} Hz",
                                        self.tr("Cao độ ước tính", "Estimated pitch")
                                    ),
                                    _ => self
                                        .tr(
                                            "Chưa rõ cao độ. Chọn một giọng có sẵn.",
                                            "Pitch unclear. Using an available preset.",
                                        )
                                        .to_owned(),
                                };
                                button.tooltip(label)
                            })
                            .outline()
                            .label(label)
                            .disabled(disabled)
                            .dropdown_caret(true)
                            .dropdown_menu(move |mut menu, _, _| {
                                for (voice, name) in options.iter().cloned() {
                                    let owner = studio.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(name)
                                            .checked(voice == selected)
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |s, cx| {
                                                    if let Some(v) = voice {
                                                        s.speakers.voices.insert((id, engine), v);
                                                    } else {
                                                        s.speakers.voices.remove(&(id, engine));
                                                    }
                                                    cx.notify()
                                                });
                                            }),
                                    );
                                }
                                menu
                            }),
                    ),
            );
        }
        panel
    }
}
