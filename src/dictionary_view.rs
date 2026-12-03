use super::*;
use gpui_kit::component::input::Input;

impl Studio {
    pub(super) fn dictionary_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let mut toolbar = h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                Button::new("dict-load")
                    .outline()
                    .label(self.tr("Mở CSV…", "Open CSV…"))
                    .on_click(
                        cx.listener(|state, _, window, cx| state.import_dictionary(window, cx)),
                    ),
            )
            .child(
                Button::new("dict-sample")
                    .outline()
                    .label(self.tr("Dùng mẫu", "Use example"))
                    .on_click(cx.listener(|state, _, window, cx| {
                        state.dictionary_text.update(cx, |text, cx| {
                            text.set_value(dictionary::SAMPLE, window, cx)
                        });
                        state.reset_dictionary_rule(window, cx);
                    })),
            )
            .child(
                Button::new("dict-export")
                    .outline()
                    .label(self.tr("Xuất CSV…", "Export CSV…"))
                    .on_click(cx.listener(|state, _, _, cx| state.export_dictionary(cx))),
            )
            .child(
                Button::new("dict-toggle-csv")
                    .ghost()
                    .label(if self.dictionary_csv {
                        self.tr("Xem các mục", "View entries")
                    } else {
                        self.tr("Sửa CSV", "Edit CSV")
                    })
                    .on_click(cx.listener(|state, _, window, cx| {
                        state.dictionary_csv = !state.dictionary_csv;
                        state.reset_dictionary_rule(window, cx);
                    })),
            );
        toolbar = toolbar.child(
            Button::new("dict-save")
                .primary()
                .label(if self.dictionary_saving {
                    self.tr("Đang lưu…", "Saving…")
                } else {
                    self.tr("Lưu từ điển", "Save dictionary")
                })
                .disabled(self.dictionary_saving || self.busy || self.store.is_none())
                .on_click(cx.listener(|state, _, _, cx| state.save_dictionary(cx))),
        );
        let mut content = v_flex()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Đặt cách đọc riêng cho từng từ. Thay đổi chỉ áp dụng sau khi lưu.",
                "Set how individual words are spoken. Changes take effect after Save.",
            )))
            .child(toolbar);
        let parsed = dictionary::parse(&self.dictionary_text.read(cx).value());
        if self.dictionary_csv || parsed.is_err() {
            content = content.child(Textarea::new(&self.dictionary_text).h(px(265.)));
        }
        match parsed {
            Err(error) => {
                content = content.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(format!("{error:#}")),
                )
            }
            Ok(entries) if !self.dictionary_csv => {
                content = content.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(140.))
                                .child(Input::new(&self.dictionary_word)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(140.))
                                .child(Input::new(&self.dictionary_reading)),
                        )
                        .child(
                            Checkbox::new("dict-match-case")
                                .checked(self.dictionary_match_case)
                                .label(self.tr("Phân biệt hoa/thường", "Match case"))
                                .on_change(cx.listener(|state, checked, _, cx| {
                                    state.dictionary_match_case = *checked;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("dict-apply-rule")
                                .outline()
                                .label(if self.dictionary_editing.is_some() {
                                    self.tr("Cập nhật mục", "Update entry")
                                } else {
                                    self.tr("Thêm mục", "Add entry")
                                })
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.apply_dictionary_rule(window, cx)
                                })),
                        ),
                );
                if entries.is_empty() {
                    content =
                        content.child(div().text_sm().text_color(muted).child(
                            self.tr("Chưa có mục phát âm.", "No pronunciation entries yet."),
                        ));
                }
                for (index, entry) in entries.iter().enumerate().take(100) {
                    let entry = entry.clone();
                    content = content.child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .p_2()
                            .rounded_md()
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_sm()
                                    .child(format!("{} → {}", entry.word, entry.reading)),
                            )
                            .child(
                                Button::new(("dict-edit-rule", index))
                                    .ghost()
                                    .label(self.tr("Sửa", "Edit"))
                                    .on_click(cx.listener(move |state, _, window, cx| {
                                        state.dictionary_editing = Some(index);
                                        state.dictionary_match_case = entry.match_case;
                                        state.dictionary_word.update(cx, |input, cx| {
                                            input.set_value(entry.word.clone(), window, cx)
                                        });
                                        state.dictionary_reading.update(cx, |input, cx| {
                                            input.set_value(entry.reading.clone(), window, cx)
                                        });
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(("dict-delete-rule", index))
                                    .ghost()
                                    .label(self.tr("Xóa", "Remove"))
                                    .on_click(cx.listener(move |state, _, window, cx| {
                                        let Ok(mut entries) = dictionary::parse(
                                            &state.dictionary_text.read(cx).value(),
                                        ) else {
                                            return;
                                        };
                                        if index >= entries.len() {
                                            return;
                                        }
                                        entries.remove(index);
                                        state.update_dictionary_rules(entries, window, cx);
                                    })),
                            ),
                    );
                }
                if entries.len() > 100 {
                    content = content.child(div().text_sm().text_color(muted).child(self.tr(
                        "Chỉ hiện 100 mục đầu. Dùng CSV để sửa các mục còn lại.",
                        "Showing the first 100 entries. Use CSV to edit the rest.",
                    )));
                }
            }
            _ => (),
        }
        workspace::panel(
            "dictionary-entries",
            self.tr("Từ điển phát âm", "Pronunciation dictionary"),
            content,
            cx,
        )
    }

    fn reset_dictionary_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dictionary_editing = None;
        self.dictionary_match_case = true;
        self.dictionary_word
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.dictionary_reading
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn update_dictionary_rules(
        &mut self,
        entries: Vec<dictionary::Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match dictionary::to_csv(&entries) {
            Ok(csv) => {
                self.dictionary_text
                    .update(cx, |input, cx| input.set_value(csv, window, cx));
                self.message = None;
                self.reset_dictionary_rule(window, cx);
            }
            Err(error) => self.message = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    fn apply_dictionary_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(mut entries) = dictionary::parse(&self.dictionary_text.read(cx).value()) else {
            return;
        };
        let normalize =
            |value: SharedString| value.split_whitespace().collect::<Vec<_>>().join(" ");
        let word = normalize(self.dictionary_word.read(cx).value());
        let reading = normalize(self.dictionary_reading.read(cx).value());
        if word.is_empty() || reading.is_empty() {
            self.message = Some(
                self.tr(
                    "Nhập cả từ gốc và cách đọc.",
                    "Enter both a word and its reading.",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let index = self
            .dictionary_editing
            .filter(|index| *index < entries.len());
        if entries
            .iter()
            .enumerate()
            .any(|(i, entry)| Some(i) != index && entry.word == word)
        {
            self.message = Some(
                self.tr(
                    "Từ này đã có. Chọn Sửa để cập nhật.",
                    "This word already exists. Choose Edit to update it.",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let entry = dictionary::Entry {
            word,
            reading,
            match_case: self.dictionary_match_case,
        };
        if let Some(i) = index {
            entries[i] = entry;
        } else {
            entries.push(entry);
        }
        self.update_dictionary_rules(entries, window, cx);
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
                        state.reset_dictionary_rule(window, cx);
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
