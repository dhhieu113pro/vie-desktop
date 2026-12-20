use super::*;
use gpui_kit::component::input::Input;
use gpui_kit::{
    assets::IconName,
    component::{Icon, Selectable},
};

impl Studio {
    pub(super) fn take_voice_label<'a>(&'a self, take: &'a Take) -> &'a str {
        take.voice_name
            .as_deref()
            .or_else(|| {
                self.custom_voices
                    .iter()
                    .find(|v| v.id == take.voice)
                    .map(|v| v.name.as_str())
            })
            .or_else(|| {
                Engine::ALL
                    .into_iter()
                    .find(|e| e.label() == take.engine)
                    .and_then(|engine| {
                        engine
                            .voices()
                            .iter()
                            .find(|v| v.id == take.voice)
                            .map(|v| voice_catalog::row(engine, v).name)
                    })
            })
            .unwrap_or(&take.voice)
    }

    pub(super) fn history(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let query = self.history_query.read(cx).value().trim().to_lowercase();
        let mut list = v_flex()
            .id("history-scroll")
            .gap_1()
            .max_h(px(if wide { 490. } else { 224. }))
            .overflow_y_scroll();
        let mut count = 0;
        let mut selected = None;
        for (i, take) in self.takes.iter().enumerate() {
            let voice_label = self.take_voice_label(take);
            if !query.is_empty()
                && ![
                    take.excerpt.as_str(),
                    voice_label,
                    &take.voice,
                    &take.engine,
                ]
                .iter()
                .any(|value| value.to_lowercase().contains(&query))
            {
                continue;
            }
            count += 1;
            let active = self
                .selected
                .as_ref()
                .is_some_and(|selection| selection.id == take.id);
            if active {
                selected = Some((i, take, voice_label));
            }
            let entry = take.clone();
            let kind = if take.has_subtitles {
                self.tr("Lồng tiếng", "Dub")
            } else {
                self.tr("Giọng đọc", "Speech")
            };
            let icon = if take.has_subtitles {
                IconName::Clapperboard
            } else {
                IconName::Mic
            };
            let row = Button::new(("take", i))
                .ghost()
                .selected(active)
                .w_full()
                .h(px(58.))
                .flex_shrink_0()
                .accessibility_label(take.excerpt.clone())
                .child(
                    h_flex()
                        .gap_3()
                        .w_full()
                        .min_w_0()
                        .child(
                            h_flex()
                                .size(px(32.))
                                .rounded_md()
                                .bg(cx.theme().muted)
                                .flex_shrink_0()
                                .justify_center()
                                .child(Icon::new(icon)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .gap_1()
                                .child(
                                    div()
                                        .max_w_full()
                                        .truncate()
                                        .font_semibold()
                                        .child(take.excerpt.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .max_w_full()
                                        .truncate()
                                        .child(format!(
                                            "{} · {} · #{}",
                                            kind,
                                            take.engine,
                                            self.takes.len() - i
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(transport::clock(take.duration)),
                        ),
                )
                .on_click(cx.listener(move |s, _, _, cx| s.select(entry.clone(), cx)));
            list = list.child(row);
        }
        if count == 0 {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(if self.takes.is_empty() {
                        self.tr("Chưa có bản thu.", "No takes yet.")
                    } else {
                        self.tr("Không tìm thấy bản thu.", "No matching takes.")
                    }),
            );
        }
        let details = if let Some((i, take, voice_label)) = selected {
            let (restore, delete) = (take.clone(), take.clone());
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_lg()
                                .font_semibold()
                                .truncate()
                                .child(take.excerpt.clone()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(format!("#{}", self.takes.len() - i)),
                        ),
                )
                .child(
                    h_flex().gap_2().flex_wrap().children(
                        [
                            take.engine.clone(),
                            voice_label.to_owned(),
                            transport::clock(take.duration),
                        ]
                        .into_iter()
                        .map(|label| {
                            div()
                                .text_xs()
                                .rounded_md()
                                .px_2()
                                .py_1()
                                .bg(cx.theme().muted)
                                .child(label)
                        }),
                    ),
                )
                .child(
                    div()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .pt_3()
                        .text_xs()
                        .text_color(muted)
                        .child(if take.has_subtitles {
                            self.tr("PHỤ ĐỀ", "CAPTIONS")
                        } else {
                            self.tr("VĂN BẢN", "SCRIPT")
                        }),
                )
                .child({
                    let cues = self.transport.cues();
                    let duration = take.duration;
                    let position = self
                        .playback
                        .as_ref()
                        .filter(|p| !p.sink.empty())
                        .map(|p| p.sink.get_pos().as_millis() as u64);
                    let active = position
                        .and_then(|ms| cues.iter().position(|c| c.start_ms <= ms && ms < c.end_ms));
                    if let Some(index) = active
                        && self.playback.as_ref().is_some_and(|p| !p.sink.is_paused())
                    {
                        self.history_cues.scroll_to_item(index);
                    }
                    v_flex()
                        .id(("history-script", i))
                        .max_h(px(268.))
                        .gap_1()
                        .track_scroll(&self.history_cues)
                        .overflow_y_scroll()
                        .text_sm()
                        .when(cues.is_empty(), |body| {
                            body.child(
                                self.transport
                                    .script()
                                    .unwrap_or_else(|| take.excerpt.clone()),
                            )
                        })
                        .children(cues.iter().enumerate().map(|(index, cue)| {
                            let start = cue.start_ms as f64 / 1000.;
                            let hover = cx.theme().muted;
                            let current = active == Some(index);
                            h_flex()
                                .id(("history-cue", index))
                                .gap_2()
                                .items_start()
                                .flex_shrink_0()
                                .px_2()
                                .py_2()
                                .rounded_md()
                                .cursor_pointer()
                                .when(current, |row| row.bg(cx.theme().muted))
                                .hover(move |row| row.bg(hover))
                                .child(
                                    div()
                                        .w(px(38.))
                                        .flex_shrink_0()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(transport::clock(start)),
                                )
                                .child(div().flex_1().min_w_0().child(cue.text.clone()))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if duration > 0. {
                                        s.seek_audio((start / duration).clamp(0., 1.) as f32, cx);
                                        if s.playback.as_ref().is_some_and(|p| p.sink.is_paused()) {
                                            s.play(cx);
                                        }
                                        cx.notify();
                                    }
                                }))
                        }))
                })
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new(("restore", i))
                                .outline()
                                .label(self.tr("Khôi phục văn bản", "Restore script"))
                                .disabled(take.source.is_none())
                                .on_click(cx.listener(move |s, _, window, cx| {
                                    s.restore_script(restore.clone(), window, cx)
                                })),
                        )
                        .child(
                            Button::new(("delete", i))
                                .outline()
                                .label(self.tr("Xóa", "Delete"))
                                .disabled(
                                    self.deleting
                                        || self.video_export.is_some()
                                        || self.mp3_exporting
                                        || self.batch_archive.is_some(),
                                )
                                .on_click(cx.listener(move |s, _, window, cx| {
                                    s.delete_take(delete.clone(), window, cx)
                                })),
                        ),
                )
        } else {
            v_flex().child(div().text_sm().text_color(muted).child(self.tr(
                "Chọn bản thu để xem chi tiết.",
                "Select a take to see its details.",
            )))
        };
        workspace::split(
            wide,
            5.,
            workspace::panel(
                "history-list-panel",
                &format!("{} ({count})", self.tr("Lịch sử", "History")),
                v_flex()
                    .gap_3()
                    .child(Input::new(&self.history_query))
                    .child(list),
                cx,
            ),
            workspace::panel(
                "history-detail-panel",
                self.tr("Chi tiết bản thu", "Take details"),
                details,
                cx,
            ),
        )
    }

    fn restore_script(&mut self, take: Take, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(store), Some(kind)) = (self.store.as_ref(), take.source) else {
            return;
        };
        let path = store.original_path(&take);
        let target = match kind {
            SourceKind::Text => self.text.clone(),
            SourceKind::Dialogue => self.dialogue_text.clone(),
            SourceKind::Subtitles => self.subtitle_text.clone(),
        };
        let initial = target.read(cx).value();
        let confirm = (!initial.trim().is_empty()).then(|| {
            window.prompt(
                PromptLevel::Info,
                self.tr(
                    "Thay bản nháp hiện tại bằng văn bản đã lưu?",
                    "Replace the current draft with the saved script?",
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
            let text = cx
                .background_executor()
                .spawn(async move { std::fs::read_to_string(path) })
                .await;
            let _ = this.update_in(cx, |state, window, cx| {
                match text {
                    Ok(text) if target.read(cx).value() == initial => {
                        if matches!(kind, SourceKind::Subtitles) {
                            if !state.save_video(cx) {
                                return;
                            }
                            state.reset_video(window, cx);
                            state.library.visible = false;
                        }
                        target.update(cx, |input, cx| input.set_value(text, window, cx));
                        state.page = match kind {
                            SourceKind::Text => Page::Studio,
                            SourceKind::Dialogue => Page::Dialogue,
                            SourceKind::Subtitles => Page::Subtitles,
                        };
                        state.message = None;
                    }
                    Ok(_) => {
                        state.message = Some(
                            state
                                .tr(
                                    "Bản nháp đã thay đổi; không ghi đè.",
                                    "The draft changed; it was not replaced.",
                                )
                                .into(),
                        )
                    }
                    Err(error) => state.message = Some(format!("{error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_take(&mut self, take: Take, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        if self.deleting
            || self.video_export.is_some()
            || self.mp3_exporting
            || self.batch_archive.is_some()
        {
            return;
        }
        self.deleting = true;
        cx.notify();
        let answer = window.prompt(
            PromptLevel::Warning,
            self.tr(
                "Xóa vĩnh viễn bản thu này?",
                "Permanently delete this take?",
            ),
            Some(self.tr(
                "Tệp đã xuất không bị xóa.",
                "Exported copies are not deleted.",
            )),
            &[
                self.tr("Hủy", "Cancel"),
                self.tr("Xóa bản thu", "Delete take"),
            ],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(1) {
                let _ = this.update(cx, |state, cx| {
                    state.deleting = false;
                    cx.notify();
                });
                return;
            }
            let id = take.id.clone();
            let alive = this.update(cx, |state, cx| {
                if state
                    .selected
                    .as_ref()
                    .is_some_and(|selected| selected.id == id)
                {
                    state.playback = None;
                    state.selected = None;
                }
                cx.notify();
            });
            if alive.is_err() {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move { store.remove(&take) })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.deleting = false;
                state.message = Some(match result {
                    Ok(()) => {
                        state.takes.retain(|take| take.id != id);
                        state.batch_takes.retain(|item| item.take.id != id);
                        state.tr("Đã xóa bản thu.", "Take deleted.").into()
                    }
                    Err(error) => format!("{error:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
