use super::*;
use gpui_kit::component::input::Input;

impl Studio {
    pub(super) fn current_voice(&self) -> &str {
        self.selected_clone
            .as_deref()
            .filter(|_| self.engine == Engine::Turbo)
            .unwrap_or(self.voice)
    }

    pub(super) fn current_voice_label(&self) -> &str {
        self.custom_voices
            .iter()
            .find(|voice| voice.id == self.current_voice())
            .map(|voice| voice.name.as_str())
            .unwrap_or_else(|| {
                self.engine
                    .voices()
                    .iter()
                    .find(|voice| voice.id == self.voice)
                    .map_or(self.voice, |voice| voice.label)
            })
    }

    pub(super) fn select_clone(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.custom_voices.iter().any(|voice| voice.id == id) {
            return;
        }
        self.set_engine(Engine::Turbo, window, cx);
        self.audition.stop();
        self.selected_clone = Some(id.to_owned());
        self.save_preferences();
        self.message = None;
        cx.notify();
    }

    pub(super) fn clone_info(
        &self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let source = self
            .clone_source
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                self.tr("Chưa chọn bản thu.", "No recording selected.")
                    .into()
            });
        let installed = self
            .store
            .as_ref()
            .and_then(|store| models::Roots::from_env(store.root().to_owned()).ok())
            .is_some_and(|roots| roots.resolve(Engine::Turbo).0 != models::Source::Missing);
        let upload = v_flex().gap_3()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Chọn WAV mono hoặc stereo có lời nói rõ. Vie dùng tối đa 8 giây đầu, xử lý ngoại tuyến và chỉ lưu dữ liệu giọng được tạo, không sao chép tệp WAV.",
                "Choose a mono or stereo WAV with clear speech. Vie uses up to the first 8 seconds offline and saves only the derived voice, not a copy of the WAV.",
            )))
            .when(!installed, |col| col.child(
                Button::new("clone-setup").outline()
                    .label(self.tr("Cài VieNeu Turbo trong Thiết lập", "Install VieNeu Turbo in Setup"))
                    .on_click(cx.listener(|s, _, _, cx| { s.page = Page::Setup; cx.notify(); }))))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("clone-reference").outline()
                    .label(self.tr("Chọn WAV…", "Choose WAV…"))
                    .disabled(self.busy || self.clone_choosing)
                    .on_click(cx.listener(|s, _, _, cx| s.choose_clone_wav(cx))))
                .child(div().text_sm().text_color(muted).child(source)))
            .child(Input::new(&self.clone_name))
            .child(Checkbox::new("clone-denoise")
                .label(self.tr("Giảm tạp âm", "Reduce background noise"))
                .checked(self.clone_denoise).disabled(self.busy)
                .on_change(cx.listener(|s, checked, _, cx| { s.clone_denoise = *checked; cx.notify(); })))
            .child(Checkbox::new("clone-consent")
                .label(self.tr("Đây là giọng của tôi hoặc tôi có quyền sử dụng.", "This is my voice, or I have permission to use it."))
                .checked(self.clone_consent).disabled(self.busy)
                .on_change(cx.listener(|s, checked, _, cx| { s.clone_consent = *checked; cx.notify(); })))
            .child(Button::new("clone-enroll").primary()
                .label(if self.clone_enrolling { self.tr("Đang tạo giọng…", "Creating voice…") } else { self.tr("Tạo giọng", "Create voice") })
                .disabled(!installed || self.busy || self.clone_choosing || !self.clone_consent ||
                    self.clone_source.is_none() || self.worker.is_none() ||
                    custom_voices::name(&self.clone_name.read(cx).value()).is_err())
                .on_click(cx.listener(|s, _, window, cx| s.enroll_clone(window, cx))));
        let mut list = v_flex().gap_2();
        if self.custom_voices.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(self.tr("Chưa có giọng tùy chỉnh.", "No custom voices yet.")),
            );
        }
        for voice in &self.custom_voices {
            let use_id = voice.id.clone();
            let delete_id = voice.id.clone();
            list = list.child(
                v_flex()
                    .gap_2()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(div().font_semibold().child(voice.name.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new(SharedString::from(format!("use-{}", voice.id)))
                                    .outline()
                                    .label(self.tr("Dùng trong Phòng thu", "Use in Studio"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |s, _, window, cx| {
                                        s.select_clone(&use_id, window, cx);
                                        s.page = Page::Studio;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("delete-{}", voice.id)))
                                    .ghost()
                                    .label(self.tr("Xóa giọng", "Delete voice"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(move |s, _, window, cx| {
                                        s.delete_clone(&delete_id, window, cx)
                                    })),
                            ),
                    ),
            );
        }
        let list = list.child(
            Button::new("custom-voices-presets")
                .outline()
                .label(self.tr("Xem giọng có sẵn", "Browse preset voices"))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.page = Page::Studio;
                    cx.notify();
                })),
        );
        workspace::split(
            wide,
            7.,
            workspace::panel(
                "clone-create-panel",
                self.tr(
                    "Tạo giọng với VieNeu Turbo",
                    "Clone a voice with VieNeu Turbo",
                ),
                upload,
                cx,
            ),
            workspace::panel(
                "custom-voices-panel",
                self.tr("Giọng đã lưu", "Saved voices"),
                list,
                cx,
            ),
        )
    }

    fn choose_clone_wav(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.clone_choosing {
            return;
        }
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                self.tr("Chọn WAV tham chiếu", "Choose a reference WAV")
                    .into(),
            ),
        });
        self.clone_choosing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = dialog
                .await
                .map_err(anyhow::Error::from)
                .and_then(|payload| payload);
            let _ = this.update(cx, |s, cx| {
                s.clone_choosing = false;
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.into_iter().next() {
                            if path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
                            {
                                s.clone_source = Some(path);
                                s.clone_consent = false;
                                s.message = None;
                            } else {
                                s.message = Some(
                                    s.tr("Hãy chọn bản thu WAV.", "Choose a WAV recording.")
                                        .into(),
                                );
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(e) => s.message = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn enroll_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.clone_choosing || !self.clone_consent {
            return;
        }
        let (Some(worker), Some(path)) = (&self.worker, self.clone_source.clone()) else {
            return;
        };
        let Ok(name) = custom_voices::name(&self.clone_name.read(cx).value()) else {
            return;
        };
        let response = match worker.enroll(path, name, self.clone_denoise) {
            Ok(response) => response,
            Err(error) => {
                self.message = Some(format!("{error:#}"));
                cx.notify();
                return;
            }
        };
        self.audition.stop();
        self.busy = true;
        self.clone_enrolling = true;
        self.message = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = response
                .await
                .map_err(|_| anyhow!("The enrollment worker stopped"))
                .and_then(|out| out);
            let _ = this.update_in(cx, |s, window, cx| {
                s.clone_enrolling = false;
                s.busy = false;
                s.message = Some(match result {
                    Ok(voice) => {
                        s.custom_voices.insert(0, voice);
                        s.clone_source = None;
                        s.clone_consent = false;
                        s.clone_name
                            .update(cx, |field, cx| field.set_value("", window, cx));
                        s.tr(
                            "Đã tạo giọng. Chọn Dùng trong Phòng thu để đọc văn bản.",
                            "Voice saved. Choose Use in Studio to generate speech.",
                        )
                        .into()
                    }
                    Err(err) => format!("{err:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_clone(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        if self.busy || !self.custom_voices.iter().any(|voice| voice.id == id) {
            return;
        }
        let confirmation = window.prompt(
            PromptLevel::Warning,
            self.tr("Xóa giọng tùy chỉnh này?", "Delete this custom voice?"),
            Some(self.tr(
                "Tệp WAV tham chiếu và bản thu đã tạo không bị xóa.",
                "The original WAV and generated takes are not deleted.",
            )),
            &[
                self.tr("Hủy", "Cancel"),
                self.tr("Xóa giọng", "Delete voice"),
            ],
            cx,
        );
        let id = id.to_owned();
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = if confirmation.await == Ok(1) {
                let id = id.clone();
                Some(
                    cx.background_executor()
                        .spawn(async move { custom_voices::remove(store.root(), &id) })
                        .await,
                )
            } else {
                None
            };
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                if let Some(result) = result {
                    match result {
                        Ok(()) => {
                            s.custom_voices.retain(|voice| voice.id != id);
                            if s.selected_clone.as_deref() == Some(&id) {
                                s.selected_clone = None;
                                s.save_preferences();
                            }
                            s.message = Some(s.tr("Đã xóa giọng.", "Custom voice deleted.").into());
                        }
                        Err(err) => s.message = Some(format!("{err:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
