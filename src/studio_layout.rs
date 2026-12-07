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
                            state.page = page;
                            state.language_picker_open = false;
                            cx.notify();
                        })),
                );
            }
            navigation = navigation.child(group);
        }
        navigation
    }

    pub(super) fn engine_control(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let selected = self.engine;
        let label = self.tr("Bộ máy", "Engine");
        let manage = self.tr("Quản lý bộ máy", "Manage engines");
        let not_installed = self.tr("Chưa cài đặt", "Not installed");
        let missing_runtime = self.tr("Thiếu thư viện", "Runtime missing");
        let current = if self
            .model_roots()
            .is_some_and(|roots| roots.readiness_issue(selected).is_none())
        {
            selected.label()
        } else {
            self.tr("Chọn bộ máy", "Choose engine")
        };
        Button::new("toggle-engine")
            .outline()
            .icon(IconName::Layers)
            .label(current)
            .dropdown_caret(true)
            .accessibility_label(format!("{label}: {current}"))
            .disabled(self.busy)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, cx| {
                let roots = studio
                    .upgrade()
                    .and_then(|studio| studio.read(cx).model_roots());
                for engine in Engine::ALL {
                    let issue = roots.as_ref().map_or(Some(EngineNotReady::Model), |roots| {
                        roots.readiness_issue(engine)
                    });
                    let name = match issue {
                        Some(EngineNotReady::Model) => {
                            format!("{} · {not_installed}", engine.label())
                        }
                        Some(EngineNotReady::Runtime) => {
                            format!("{} · {missing_runtime}", engine.label())
                        }
                        None => engine.label().to_owned(),
                    };
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(issue.is_none() && selected == engine)
                            .disabled(issue.is_some())
                            .on_click(move |_, window, cx| {
                                studio
                                    .update(cx, |state, cx| {
                                        if state.model_roots().is_some_and(|roots| {
                                            roots.readiness_issue(engine).is_none()
                                        }) {
                                            state.set_engine(engine, window, cx);
                                        }
                                    })
                                    .ok();
                            }),
                    );
                }
                let studio = studio.clone();
                menu.accessibility_label(label).separator().item(
                    PopupMenuItem::new(manage)
                        .icon(IconName::Settings)
                        .on_click(move |_, window, cx| {
                            studio
                                .update(cx, |state, cx| {
                                    if state.dub.editor.is_some() {
                                        if state.save_dub_project(cx).is_none() {
                                            return;
                                        }
                                        state.dismiss_dub_editor();
                                        window.close_dialog(cx);
                                    }
                                    state.audition.stop();
                                    state.ai.open = false;
                                    state.page = Page::Setup;
                                    cx.notify();
                                })
                                .ok();
                        }),
                )
            })
    }

    pub(super) fn appearance_control(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let selected = self.appearance;
        let (icon, current) = self.appearance_option(selected);
        let options = Appearance::ALL.map(|theme| (theme, self.appearance_option(theme)));
        let label = self.tr("Giao diện", "Appearance");
        Button::new("toggle-appearance")
            .outline()
            .icon(icon)
            .label(current)
            .dropdown_caret(true)
            .accessibility_label(format!("{label}: {current}"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (theme, (icon, name)) in options {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .icon(icon)
                            .checked(selected == theme)
                            .on_click(move |_, window, cx| {
                                studio
                                    .update(cx, |state, cx| state.set_appearance(theme, window, cx))
                                    .ok();
                            }),
                    );
                }
                menu.accessibility_label(label)
            })
    }

    pub(super) fn appearance_option(&self, theme: Appearance) -> (IconName, &'static str) {
        match theme {
            Appearance::System => (IconName::Monitor, self.tr("Hệ thống", "System")),
            Appearance::Light => (IconName::Sun, self.tr("Sáng", "Light")),
            Appearance::Dark => (IconName::Moon, self.tr("Tối", "Dark")),
        }
    }

    pub(super) fn interface_language_control(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let selected = self.english;
        let label = self.tr("Ngôn ngữ giao diện", "Interface language");
        let current = self.tr("Tiếng Việt", "English");
        Button::new("toggle-language")
            .outline()
            .label(self.tr("VI", "EN"))
            .dropdown_caret(true)
            .accessibility_label(format!("{label}: {current}"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (english, name) in [(false, "Tiếng Việt"), (true, "English")] {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(selected == english)
                            .on_click(move |_, _, cx| {
                                studio
                                    .update(cx, |state, cx| {
                                        state.set_interface_language(english, cx)
                                    })
                                    .ok();
                            }),
                    );
                }
                menu.accessibility_label(label)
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
            .on_click(cx.listener(|s, _, window, cx| s.generate(window, cx)))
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
            language_control = language_control.child(
                Button::new("toggle-language-picker")
                    .w_full()
                    .outline()
                    .label(name)
                    .dropdown_caret(true)
                    .aria_expanded(self.language_picker_open)
                    .disabled(self.busy)
                    .on_click(cx.listener(|state, _, _, cx| {
                        state.language_picker_open = !state.language_picker_open;
                        cx.notify();
                    })),
            );
        } else {
            language_control = language_control.child(div().text_sm().child(name));
        }
        if count > 1 && self.language_picker_open {
            let mut options = v_flex()
                .id("language-options")
                .max_h(px(164.))
                .overflow_y_scroll()
                .gap_1()
                .p_1()
                .border_1()
                .rounded_md()
                .border_color(border);
            for language in self.engine.languages() {
                let code = language.code;
                let label = voice_catalog::language_label(self.engine, code, self.english)
                    .unwrap_or(language.label);
                options = options.child(
                    Button::new(SharedString::from(format!("lang-{code}")))
                        .ghost()
                        .w_full()
                        .selected(self.language == code)
                        .label(label)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if s.busy {
                                return;
                            }
                            if s.language != code {
                                s.audition.stop();
                            }
                            s.language = code;
                            s.voice = voice_catalog::voice_for_language(s.engine, s.voice, code);
                            s.language_picker_open = false;
                            s.save_preferences();
                            cx.notify();
                        })),
                );
            }
            language_control = language_control.child(options);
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
