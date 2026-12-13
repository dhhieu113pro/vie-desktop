use super::*;
use crate::voice_catalog::{self, VoiceFilter};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Selectable,
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
};

impl Studio {
    pub(super) fn cit_navigation(
        &self,
        rail: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let groups: [(&str, &str, &[(Page, &str, &str, IconName)]); 3] = [
            (
                "TẠO",
                "CREATE",
                &[
                    (Page::Studio, "Đọc văn bản", "Text to speech", IconName::Mic),
                    (
                        Page::Lecture,
                        "Bài giảng",
                        "Lecture",
                        IconName::Presentation,
                    ),
                    (
                        Page::Subtitles,
                        "Phụ đề & lồng tiếng",
                        "Subtitles & dub",
                        IconName::Clapperboard,
                    ),
                    (
                        Page::Clone,
                        "Giọng tùy chỉnh",
                        "Custom voices",
                        IconName::Mic,
                    ),
                    (Page::Dialogue, "Hội thoại", "Dialogue", IconName::Users),
                    (
                        Page::Documents,
                        "Đọc tài liệu",
                        "Documents",
                        IconName::FileText,
                    ),
                    (Page::Batch, "Tạo hàng loạt", "Batch", IconName::ListOrdered),
                    (Page::Compose, "Dựng video", "Compose video", IconName::Film),
                ],
            ),
            (
                "THƯ VIỆN",
                "LIBRARY",
                &[
                    (
                        Page::Dictionary,
                        "Từ điển phát âm",
                        "Pronunciation",
                        IconName::BookOpen,
                    ),
                    (Page::History, "Bản đã tạo", "History", IconName::Clock),
                ],
            ),
            (
                "HỆ THỐNG",
                "SYSTEM",
                &[
                    (Page::Setup, "Thiết lập", "Settings", IconName::Settings),
                    (
                        Page::AiProviders,
                        "Nhà cung cấp AI",
                        "AI Providers",
                        IconName::Layers,
                    ),
                    (Page::About, "Giới thiệu", "About", IconName::Info),
                ],
            ),
        ];
        let mut navigation = v_flex().gap_4();
        for (vi, en, items) in groups {
            let mut group = v_flex().gap_1().when(!rail, |group| {
                group.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .font_semibold()
                        .text_color(muted)
                        .child(self.tr(vi, en)),
                )
            });
            for &(page, vi, en, icon) in items {
                let name = self.tr(vi, en);
                let selected = self.page == page;
                let label = if page == Page::History {
                    format!("{name}, {}", self.takes.len())
                } else {
                    name.to_owned()
                };
                let mut row = h_flex()
                    .w_full()
                    .gap_2()
                    .when(rail, |row| row.justify_center())
                    .child(Icon::new(icon))
                    .when(!rail, |row| {
                        row.child(div().flex_1().min_w_0().truncate().child(name))
                    });
                if page == Page::History && !rail {
                    row = row.child(div().text_xs().child(format!("{}", self.takes.len())));
                }
                group = group.child(
                    Button::new(("page", page as usize))
                        .ghost()
                        .w_full()
                        .selected(selected)
                        .accessibility_label(label)
                        .tooltip(name)
                        .child(row)
                        .on_click(cx.listener(move |state, _, _, cx| {
                            state.audition.stop();
                            if page == Page::Subtitles {
                                state.show_videos(cx);
                            }
                            if page == Page::AiProviders {
                                state.open_ai_providers(cx);
                            } else {
                                state.page = page;
                            }
                            state.language_picker_open = false;
                            cx.notify();
                        })),
                );
            }
            navigation = navigation.child(group);
        }
        navigation
    }

    pub(super) fn engine_control(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let open_state = studio.clone();
        let selected = self.engine;
        let manage = self.tr("Quản lý bộ máy", "Manage engines");
        let device = if self.cuda_checking {
            "…"
        } else if backend::using_cuda() {
            "CUDA"
        } else {
            "CPU"
        };
        Button::new("toggle-engine")
            .outline()
            .icon(IconName::Layers)
            .label(format!("{} · {device}", self.engine.label()))
            .dropdown_caret(true)
            .aria_expanded(self.engine_picker_open)
            .accessibility_label(format!(
                "{}: {}",
                self.tr("Bộ máy", "Engine"),
                self.engine.label()
            ))
            .disabled(self.busy)
            .dropdown_menu(move |mut menu, _, _| {
                for engine in Engine::ALL {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(engine.label())
                            .checked(engine == selected)
                            .on_click(move |_, window, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.set_engine(engine, window, cx);
                                });
                            }),
                    );
                }
                let studio = studio.clone();
                menu.separator().item(
                    PopupMenuItem::new(manage)
                        .icon(IconName::Settings)
                        .on_click(move |_, _, cx| {
                            let _ = studio.update(cx, |state, cx| {
                                state.audition.stop();
                                state.page = Page::Setup;
                                cx.notify();
                            });
                        }),
                )
            })
            .on_open_change(move |open, _, cx| {
                let _ = open_state.update(cx, |state, cx| {
                    state.engine_picker_open = *open;
                    cx.notify();
                });
            })
    }

    pub(super) fn appearance_control(
        &self,
        id: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let choices = [
            (
                Appearance::System,
                IconName::Monitor,
                self.tr("Hệ thống", "System"),
            ),
            (Appearance::Light, IconName::Sun, self.tr("Sáng", "Light")),
            (Appearance::Dark, IconName::Moon, self.tr("Tối", "Dark")),
        ];
        let selected = self.appearance;
        let &(_, icon, label) = choices
            .iter()
            .find(|(mode, _, _)| *mode == selected)
            .unwrap();
        let studio = cx.entity().downgrade();
        Button::new(id)
            .outline()
            .icon(icon)
            .label(label)
            .dropdown_caret(true)
            .accessibility_label(format!("{}: {label}", self.tr("Giao diện", "Appearance")))
            .dropdown_menu(move |mut menu, _, _| {
                for (mode, icon, label) in choices {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .icon(icon)
                            .checked(mode == selected)
                            .on_click(move |_, window, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.appearance = mode;
                                    appearance::apply(mode, window, cx);
                                    state.save_preferences();
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
    }

    pub(super) fn interface_language_control(
        &self,
        id: &'static str,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected = self.english;
        let label = if selected {
            "English"
        } else {
            "Tiếng Việt"
        };
        let button_label = if compact {
            if selected { "EN" } else { "VI" }
        } else {
            label
        };
        let anchor = if compact {
            Anchor::TopRight
        } else {
            Anchor::TopLeft
        };
        let studio = cx.entity().downgrade();
        Button::new(id)
            .outline()
            .label(button_label)
            .dropdown_caret(true)
            .accessibility_label(format!(
                "{}: {label}",
                self.tr("Ngôn ngữ giao diện", "Interface language")
            ))
            .dropdown_menu_with_anchor(anchor, move |mut menu, _, _| {
                for (english, label) in [(false, "Tiếng Việt"), (true, "English")] {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(english == selected)
                            .on_click(move |_, _, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.english = english;
                                    state.save_preferences();
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
    }

    pub(super) fn generate_button(&self, cx: &mut Context<Self>) -> Button {
        let disabled = self.busy
            || self.text.read(cx).value().trim().is_empty()
            || self.worker.is_none()
            || self.store.is_none();
        Button::new("generate")
            .primary()
            .icon(IconName::Sparkles)
            .label(if self.busy {
                self.tr("Đang tạo…", "Generating…")
            } else {
                self.tr("Tạo giọng đọc", "Generate speech")
            })
            .disabled(disabled)
            .on_click(cx.listener(|s, _, _, cx| s.generate(cx)))
    }

    pub(super) fn cit_studio(
        &self,
        wide: bool,
        height: Pixels,
        generate_in_panel: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let card = cx.theme().background;
        let text_value = self.text.read(cx).value();
        let char_count = text_value.chars().count();
        let editor_height = if wide {
            (height - px(338.)).max(px(230.))
        } else {
            px(226.)
        };
        let editor = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                div()
                    .text_2xl()
                    .font_semibold()
                    .child(self.tr("Đọc văn bản", "Text to speech")),
            )
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Viết lời đọc và chọn giọng ở bảng bên cạnh.",
                "Write your script and choose a voice in the voice panel.",
            )))
            .child(
                v_flex()
                    .gap_3()
                    .p_4()
                    .bg(card)
                    .border_1()
                    .border_color(border)
                    .rounded_lg()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_2()
                            .child(div().font_semibold().child(self.tr("Văn bản", "Script")))
                            .child(
                                Button::new("import-text")
                                    .outline()
                                    .icon(IconName::FileText)
                                    .label(self.tr("Mở TXT…", "Open TXT…"))
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|s, _, window, cx| {
                                        s.import_text(false, window, cx)
                                    })),
                            ),
                    )
                    .child(
                        Textarea::new(&self.text)
                            .h(editor_height)
                            .disabled(self.busy),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_2()
                            .child(div().text_xs().text_color(muted).child(format!(
                                "{} {char_count}",
                                self.tr("Ký tự:", "Characters:")
                            )))
                            .child(
                                Button::new("script-dictionary")
                                    .ghost()
                                    .icon(IconName::BookOpen)
                                    .label(self.tr("Từ điển phát âm", "Pronunciation dictionary"))
                                    .on_click(cx.listener(|state, _, _, cx| {
                                        state.audition.stop();
                                        state.page = Page::Dictionary;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        let panel = self.voice_panel(wide, height, generate_in_panel, cx);
        if wide {
            h_flex()
                .w_full()
                .items_start()
                .gap_4()
                .child(editor)
                .child(panel)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap_4()
                .child(editor)
                .child(panel)
                .into_any_element()
        }
    }

    pub(super) fn inline_voice(
        &self,
        page: Page,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = self.inline_voice_page == Some(page);
        let voice = self.current_voice_label();
        v_flex()
            .gap_2()
            .child(
                Button::new("inline-voice")
                    .outline()
                    .dropdown_caret(true)
                    .aria_expanded(open)
                    .label(format!("{}: {voice}", self.tr("Giọng", "Voice")))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.inline_voice_page = if s.inline_voice_page == Some(page) {
                            None
                        } else {
                            Some(page)
                        };
                        s.language_picker_open = false;
                        if s.inline_voice_page.is_none() {
                            s.audition.stop();
                        }
                        cx.notify();
                    })),
            )
            .when(open, |area| {
                area.child(self.voice_panel(false, px(0.), false, cx))
            })
    }

    fn voice_panel(
        &self,
        wide: bool,
        height: Pixels,
        generate: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let primary_fg = cx.theme().primary_foreground;
        let accent = cx.theme().muted;
        let foreground = cx.theme().foreground;
        let name = voice_catalog::language_label(self.engine, self.language, self.english)
            .unwrap_or(self.language);
        let count = self.engine.languages().len();
        let mut language_control = v_flex().gap_2().child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(muted)
                .child(self.tr("NGÔN NGỮ VĂN BẢN", "TEXT LANGUAGE")),
        );
        if count > 1 {
            let studio = cx.entity().downgrade();
            let open_state = studio.clone();
            let engine = self.engine;
            let selected = self.language;
            let english = self.english;
            language_control = language_control.child(
                Button::new("toggle-language-picker")
                    .w_full()
                    .outline()
                    .label(name)
                    .dropdown_caret(true)
                    .aria_expanded(self.language_picker_open)
                    .accessibility_label(format!(
                        "{}: {name}",
                        self.tr("Ngôn ngữ văn bản", "Text language")
                    ))
                    .disabled(self.busy)
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.max_h(px(224.)).scrollable(true);
                        for language in engine.languages() {
                            let code = language.code;
                            let studio = studio.clone();
                            let label = voice_catalog::language_label(engine, code, english)
                                .unwrap_or(language.label);
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .checked(code == selected)
                                    .on_click(move |_, _, cx| {
                                        let _ = studio.update(cx, |state, cx| {
                                            if state.busy || state.engine != engine {
                                                return;
                                            }
                                            if state.language != code {
                                                state.audition.stop();
                                            }
                                            state.language = code;
                                            state.voice = voice_catalog::voice_for_language(
                                                engine,
                                                state.voice,
                                                code,
                                            );
                                            state.save_preferences();
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    })
                    .on_open_change(move |open, _, cx| {
                        let _ = open_state.update(cx, |state, cx| {
                            state.language_picker_open = *open;
                            cx.notify();
                        });
                    }),
            );
        } else {
            language_control = language_control.child(div().text_sm().child(name));
        }
        let query = self.voice_query.read(cx).value();
        let matching = voice_catalog::visible(
            self.engine,
            self.language,
            self.voice_filter,
            query.as_ref(),
        );
        let custom = self
            .custom_voices
            .iter()
            .filter(|voice| {
                self.engine == Engine::Turbo
                    && self.voice_filter == VoiceFilter::All
                    && voice
                        .name
                        .to_lowercase()
                        .contains(&query.trim().to_lowercase())
            })
            .collect::<Vec<_>>();
        let count = matching.len() + custom.len();
        let mut filter_bar = h_flex().gap_1().p_1().bg(accent).rounded_md();
        for (index, filter) in VoiceFilter::ALL.into_iter().enumerate() {
            let button = Button::new(("voice-filter", index))
                .flex_1()
                .label(filter.label(self.english))
                .toggled(self.voice_filter == filter)
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.voice_filter = filter;
                    cx.notify();
                }));
            filter_bar = filter_bar.child(if self.voice_filter == filter {
                button.primary()
            } else {
                button.ghost()
            });
        }
        let list_height = if wide {
            (height - px(600.)).max(px(125.)).min(px(420.))
        } else {
            px(250.)
        };
        let mut rows = v_flex()
            .id("cit-voice-rows")
            .h(list_height)
            .overflow_y_scroll()
            .gap_1()
            .p_1()
            .border_1()
            .rounded_md()
            .border_color(border);
        if matching.is_empty() {
            rows = rows.child(div().p_3().text_sm().text_color(muted).child(self.tr(
                "Không có giọng phù hợp. Hãy đổi bộ lọc hoặc từ khóa.",
                "No matching voices. Try another filter or search.",
            )));
        }
        for voice in custom {
            let id = voice.id.clone();
            let chosen = self.current_voice() == id;
            let row = Button::new(SharedString::from(format!("voice-row-{id}")))
                .label(format!(
                    "{} · {}",
                    voice.name,
                    self.tr("Tùy chỉnh", "Custom")
                ))
                .disabled(self.busy)
                .toggled(chosen)
                .w_full()
                .on_click(cx.listener(move |s, _, window, cx| s.select_clone(&id, window, cx)));
            rows = rows.child(if chosen { row.primary() } else { row.ghost() });
        }
        for voice in matching {
            let id = voice.voice.id;
            let chosen = self.current_voice() == id;
            let title_color = if chosen { primary_fg } else { foreground };
            let detail = voice.detail(self.engine, self.language, self.english);
            let mut title = h_flex()
                .gap_1()
                .items_center()
                .child(div().font_semibold().min_w_0().truncate().child(voice.name));
            if voice.featured {
                title = title.child(Icon::new(IconName::Star));
            }
            let contents = h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .w(px(31.))
                        .h(px(31.))
                        .flex_shrink_0()
                        .rounded_md()
                        .bg(accent)
                        .text_color(foreground)
                        .text_xs()
                        .font_semibold()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(voice_catalog::initials(voice.name)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .items_start()
                        .gap(px(2.))
                        .text_color(title_color)
                        .child(title)
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(if chosen { primary_fg } else { muted })
                                .child(detail.clone()),
                        ),
                )
                .when(chosen, |this| this.child(Icon::new(IconName::Check)));
            let button = Button::new(SharedString::from(format!("voice-row-{id}")))
                .flex_1()
                .min_w_0()
                .h(px(46.))
                .disabled(self.busy)
                .toggled(chosen)
                .accessibility_label(format!("{}: {detail}", voice.name))
                .child(contents)
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.busy {
                        return;
                    }
                    s.voice = id;
                    s.selected_clone = None;
                    s.save_preferences();
                    cx.notify();
                }));
            rows = rows.child(
                h_flex()
                    .gap_1()
                    .w_full()
                    .child(if chosen {
                        button.primary()
                    } else {
                        button.ghost()
                    })
                    .child(self.audition_button(voice, cx)),
            );
        }
        let mut panel = v_flex()
            .gap_3()
            .p_3()
            .border_1()
            .border_color(border)
            .rounded_lg();
        panel = if wide {
            panel.w(px(308.)).flex_shrink_0()
        } else {
            panel.w_full()
        };
        panel
            .child(language_control)
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(self.tr("GIỌNG ĐỌC", "VOICES")),
                    )
                    .child(div().text_xs().text_color(muted).child(format!("{count}"))),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.voice_query)),
                    )
                    .when(!query.is_empty(), |this| {
                        this.child(
                            Button::new("clear-voice-query")
                                .ghost()
                                .icon(IconName::X)
                                .accessibility_label(self.tr("Xóa tìm kiếm", "Clear voice search"))
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state
                                        .voice_query
                                        .update(cx, |query, cx| query.set_value("", window, cx));
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(filter_bar)
            .child(rows)
            .child(div().text_xs().text_color(muted).truncate().child(format!(
                "{} {}",
                self.tr("Đã chọn:", "Selected:"),
                self.current_voice_label()
            )))
            .child(self.speed_options(cx))
            .when(generate, |this| {
                this.child(self.generate_button(cx).w_full())
            })
    }

    fn speed_options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let supported = self.engine.supports_speed();
        let enabled = supported && !self.busy;
        let speed = format!("{:.2}×", self.speed as f32 / 100.);
        v_flex()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(self.tr("Tốc độ", "Speed")),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("slower")
                                    .outline()
                                    .label("−")
                                    .disabled(!enabled || self.speed <= 75)
                                    .accessibility_label(self.tr("Đọc chậm hơn", "Slower"))
                                    .on_click(cx.listener(|s, _, _, cx| s.adjust_speed(-5, cx))),
                            )
                            .child(div().text_sm().child(speed))
                            .child(
                                Button::new("faster")
                                    .outline()
                                    .label("+")
                                    .disabled(!enabled || self.speed >= 150)
                                    .accessibility_label(self.tr("Đọc nhanh hơn", "Faster"))
                                    .on_click(cx.listener(|s, _, _, cx| s.adjust_speed(5, cx))),
                            )
                            .child(
                                Button::new("normal-speed")
                                    .ghost()
                                    .label(self.tr("Chuẩn", "Reset"))
                                    .disabled(!enabled || self.speed == 100)
                                    .on_click(
                                        cx.listener(|s, _, _, cx| {
                                            s.adjust_speed(100 - s.speed, cx)
                                        }),
                                    ),
                            ),
                    ),
            )
            .when(!supported, |this| {
                this.child(div().text_xs().text_color(muted).child(self.tr(
                    "VieNeu Turbo dùng tốc độ chuẩn.",
                    "VieNeu Turbo uses normal speed.",
                )))
            })
    }

    fn adjust_speed(&mut self, by: i32, cx: &mut Context<Self>) {
        if self.busy || !self.engine.supports_speed() {
            return;
        }
        self.speed = (self.speed + by).clamp(75, 150);
        self.save_preferences();
        cx.notify();
    }
}
