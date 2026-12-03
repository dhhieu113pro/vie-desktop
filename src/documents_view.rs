use super::*;

impl Studio {
    pub(super) fn document_page(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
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
                    .disabled(self.document_loading)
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
        let text = &document.pages[page];
        let can_speak = !self.busy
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
                                .disabled(page == 0)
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
                                .disabled(page + 1 == count)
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
        let mut preview = v_flex().gap_1().text_sm();
        if text.is_empty() {
            preview = preview.child(div().text_color(muted).child(self.tr(
                "Không có văn bản để đọc.",
                "No text was extracted from this page.",
            )));
        } else {
            let excerpt: String = text.chars().take(10_000).collect();
            for line in excerpt.lines() {
                preview = preview.child(if line.is_empty() {
                    div().h(px(10.))
                } else {
                    div().child(line.to_owned())
                });
            }
            if excerpt.len() < text.len() {
                preview = preview.child(
                    div()
                        .text_color(muted)
                        .child(self.tr("Bản xem trước đã rút gọn.", "Preview shortened.")),
                );
            }
        }
        let content = v_flex()
            .gap_3()
            .child(
                div()
                    .id("document-preview")
                    .h(px(230.))
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(border)
                    .rounded_lg()
                    .p_3()
                    .child(preview),
            )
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
                                    let text = doc.pages[state.document_page].clone();
                                    state.generate_text(&text, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("copy-document-text")
                            .outline()
                            .label(self.tr("Sao chép", "Copy text"))
                            .disabled(text.is_empty())
                            .on_click(cx.listener(|state, _, _, cx| {
                                if let Some(text) = state
                                    .document
                                    .as_ref()
                                    .and_then(|doc| doc.pages.get(state.document_page))
                                {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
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
                            .disabled(text.is_empty())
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
                self.tr("Nội dung", "Extracted text"),
                content,
                cx,
            ),
        )
    }

    pub(super) fn open_document(&mut self, requested: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.document_loading {
            return;
        }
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
                    .spawn(async move { documents::open(&path) })
                    .await?;
                Ok(Some(doc))
            }
            .await;
            let _ = this.update(cx, |state, cx| {
                state.document_loading = false;
                match result {
                    Ok(Some(doc)) => {
                        state.document = Some(doc);
                        state.document_page = 0;
                        state.page = Page::Documents;
                        state.message = None;
                    }
                    Ok(None) => {}
                    Err(err) => state.message = Some(format!("{err:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_document_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = &self.document else {
            return;
        };
        let page = doc.pages[self.document_page].clone();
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
