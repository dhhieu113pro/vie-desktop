use super::*;
use gpui_kit::component::{
    Selectable, WindowExt as _,
    input::Input,
    menu::{DropdownMenu, PopupMenuItem},
};

pub(super) struct ProviderEditor {
    name: Entity<InputState>,
    address: Entity<InputState>,
    model: Entity<InputState>,
    key: Entity<InputState>,
    editing: Option<usize>,
    from_dubbing: bool,
    checking: bool,
    tested: bool,
}

impl ProviderEditor {
    pub fn new(window: &mut Window, cx: &mut Context<Studio>) -> Self {
        Self {
            name: cx.new(|cx| InputState::new(window, cx).placeholder("Provider name")),
            address: cx.new(|cx| InputState::new(window, cx).placeholder("https://…/v1")),
            model: cx.new(|cx| InputState::new(window, cx).placeholder("Model ID")),
            key: cx.new(|cx| {
                let mut input = InputState::new(window, cx).placeholder("API key");
                input.set_masked(true, window, cx);
                input
            }),
            editing: None,
            from_dubbing: false,
            checking: false,
            tested: false,
        }
    }

    fn load(
        &mut self,
        index: Option<usize>,
        profile: Option<&ai_providers::Profile>,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        self.editing = index;
        self.tested = false;
        let fields = [
            (&self.name, profile.map_or("", |profile| &profile.name)),
            (
                &self.address,
                profile.map_or("", |profile| &profile.address),
            ),
            (&self.model, profile.map_or("", |profile| &profile.model)),
            (&self.key, ""),
        ];
        for (field, value) in fields {
            field.update(cx, |input, cx| input.set_value(value, window, cx));
        }
    }
}

impl Studio {
    pub(super) fn open_ai_providers(&mut self, cx: &mut Context<Self>) {
        self.ai_provider_editor.from_dubbing = self.page == Page::Subtitles;
        self.page = Page::AiProviders;
        cx.notify();
    }

    pub(super) fn ai_provider_picker(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let selected = self.ai_profiles.selected;
        let fallback = self.ai_profiles.fallback;
        let fallback_label = self.tr("Mặc định (dự phòng)", "Default (fallback)");
        let profiles: Vec<_> = self
            .ai_profiles
            .items
            .iter()
            .map(|profile| profile.name.clone())
            .collect();
        Button::new(id)
            .outline()
            .dropdown_caret(true)
            .label(if fallback {
                fallback_label.into()
            } else {
                self.ai_profiles
                    .selected()
                    .map(|profile| profile.name.clone())
                    .unwrap_or_else(|| self.tr("Chọn nhà cung cấp AI", "Choose AI provider").into())
            })
            .disabled(profiles.is_empty() || self.busy)
            .dropdown_menu(move |mut menu, _, _| {
                let default_studio = studio.clone();
                menu = menu.item(
                    PopupMenuItem::new(fallback_label)
                        .checked(fallback)
                        .on_click(move |_, _, cx| {
                            let _ = default_studio
                                .update(cx, |state, cx| state.select_ai_provider(None, cx));
                        }),
                );
                for (index, name) in profiles.iter().enumerate() {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(!fallback && selected == Some(index))
                            .on_click(move |_, _, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.select_ai_provider(Some(index), cx)
                                });
                            }),
                    );
                }
                menu
            })
    }

    pub(super) fn ai_providers_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editor = &self.ai_provider_editor;
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let fallback = self.ai_profiles.fallback;
        let mut profiles = v_flex()
            .w_full()
            .rounded_md()
            .border_1()
            .border_color(border);
        if self.ai_profiles.items.is_empty() {
            profiles = profiles.child(
                div()
                    .p_4()
                    .text_sm()
                    .text_color(muted)
                    .child(self.tr("Chưa có nhà cung cấp.", "No providers configured.")),
            );
        }
        for (index, profile) in self.ai_profiles.items.iter().enumerate() {
            let active = !fallback && self.ai_profiles.selected == Some(index);
            profiles = profiles.child(
                h_flex()
                    .gap_3()
                    .p_3()
                    .flex_wrap()
                    .when(index > 0, |row| row.border_t_1().border_color(border))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(150.))
                            .gap_1()
                            .child(div().font_semibold().truncate().child(profile.name.clone()))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .truncate()
                                    .child(profile.model.clone()),
                            )
                            .when(
                                profile.requires_key && profile.session_key.is_empty(),
                                |row| {
                                    row.child(
                                        div().text_sm().text_color(muted).child(
                                            self.tr("Cần nhập khóa API", "API key required"),
                                        ),
                                    )
                                },
                            ),
                    )
                    .child(
                        Button::new(("ai-provider-use", index))
                            .outline()
                            .selected(active)
                            .label(if active {
                                self.tr("Đang dùng", "In use")
                            } else {
                                self.tr("Sử dụng", "Use")
                            })
                            .accessibility_label(format!(
                                "{} {}",
                                if active {
                                    self.tr("Đang dùng", "In use")
                                } else {
                                    self.tr("Sử dụng", "Use")
                                },
                                profile.name
                            ))
                            .disabled(self.busy || active)
                            .on_click(cx.listener(move |state, _, _, cx| {
                                state.select_ai_provider(Some(index), cx)
                            })),
                    )
                    .when(fallback, |row| {
                        row.child(
                            h_flex()
                                .gap_1()
                                .child(
                                    Button::new(("ai-provider-earlier", index))
                                        .ghost()
                                        .label("↑")
                                        .accessibility_label(format!(
                                            "{} {}",
                                            self.tr("Đưa lên", "Move up"),
                                            profile.name
                                        ))
                                        .disabled(index == 0 || self.busy)
                                        .on_click(cx.listener(move |state, _, _, cx| {
                                            if let Some(previous) = index.checked_sub(1) {
                                                state.reorder_ai_provider(index, previous, cx);
                                            }
                                        })),
                                )
                                .child(
                                    Button::new(("ai-provider-later", index))
                                        .ghost()
                                        .label("↓")
                                        .accessibility_label(format!(
                                            "{} {}",
                                            self.tr("Đưa xuống", "Move down"),
                                            profile.name
                                        ))
                                        .disabled(
                                            index + 1 == self.ai_profiles.items.len() || self.busy,
                                        )
                                        .on_click(cx.listener(move |state, _, _, cx| {
                                            state.reorder_ai_provider(index, index + 1, cx)
                                        })),
                                ),
                        )
                    })
                    .child(
                        Button::new(("ai-provider-edit", index))
                            .ghost()
                            .label(self.tr("Sửa", "Edit"))
                            .accessibility_label(format!(
                                "{} {}",
                                self.tr("Sửa", "Edit"),
                                profile.name
                            ))
                            .disabled(self.busy)
                            .on_click(cx.listener(move |state, _, window, cx| {
                                state.open_provider_editor(Some(index), window, cx)
                            })),
                    ),
            );
        }
        v_flex()
            .w_full()
            .max_w(px(760.))
            .gap_4()
            .child(
                h_flex()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .text_2xl()
                            .font_semibold()
                            .child(self.tr("Nhà cung cấp AI", "AI Providers")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .when(editor.from_dubbing, |actions| {
                                actions.child(
                                    Button::new("ai-provider-back")
                                        .outline()
                                        .label(self.tr("Quay lại lồng tiếng", "Back to dubbing"))
                                        .on_click(cx.listener(|state, _, _, cx| {
                                            state.page = Page::Subtitles;
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("ai-provider-new")
                                    .primary()
                                    .label(self.tr("Thêm nhà cung cấp", "Add provider"))
                                    .disabled(self.busy || self.store.is_none())
                                    .on_click(cx.listener(|state, _, window, cx| {
                                        state.open_provider_editor(None, window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex().gap_3().p_3().flex_wrap().rounded_md().border_1().border_color(border)
                    .child(v_flex().flex_1().min_w(px(150.)).gap_1()
                        .child(div().font_semibold().child(self.tr("Mặc định (dự phòng)", "Default (fallback)")))
                        .child(div().text_sm().text_color(muted).child(self.tr(
                            "Thử từ trên xuống dưới. Bỏ qua nhà cung cấp thiếu khóa API.",
                            "Tries providers from top to bottom and skips any with missing API keys.",
                        ))))
                    .child(Button::new("ai-provider-use-default").outline().selected(fallback)
                        .label(if fallback { self.tr("Đang dùng", "In use") } else { self.tr("Sử dụng", "Use") })
                        .accessibility_label(if fallback {
                            self.tr("Đang dùng tuyến mặc định", "Default fallback in use")
                        } else { self.tr("Dùng tuyến mặc định", "Use default fallback") })
                        .disabled(fallback || self.ai_profiles.items.is_empty() || self.busy)
                        .on_click(cx.listener(|state, _, _, cx| state.select_ai_provider(None, cx)))),
            )
            .child(profiles)
    }

    fn open_provider_editor(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.message = None;
        let profile = index.and_then(|index| self.ai_profiles.items.get(index));
        self.ai_provider_editor.load(index, profile, window, cx);

        let studio = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let Some(studio) = studio.upgrade() else {
                return dialog;
            };
            let handle = studio.downgrade();
            studio.update(cx, |state, cx| {
                let checking = state.ai_provider_editor.checking;
                dialog
                    .width(px(480.))
                    .keyboard(!checking)
                    .close_button(!checking)
                    .overlay_closable(!checking)
                    .title(if index.is_some() {
                        state.tr("Sửa nhà cung cấp", "Edit provider")
                    } else {
                        state.tr("Thêm nhà cung cấp", "Add provider")
                    })
                    .on_close(move |_, window, cx| {
                        let _ =
                            handle.update(cx, |state, cx| state.clear_provider_editor(window, cx));
                    })
                    .child(state.provider_editor_form(cx))
            })
        });
    }

    fn clear_provider_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_provider_editor.load(None, None, window, cx);
        self.message = None;
        cx.notify();
    }

    fn provider_editor_form(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let editor = &self.ai_provider_editor;
        let fields = [
            (self.tr("Tên", "Name"), &editor.name),
            (self.tr("URL cơ sở", "Base URL"), &editor.address),
            (self.tr("ID mô hình", "Model ID"), &editor.model),
            (
                if editor
                    .editing
                    .and_then(|i| self.ai_profiles.items.get(i))
                    .is_some_and(|p| !p.session_key.is_empty())
                {
                    self.tr(
                        "Đã có khóa API · Để trống để giữ nếu URL không đổi",
                        "API key set · Leave blank to keep for the same URL",
                    )
                } else {
                    self.tr("Khóa API (tùy chọn)", "API key (optional)")
                },
                &editor.key,
            ),
        ];
        let disabled = self.busy || editor.checking;
        v_flex().gap_3()
            .children(fields.map(|(label, input)| v_flex().gap_1()
                .child(div().text_sm().child(label)).child(Input::new(input).disabled(disabled))))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(if cfg!(windows) {
                self.tr("Windows mã hóa khóa API theo tài khoản của bạn. Thử kết nối sẽ gửi một tin nhắn ngắn đến mô hình.", "Windows encrypts saved keys for your account. Testing sends a short message to the model.")
            } else { self.tr(
                "Khóa API chỉ dùng trong phiên này. Thử kết nối sẽ gửi một tin nhắn ngắn đến mô hình.",
                "API keys stay in this session. Testing sends a short message to the model.",
            ) }))
            .when(editor.checking, |form| form.child(div().text_sm()
                .child(self.tr("Đang kiểm tra kết nối…", "Testing connection…"))))
            .when(editor.tested, |form| form.child(div().text_sm()
                .child(self.tr("Lần thử kết nối gần nhất đã thành công.", "Last connection test succeeded."))))
            .children(self.message.as_ref().map(|message| div().text_sm()
                .text_color(cx.theme().danger).child(message.clone())))
            .child(h_flex().gap_2().justify_end().flex_wrap()
                .child(Button::new("ai-provider-cancel").ghost().label(self.tr("Hủy", "Cancel"))
                    .disabled(editor.checking)
                    .on_click(cx.listener(|state, _, window, cx| {
                        state.clear_provider_editor(window, cx);
                        window.close_dialog(cx);
                    })))
                .child(Button::new("ai-provider-test").outline()
                    .label(self.tr("Thử kết nối", "Test connection"))
                    .disabled(disabled)
                    .on_click(cx.listener(|state, _, window, cx| state.check_ai_provider(false, window, cx))))
                .child(Button::new("ai-provider-save").primary()
                    .label(self.tr("Lưu nhà cung cấp", "Save provider"))
                    .disabled(disabled || self.store.is_none())
                    .on_click(cx.listener(|state, _, window, cx| state.check_ai_provider(true, window, cx)))))
    }

    fn select_ai_provider(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        if self.busy
            || self.ai_provider_editor.checking
            || self.ai_profiles.items.is_empty()
            || index.is_some_and(|index| index >= self.ai_profiles.items.len())
        {
            return;
        }
        let mut updated = self.ai_profiles.clone();
        updated.fallback = index.is_none();
        if let Some(index) = index {
            updated.selected = Some(index);
        }
        self.commit_ai_profiles(updated, cx);
    }

    fn reorder_ai_provider(&mut self, index: usize, destination: usize, cx: &mut Context<Self>) {
        if self.busy
            || self.ai_provider_editor.checking
            || index.max(destination) >= self.ai_profiles.items.len()
        {
            return;
        }
        let mut updated = self.ai_profiles.clone();
        updated.items.swap(index, destination);
        updated.selected = match updated.selected {
            Some(selected) if selected == index => Some(destination),
            Some(selected) if selected == destination => Some(index),
            selected => selected,
        };
        self.commit_ai_profiles(updated, cx);
    }

    fn check_ai_provider(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.ai_provider_editor.checking {
            return;
        }
        self.ai_provider_editor.tested = false;
        self.message = None;
        let editor = &self.ai_provider_editor;
        let profile = ai_providers::Profile::new(
            &editor.name.read(cx).value(),
            &editor.address.read(cx).value(),
            &editor.model.read(cx).value(),
            &editor.key.read(cx).value(),
        );
        let mut profile = match profile {
            Ok(profile) => profile,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let mut updated = self.ai_profiles.clone();
        let selected = if let Some(index) = editor.editing {
            let Some(old) = updated.items.get_mut(index) else {
                return;
            };
            if profile.session_key.is_empty() && profile.address == old.address {
                profile.session_key = old.session_key.clone();
                profile.requires_key = old.requires_key;
            }
            *old = profile;
            index
        } else {
            updated.items.push(profile);
            updated.items.len() - 1
        };
        if updated.items.iter().enumerate().any(|(index, item)| {
            selected != index
                && item
                    .name
                    .eq_ignore_ascii_case(&updated.items[selected].name)
        }) {
            self.message = Some(
                self.tr(
                    "Tên nhà cung cấp đã tồn tại.",
                    "That provider name is already in use.",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        updated.selected = Some(selected);
        let route = match updated.direct_route(selected) {
            Ok(route) => route,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.ai_provider_editor.checking = true;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { route.test_connection() })
                .await;
            let _ = this.update_in(cx, |state, window, cx| {
                state.ai_provider_editor.checking = false;
                match result {
                    Ok(()) if save => {
                        if state.commit_ai_profiles(updated, cx) {
                            state.clear_provider_editor(window, cx);
                            window.close_dialog(cx);
                        }
                    }
                    Ok(()) => state.ai_provider_editor.tested = true,
                    Err(error) => state.message = Some(format!("{error:#}")),
                }
                window.refresh();
                cx.notify();
            });
        })
        .detach();
    }

    fn commit_ai_profiles(
        &mut self,
        updated: ai_providers::Profiles,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        let saved = match updated.save(store.root()) {
            Ok(()) => {
                self.ai_profiles = updated;
                self.message = None;
                true
            }
            Err(error) => {
                self.message = Some(format!("{error:#}"));
                false
            }
        };
        cx.notify();
        saved
    }
}
