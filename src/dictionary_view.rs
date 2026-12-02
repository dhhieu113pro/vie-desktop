use super::*;

impl Studio {
    pub(super) fn dictionary_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex().gap_4()
            .child(div().text_2xl().font_semibold().child(self.tr("Từ điển phát âm", "Pronunciation dictionary")))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(self.tr(
                "Nhập CSV với ba cột: từ gốc, cách đọc, phân biệt hoa thường. Chỉ áp dụng sau khi lưu.",
                "Edit CSV with word, reading, and match-case columns. Changes take effect after Save.",
            )))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("dict-load").outline().label(self.tr("Mở CSV…", "Open CSV…"))
                    .on_click(cx.listener(|state, _, window, cx| state.import_dictionary(window, cx))))
                .child(Button::new("dict-sample").outline().label(self.tr("Thay bằng mẫu", "Replace with example"))
                    .on_click(cx.listener(|state, _, window, cx| {
                        state.dictionary_text.update(cx, |text, cx| text.set_value(dictionary::SAMPLE, window, cx));
                        cx.notify();
                    })))
                .child(Button::new("dict-export").outline().label(self.tr("Xuất CSV…", "Export CSV…"))
                    .on_click(cx.listener(|state, _, _, cx| state.export_dictionary(cx)))))
            .child(Textarea::new(&self.dictionary_text).h(px(265.)))
            .child(Button::new("dict-save").primary().label(if self.dictionary_saving {
                self.tr("Đang lưu…", "Saving…")
            } else {
                self.tr("Lưu từ điển", "Save dictionary")
            })
                .disabled(self.dictionary_saving || self.busy || self.store.is_none())
                .on_click(cx.listener(|state, _, _, cx| state.save_dictionary(cx))))
    }

    fn import_dictionary(&mut self, window: &Window, cx: &mut Context<Self>) {
        let initial = self.dictionary_text.read(cx).value();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.tr("Mở từ điển CSV", "Open dictionary CSV").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let Some(path) = picker.await??.and_then(|paths| paths.into_iter().next()) else {
                    return Ok::<_, anyhow::Error>(None);
                };
                let text = cx
                    .background_executor()
                    .spawn(async move {
                        let text = text_import::read_ext(&path, "csv")?;
                        dictionary::parse(&text)?;
                        Ok::<_, anyhow::Error>(text)
                    })
                    .await?;
                Ok(Some(text))
            }
            .await;
            let _ = this.update_in(cx, |state, window, cx| {
                match result {
                    Ok(Some(text)) if state.dictionary_text.read(cx).value() == initial => {
                        state
                            .dictionary_text
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                        state.message = Some(
                            state
                                .tr("Đã mở. Bấm lưu để áp dụng.", "Opened. Save to apply.")
                                .into(),
                        );
                    }
                    Ok(Some(_)) => {
                        state.message = Some(
                            state
                                .tr(
                                    "Bản nháp đã thay đổi. Hãy mở lại tệp.",
                                    "The draft changed. Open the file again to replace it.",
                                )
                                .into(),
                        )
                    }
                    Ok(None) => return,
                    Err(error) => state.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_dictionary(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        if self.dictionary_saving || self.busy {
            return;
        }
        let root = store.root().to_owned();
        let text = self.dictionary_text.read(cx).value().to_string();
        self.dictionary_saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { dictionary::save(&root, &text) })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.dictionary_saving = false;
                state.message = Some(match result {
                    Ok(count) => {
                        format!("{}: {count}", state.tr("Đã lưu số quy tắc", "Rules saved"))
                    }
                    Err(error) => format!("{error:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn export_dictionary(&mut self, cx: &mut Context<Self>) {
        let text = self.dictionary_text.read(cx).value().to_string();
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let picker = cx.prompt_for_new_path(&dir, Some("vie-pronunciation.csv"));
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok::<_, anyhow::Error>(false);
                };
                let path = if path.extension().is_none() {
                    path.with_extension("csv")
                } else {
                    path
                };
                cx.background_executor()
                    .spawn(async move {
                        dictionary::parse(&text)?;
                        dictionary::write_csv(&path, &text, true)
                    })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |state, cx| {
                state.message = Some(match result {
                    Ok(true) => state.tr("Đã xuất CSV.", "CSV exported.").into(),
                    Ok(false) => return,
                    Err(error) => format!("{error:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }
}
