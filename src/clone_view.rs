use super::*;
use gpui_kit::{
    assets::IconName,
    component::{
        Selectable,
        input::Input,
        slider::{Slider, SliderEvent, SliderState},
    },
};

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
        let mic = self.clone_ui.mic;
        let recording = self.clone_ui.recording.as_ref();
        let locked = self.busy || self.clone_choosing || recording.is_some();
        let installed = self
            .store
            .as_ref()
            .and_then(|store| models::Roots::from_env(store.root().to_owned()).ok())
            .is_some_and(|r| r.resolve(Engine::Turbo).0 != models::Source::Missing);
        let source=workspace::panel("clone-source",self.tr("1   Chọn nguồn giọng","1   Choose a voice source"),
            v_flex().gap_2().child(Checkbox::new("clone-consent").checked(self.clone_consent).disabled(locked)
                .label(self.tr("Tôi có quyền nhân bản giọng này.","I have permission to clone this voice."))
                .on_change(cx.listener(|s,v,_,cx|{s.clone_consent=*v;cx.notify();})))
            .child(div().text_xs().text_color(muted).child(self.tr("Chỉ dùng giọng của bạn hoặc có sự đồng ý của chủ giọng. Không mạo danh hay sử dụng để lừa đảo.","Only use your own voice or one you have permission to use. Do not impersonate or deceive others.")))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("clone-mic").outline().icon(IconName::Mic).label(self.tr("Thu micro","Microphone")).selected(mic).disabled(locked)
                    .on_click(cx.listener(|s,_,_,cx|{s.change_clone_mode(true,cx);})))
                .child(Button::new("clone-reference").outline().icon(IconName::FileText).label(self.tr("Nhập âm thanh","Import audio")).selected(!mic).disabled(locked)
                    .on_click(cx.listener(|s,_,_,cx|s.choose_clone_wav(cx))))),cx);
        let mut sample = v_flex().gap_2();
        if mic {
            let elapsed = recording.map_or(0, |(_, start)| start.elapsed().as_secs().min(8));
            sample=sample.child(h_flex().gap_2().justify_between()
                .child(div().text_sm().child(format!("00:{elapsed:02} / 00:08")))
                .child(Button::new("clone-record").outline().icon(if recording.is_some(){IconName::Square}else{IconName::Mic})
                    .label(if recording.is_some(){self.tr("Dừng","Stop")}else{self.tr("Thu âm","Record")})
                    .disabled(self.busy||self.clone_choosing||!self.clone_consent)
                    .on_click(cx.listener(|s,_,_,cx|s.toggle_recording(cx)))))
                .child(div().rounded_md().bg(cx.theme().muted).p_2().text_sm().child(self.tr("“Đây là giọng nói của tôi. Tôi muốn dùng giọng mình để kể những câu chuyện thật ý nghĩa.”","“This is my voice. I want to use it to tell stories that matter to me.”")));
        }
        sample = sample.child(
            div()
                .text_xs()
                .text_color(muted)
                .child(if self.clone_choosing {
                    self.tr("Đang mở âm thanh…", "Opening audio…")
                } else if mic {
                    self.tr(
                        "Đọc tự nhiên 3–8 giây ở nơi yên tĩnh.",
                        "Speak naturally for 3–8 seconds in a quiet place.",
                    )
                } else {
                    self.tr(
                        "WAV, MP3, M4A, FLAC, OGG hoặc AAC. Chọn 3–8 giây trong 10 phút đầu, chỉ một người nói.",
                        "WAV, MP3, M4A, FLAC, OGG or AAC. Select 3–8 seconds of one speaker in the first 10 minutes.",
                    )
                }),
        );
        if let Some(clip) = &self.clone_ui.clip {
            let (a, b) = self.clone_ui.bounds(cx);
            let length = b - a;
            let valid = (0.999..=8.001).contains(&length);
            let duration = clip.duration();
            let peaks = clip.peaks.clone();
            let fg = cx.theme().foreground;
            let dim = muted.opacity(0.4);
            sample = sample
                .child(div().text_sm().truncate().child(clip.label.clone()))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, w, _| {
                            let width = f32::from(bounds.size.width);
                            let count = ((width / 4.) as usize).clamp(1, peaks.len());
                            for i in 0..count {
                                let level = peaks
                                    [i * peaks.len() / count..(i + 1) * peaks.len() / count]
                                    .iter()
                                    .copied()
                                    .fold(0., f32::max);
                                let h = 2. + level * 30.;
                                let x = (i as f32 + 0.5) / count as f32;
                                w.paint_quad(
                                    fill(
                                        Bounds::new(
                                            bounds.origin
                                                + point(px(x * width - 1.), px(16. - h / 2.)),
                                            size(px(2.), px(h)),
                                        ),
                                        if (a..=b).contains(&(x * duration)) {
                                            fg
                                        } else {
                                            dim
                                        },
                                    )
                                    .corner_radii(px(1.)),
                                );
                            }
                        },
                    )
                    .w_full()
                    .h(px(32.)),
                )
                .child(
                    Slider::new(&self.clone_ui.range)
                        .disabled(locked)
                        .accessibility_label(self.tr("Đoạn mẫu", "Sample range")),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(if valid { muted } else { cx.theme().danger })
                                .child(format!(
                                    "{a:.1}s – {b:.1}s  ·  {length:.1}s / {duration:.1}s"
                                )),
                        )
                        .child(
                            Button::new("clone-listen")
                                .ghost()
                                .icon(IconName::Play)
                                .label(self.tr("Nghe mẫu", "Play sample"))
                                .disabled(locked || !valid)
                                .on_click(cx.listener(|s, _, _, cx| s.preview_sample(cx))),
                        ),
                )
                .when(!valid, |col| {
                    col.child(div().text_xs().text_color(cx.theme().danger).child(self.tr(
                        "Chọn đoạn dài từ 1 đến 8 giây.",
                        "Choose a segment lasting 1–8 seconds.",
                    )))
                });
        }
        let sample = workspace::panel(
            "clone-sample",
            if mic {
                self.tr("2   Thu âm đoạn mẫu", "2   Record a sample")
            } else {
                self.tr("2   Chọn đoạn giọng mẫu", "2   Select a sample")
            },
            sample,
            cx,
        );
        let (a, b) = self.clone_ui.bounds(cx);
        let can_save = installed
            && !locked
            && self.clone_consent
            && self.clone_source.is_some()
            && (0.999..=8.001).contains(&(b - a))
            && self.worker.is_some()
            && custom_voices::name(&self.clone_name.read(cx).value()).is_ok();
        let save = workspace::panel(
            "clone-create-panel",
            self.tr("3   Tạo và lưu giọng", "3   Create and save"),
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(110.))
                                .child(Input::new(&self.clone_name).disabled(locked)),
                        )
                        .child(
                            Checkbox::new("clone-denoise")
                                .checked(self.clone_denoise)
                                .disabled(locked)
                                .label(self.tr("Khử ồn", "Denoise"))
                                .on_change(cx.listener(|s, v, _, cx| {
                                    s.clone_denoise = *v;
                                    cx.notify();
                                })),
                        ),
                )
                .child(div().text_xs().text_color(muted).child(self.tr(
                    "Giọng được lưu trên máy. Bạn có thể nghe thử rồi xóa nếu chưa ưng ý.",
                    "The voice stays on this device. Preview it and delete it if needed.",
                )))
                .when(!installed, |col| {
                    col.child(
                        Button::new("clone-setup")
                            .outline()
                            .label(self.tr("Cài VieNeu Turbo", "Install VieNeu Turbo"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.page = Page::Setup;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    Button::new("clone-enroll")
                        .primary()
                        .icon(IconName::Sparkles)
                        .label(if self.clone_enrolling {
                            self.tr("Đang tạo giọng…", "Creating voice…")
                        } else {
                            self.tr("Tạo giọng và nghe thử", "Create and preview")
                        })
                        .disabled(
                            !can_save || self.clone_ui.text.read(cx).value().trim().is_empty(),
                        )
                        .on_click(cx.listener(|s, _, window, cx| s.enroll_clone(window, cx))),
                ),
            cx,
        );
        let current = self
            .clone_ui
            .preview_id
            .as_ref()
            .and_then(|id| self.custom_voices.iter().find(|v| &v.id == id));
        let preview = workspace::panel(
            "clone-preview",
            self.tr("Nghe thử giọng vừa tạo", "Preview cloned voice"),
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .justify_between()
                        .child(div().text_sm().text_color(muted).child(format!(
                            "{} {:.2}×",
                            self.tr("Tốc độ", "Speed"),
                            self.clone_ui.rate(cx)
                        )))
                        .child(
                            div().w(px(132.)).child(
                                Slider::new(&self.clone_ui.speed)
                                    .disabled(locked)
                                    .accessibility_label(
                                        self.tr("Tốc độ nghe thử", "Preview speed"),
                                    ),
                            ),
                        ),
                )
                .child(self.expressions(true, cx))
                .child(div().text_sm().text_color(muted).child(
                    current.map(|v| v.name.clone()).unwrap_or_else(|| {
                        self.tr(
                            "Hoàn thành bước 3 hoặc chọn một giọng đã lưu.",
                            "Finish step 3 or choose a saved voice.",
                        )
                        .into()
                    }),
                ))
                .child(
                    Textarea::new(&self.clone_ui.text)
                        .h(px(if wide { 180. } else { 120. }))
                        .disabled(locked),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_md()
                        .bg(cx.theme().muted)
                        .text_xs()
                        .child(self.tr(
                            "Khi chia sẻ, hãy ghi rõ đây là giọng đọc do AI tạo.",
                            "Disclose that the voice is AI-generated when sharing.",
                        )),
                )
                .child(
                    Button::new("clone-preview-speak")
                        .primary()
                        .icon(IconName::Play)
                        .label(self.tr("Đọc thử", "Preview"))
                        .disabled(
                            locked
                                || current.is_none()
                                || self.clone_ui.text.read(cx).value().trim().is_empty()
                                || self.audition.active(),
                        )
                        .on_click(cx.listener(|s, _, _, cx| s.preview_clone(cx))),
                ),
            cx,
        );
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
            let demo = voice.id.clone();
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
                                Button::new(SharedString::from(format!("preview-{demo}")))
                                    .ghost()
                                    .icon(IconName::Play)
                                    .label(self.tr("Nghe thử", "Preview"))
                                    .disabled(locked)
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.clone_ui.preview_id = Some(demo.clone());
                                        s.preview_clone(cx);
                                    })),
                            )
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
            6.,
            v_flex().gap_3().child(source).child(sample).child(save),
            v_flex().gap_3().child(preview).child(workspace::panel(
                "custom-voices-panel",
                self.tr("Giọng đã lưu", "Saved voices"),
                list,
                cx,
            )),
        )
    }

    fn change_clone_mode(&mut self, mic: bool, cx: &mut Context<Self>) {
        if self.clone_ui.mic != mic {
            self.clone_ui.mic = mic;
            self.clone_ui.clip = None;
            self.clone_source = None;
            self.audition.stop();
            self.message = None;
            cx.notify();
        }
    }

    fn accept_clip(&mut self, clip: clone_audio::Clip, cx: &mut Context<Self>) {
        let duration = clip.duration();
        self.clone_source = Some(clip.temp.path().join("sample.wav"));
        self.clone_ui.range = cx.new(|_| {
            SliderState::new()
                .max(duration)
                .step(0.1)
                .default_value((0., duration.min(8.)))
        });
        cx.subscribe(&self.clone_ui.range, |s, _, _: &SliderEvent, cx| {
            s.audition.stop();
            cx.notify();
        })
        .detach();
        self.clone_ui.clip = Some(clip);
        self.message = None;
        cx.notify();
    }

    fn choose_clone_wav(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.clone_choosing || self.clone_ui.recording.is_some() {
            return;
        }
        self.change_clone_mode(false, cx);
        self.audition.stop();
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.tr("Chọn tệp âm thanh", "Choose audio file").into()),
        });
        self.clone_choosing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result: Result<Option<clone_audio::Clip>> = async {
                let Some(path) = dialog.await??.and_then(|p| p.into_iter().next()) else {
                    return Ok(None);
                };
                cx.background_executor()
                    .spawn(async move { clone_audio::Clip::import(path) })
                    .await
                    .map(Some)
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.clone_choosing = false;
                match result {
                    Ok(Some(clip)) => s.accept_clip(clip, cx),
                    Err(e) => s.message = Some(format!("{e:#}")),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        if self.clone_ui.recording.is_some() {
            self.clone_ui.stop();
            return;
        }
        if self.busy || !self.clone_consent || self.clone_choosing {
            return;
        }
        self.audition.stop();
        if let Some(p) = &self.playback {
            p.sink.pause();
        }
        self.clone_source = None;
        self.clone_ui.clip = None;
        self.message = None;
        let stop = Arc::new(AtomicBool::new(false));
        self.clone_ui.recording = Some((stop.clone(), std::time::Instant::now()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                if !this
                    .update(cx, |s, cx| {
                        if s.page != Page::Clone {
                            s.clone_ui.stop();
                        }
                        cx.notify();
                        s.clone_ui.recording.is_some()
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { clone_audio::record(stop) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.clone_ui.recording = None;
                if s.page == Page::Clone {
                    match result {
                        Ok(clip) => s.accept_clip(clip, cx),
                        Err(e) => s.message = Some(format!("{e:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview_sample(&mut self, cx: &mut Context<Self>) {
        match self.clone_ui.wav(cx) {
            Ok(bytes) => self.play_clone_sample(bytes, cx),
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    fn preview_clone(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.clone_ui.preview_id.clone() else {
            return;
        };
        let text = self.clone_ui.text.read(cx).value().trim().to_owned();
        if text.is_empty() || self.busy || self.page != Page::Clone {
            return;
        }
        let req = Request {
            engine: Engine::Turbo,
            voice: id,
            text,
            language: Some(Engine::Turbo.default_language().to_owned()),
            speed: 1.,
        };
        self.start_preview(
            "clone-preview",
            self.tr("Giọng nhân bản", "Cloned voice"),
            req,
            self.clone_ui.rate(cx),
            cx,
        );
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
        if let Err(e) = self
            .clone_ui
            .wav(cx)
            .and_then(|bytes| Ok(std::fs::write(&path, bytes)?))
        {
            self.message = Some(e.to_string());
            cx.notify();
            return;
        }
        let control = Arc::new(generation::Control::default());
        let response = match worker.enroll(path, name.clone(), self.clone_denoise, control.clone())
        {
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
        self.begin_generation(control.clone(), "", name, false, cx);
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
                s.generation = None;
                if control.stopped() {
                    s.message = Some(s.tr("Đã dừng tạo giọng.", "Voice creation stopped.").into());
                    cx.notify();
                    return;
                }
                s.message = Some(match result {
                    Ok(voice) => {
                        s.clone_ui.preview_id = Some(voice.id.clone());
                        s.custom_voices.insert(0, voice);
                        s.clone_ui.clip = None;
                        s.clone_source = None;
                        s.clone_consent = false;
                        s.clone_name
                            .update(cx, |field, cx| field.set_value("", window, cx));
                        s.message = Some(s.tr("Đã lưu giọng.", "Voice saved.").into());
                        s.preview_clone(cx);
                        cx.notify();
                        return;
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
                            if s.clone_ui.preview_id.as_ref() == Some(&id) {
                                s.clone_ui.preview_id = None;
                                s.audition.stop();
                            }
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
