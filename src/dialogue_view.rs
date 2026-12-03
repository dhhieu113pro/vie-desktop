use super::*;
use gpui_kit::component::input::Position;

impl Studio {
    fn voice_for_speaker(&self, index: usize, name: &str) -> &'static backend::Voice {
        let voices = self.engine.voices();
        self.dialogue_voices
            .get(name)
            .and_then(|id| voices.iter().find(|voice| voice.id == *id))
            .unwrap_or(&voices[index % voices.len()])
    }

    pub(super) fn dialogue_page(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let parsed = dialogue::parse(&self.dialogue_text.read(cx).value());
        let can_add = !self.busy
            && parsed.as_ref().is_ok_and(|script| {
                dialogue::next_speaker_line(script, self.tr("Người nói", "Speaker")).is_some()
            });
        let mut content = v_flex()
            .gap_4()
            .child(
                div()
                    .text_xs().text_color(muted)
                    .child(format!("{} {}", self.dialogue_text.read(cx).value().chars().count(), self.tr("ký tự", "characters"))),
            )
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Bắt đầu lượt thoại bằng Tên: hoặc [Tên]:. Thụt đầu dòng nếu dòng tiếp theo có dấu hai chấm.",
                "Start turns with Name: or [Name]:. Indent continuation lines that contain a colon.",
            )))
            .child(Textarea::new(&self.dialogue_text).h(px(210.)))
            .child(Button::new("dialogue-add-speaker").outline()
                .label(self.tr("Thêm người nói", "Add speaker"))
                .disabled(!can_add)
                .on_click(cx.listener(|s, _, window, cx| s.add_dialogue_speaker(window, cx))));
        let script = match parsed {
            Ok(script) => script,
            Err(error) => {
                content = content.child(div().text_sm().text_color(muted).child(error.to_string()));
                dialogue::Script::default()
            }
        };
        let mut people = v_flex().gap_2();
        for (index, name) in script.speakers.iter().enumerate() {
            let assigned = self.voice_for_speaker(index, name);
            let menu_name = name.clone();
            let open = self.dialogue_picker.as_ref() == Some(name);
            people = people.child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(div().font_semibold().child(name.clone()))
                    .child(
                        Button::new(("dialogue-speaker", index))
                            .outline()
                            .label(assigned.label)
                            .disabled(self.busy)
                            .on_click(cx.listener(move |state, _, _, cx| {
                                if state.dialogue_picker.as_ref() == Some(&menu_name) {
                                    state.dialogue_picker = None;
                                } else {
                                    state.dialogue_picker = Some(menu_name.clone());
                                }
                                cx.notify();
                            })),
                    ),
            );
            if open && !self.busy {
                let mut choices = h_flex().flex_wrap().gap_2();
                for (voice_index, voice) in self.engine.voices().iter().enumerate() {
                    let (speaker, id) = (name.clone(), voice.id);
                    let button = Button::new(("dialogue-voice", voice_index))
                        .label(voice.label)
                        .on_click(cx.listener(move |state, _, _, cx| {
                            state.dialogue_voices.insert(speaker.clone(), id);
                            state.dialogue_picker = None;
                            cx.notify();
                        }));
                    choices = choices.child(if id == assigned.id {
                        button.primary()
                    } else {
                        button.outline()
                    });
                }
                people = people.child(choices);
            }
        }
        if script.speakers.is_empty() {
            people = people.child(div().text_sm().text_color(muted).child(self.tr(
                "Thêm tên vào kịch bản để chọn giọng cho từng người.",
                "Add speaker names to the script to assign their voices.",
            )));
        }
        let enabled =
            !self.busy && !script.turns.is_empty() && self.worker.is_some() && self.store.is_some();
        people = people.child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(self.tr("Khoảng nghỉ", "Turn gap")),
                )
                .child(
                    Button::new("dialogue-less-gap")
                        .outline()
                        .label("−")
                        .disabled(self.busy || self.dialogue_gap == 0)
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.dialogue_gap = state.dialogue_gap.saturating_sub(100);
                            cx.notify();
                        })),
                )
                .child(div().child(format!("{} ms", self.dialogue_gap)))
                .child(
                    Button::new("dialogue-more-gap")
                        .outline()
                        .label("+")
                        .disabled(self.busy || self.dialogue_gap >= dialogue::MAX_GAP_MS)
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.dialogue_gap =
                                (state.dialogue_gap + 100).min(dialogue::MAX_GAP_MS);
                            cx.notify();
                        })),
                ),
        );
        content = content.child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(
                    Button::new("generate-dialogue")
                        .primary()
                        .label(self.tr("Tạo hội thoại", "Generate dialogue"))
                        .disabled(!enabled)
                        .on_click(cx.listener(|state, _, _, cx| state.run_dialogue(cx))),
                )
                .child(
                    Button::new("stop-dialogue")
                        .outline()
                        .label(self.tr("Dừng sau lượt này", "Stop after this turn"))
                        .disabled(
                            self.dialogue_progress
                                .as_ref()
                                .is_none_or(|(p, _)| p.cancelled.load(Ordering::Relaxed)),
                        )
                        .on_click(cx.listener(|state, _, _, cx| {
                            if let Some((p, _)) = &state.dialogue_progress {
                                p.cancelled.store(true, Ordering::Relaxed);
                            }
                            cx.notify();
                        })),
                ),
        );
        if let Some((progress, count)) = &self.dialogue_progress {
            content = content.child(div().text_sm().child(format!(
                "{}: {} / {count}",
                self.tr("Lượt thoại", "Turns"),
                progress.complete.load(Ordering::Relaxed)
            )));
        }
        workspace::split(
            wide,
            7.,
            workspace::panel(
                "dialogue-script-panel",
                self.tr("Kịch bản hội thoại", "Dialogue script"),
                content,
                cx,
            ),
            workspace::panel(
                "dialogue-speakers-panel",
                &format!(
                    "{} ({})",
                    self.tr("Giọng nhân vật", "Speaker voices"),
                    script.speakers.len()
                ),
                people,
                cx,
            ),
        )
    }

    fn add_dialogue_speaker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let value = self.dialogue_text.read(cx).value();
        let Ok(script) = dialogue::parse(&value) else {
            return;
        };
        let Some(marker) = dialogue::next_speaker_line(&script, self.tr("Người nói", "Speaker"))
        else {
            return;
        };
        let mut source = value.to_string();
        if !source.is_empty() && !source.ends_with('\n') {
            source.push('\n');
        }
        source.push_str(&marker);
        let line = source.bytes().filter(|c| *c == b'\n').count() as u32;
        let character = marker.encode_utf16().count() as u32;
        self.dialogue_text.update(cx, |input, cx| {
            input.replace_all(source, window, cx);
            input.set_cursor_position(Position::new(line, character), window, cx);
        });
        cx.notify();
    }

    fn run_dialogue(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.store.is_none() {
            return;
        }
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        let source = self.dialogue_text.read(cx).value();
        let Ok(script) = dialogue::parse(&source) else {
            return;
        };
        if script.turns.is_empty() {
            return;
        }
        let request = Request {
            engine: self.engine,
            voice: format!(
                "{} · {}",
                self.tr("Hội thoại", "Dialogue"),
                script.speakers.len()
            ),
            language: Some(self.language.into()),
            speed: self.speed as f32 / 100.0,
            text: source.to_string(),
        };
        let turns = script
            .turns
            .into_iter()
            .map(|turn| Request {
                voice: self
                    .voice_for_speaker(turn.speaker, &script.speakers[turn.speaker])
                    .id
                    .into(),
                text: turn.text,
                engine: request.engine,
                speed: request.speed,
                language: request.language.clone(),
            })
            .collect::<Vec<_>>();
        let total = turns.len();
        let progress = Arc::new(dialogue::Progress::default());
        let job = dialogue::Job {
            turns,
            gap_ms: self.dialogue_gap,
            progress: progress.clone(),
        };
        let receiver = match worker.dialogue(request, job) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.dialogue_progress = Some((progress, total));
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = receiver
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|r| r);
            let _ = this.update(cx, |state, cx| {
                state.dialogue_progress = None;
                state.busy = false;
                match result {
                    Ok(take) => {
                        state.playback = None;
                        state.selected = Some(take.clone());
                        state.takes.insert(0, take);
                        state.message =
                            Some(state.tr("Đã lưu hội thoại.", "Dialogue saved.").into());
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
                        if state.dialogue_progress.is_none() {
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
