use super::*;
use gpui_kit::component::input::Input;

impl Studio {
    pub(super) fn history(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let query = self.history_query.read(cx).value().trim().to_lowercase();
        let mut list = v_flex().gap_2().child(Input::new(&self.history_query));
        let mut count = 0;
        let mut selected = None;
        for (i, take) in self.takes.iter().enumerate() {
            // A new take owns its label; older takes can still use a voice that is present.
            let voice_label = take
                .voice_name
                .as_deref()
                .or_else(|| {
                    self.custom_voices
                        .iter()
                        .find(|voice| voice.id == take.voice)
                        .map(|voice| voice.name.as_str())
                })
                .unwrap_or(&take.voice);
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
            let mut row = Button::new(("take", i))
                .w_full()
                .accessibility_label(take.excerpt.clone())
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .child(div().max_w_full().truncate().child(take.excerpt.clone()))
                        .child(
                            div()
                                .text_xs()
                                .child(format!("{} · {:.1} s", take.engine, take.duration)),
                        ),
                )
                .on_click(cx.listener(move |s, _, _, cx| s.select(entry.clone(), cx)));
            row = if active { row.primary() } else { row.outline() };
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
                .child(div().font_semibold().child(take.excerpt.clone()))
                .child(div().text_sm().text_color(muted).child(format!(
                    "{} · {} · {:.1} s",
                    take.engine, voice_label, take.duration
                )))
                .child(div().text_sm().text_color(muted).child(self.tr(
                    "Dùng thanh phát bên dưới để nghe hoặc xuất tệp.",
                    "Use the player below to listen or export.",
                )))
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
                list,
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
