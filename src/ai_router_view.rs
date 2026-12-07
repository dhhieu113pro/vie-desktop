use gpui_kit::component::{
    Selectable,
    input::{Input, InputContentType},
    menu::{DropdownMenu, PopupMenuItem},
};

use super::*;

#[derive(Clone, Copy)]
enum Edit {
    Add,
    Provider(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Translator {
    AiRouter,
    Google,
}

#[derive(Clone, Copy)]
enum Action {
    Review,
    Translate(backend::Language),
    Generate,
}

pub(super) struct RouterView {
    pub open: bool,
    pub settings: ai_router::Settings,
    edit: Option<Edit>,
    name: Entity<InputState>,
    endpoint: Entity<InputState>,
    model: Entity<InputState>,
    key: Entity<InputState>,
    prompt: Entity<TextareaState>,
    translator: Option<Translator>,
    translation_language: Option<&'static str>,
    draft: Option<AiDraft>,
    session: Arc<()>,
    pub pending: Option<String>,
}

struct AiDraft {
    original: SharedString,
    output: String,
    action: Action,
}

impl RouterView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Studio>,
        subscriptions: &mut Vec<Subscription>,
        store: Option<&TakeStore>,
        message: &mut Option<String>,
    ) -> Self {
        let settings = store
            .map(|store| ai_router::Settings::read(store.root()))
            .transpose()
            .unwrap_or_else(|error| {
                *message = Some(format!("AI Router settings: {error:#}"));
                None
            })
            .unwrap_or_default();
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("Mô tả nội dung cần tạo / Describe the narration to generate")
        });
        subscriptions.push(
            cx.subscribe_in(&prompt, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        );
        Self {
            open: false,
            settings,
            edit: None,
            name: cx.new(|cx| InputState::new(window, cx)),
            endpoint: cx.new(|cx| InputState::new(window, cx)),
            model: cx.new(|cx| InputState::new(window, cx)),
            key: cx.new(|cx| InputState::new(window, cx).masked(true)),
            prompt,
            translator: None,
            translation_language: None,
            draft: None,
            session: Arc::new(()),
            pending: None,
        }
    }

    pub fn begin_editor(&mut self, window: &mut Window, cx: &mut Context<Studio>) {
        self.reset_editor();
        self.prompt
            .update(cx, |prompt, cx| prompt.set_value("", window, cx));
    }

    pub fn reset_editor(&mut self) {
        self.session = Arc::new(());
        self.draft = None;
        self.translation_language = None;
    }
}

impl Studio {
    pub(super) fn setup_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        h_flex().gap_2().children(
            [
                (false, "settings-general-tab", self.tr("Chung", "General")),
                (true, "settings-ai-router-tab", "AI Router"),
            ]
            .map(|(router, id, label)| {
                Button::new(id)
                    .outline()
                    .selected(self.ai.open == router)
                    .label(label)
                    .on_click(cx.listener(move |state, _, window, cx| {
                        state.ai.open = router;
                        if !router {
                            state.ai.edit = None;
                            state
                                .ai
                                .key
                                .update(cx, |key, cx| key.set_value("", window, cx));
                        }
                        state.message = None;
                        cx.notify();
                    }))
            }),
        )
    }

    pub(super) fn ai_router_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let mut providers = v_flex().gap_3().child(
            h_flex()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .font_semibold()
                        .child(self.tr("Nhà cung cấp", "Providers")),
                )
                .child(
                    Button::new("ai-add-provider")
                        .primary()
                        .label(self.tr("Thêm nhà cung cấp", "Add provider"))
                        .disabled(self.store.is_none())
                        .on_click(cx.listener(|state, _, window, cx| {
                            state.edit_ai_provider(Edit::Add, window, cx)
                        })),
                ),
        );
        for (index, provider) in self.ai.settings.providers.iter().enumerate() {
            let active = self.ai.settings.active == Some(index);
            providers = providers.child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(div().font_semibold().child(provider.name.clone()))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(provider.model.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(provider.endpoint.clone()),
                            ),
                    )
                    .child(
                        Button::new(("ai-use-provider", index))
                            .outline()
                            .label(if active {
                                self.tr("Đang dùng", "Active")
                            } else {
                                self.tr("Sử dụng", "Use")
                            })
                            .disabled(active)
                            .on_click(cx.listener(move |state, _, _, cx| {
                                let mut settings = state.ai.settings.clone();
                                settings.active = Some(index);
                                state.save_ai_settings(settings, cx);
                            })),
                    )
                    .child(
                        Button::new(("ai-edit-provider", index))
                            .outline()
                            .label(self.tr("Sửa", "Edit"))
                            .on_click(cx.listener(move |state, _, window, cx| {
                                state.edit_ai_provider(Edit::Provider(index), window, cx)
                            })),
                    )
                    .child(
                        Button::new(("ai-remove-provider", index))
                            .ghost()
                            .label(self.tr("Xóa", "Remove"))
                            .disabled(self.ai.edit.is_some())
                            .on_click(cx.listener(move |state, _, _, cx| {
                                state.remove_ai_provider(index, cx)
                            })),
                    ),
            );
        }
        if let Some(edit) = self.ai.edit {
            let field = |label, input: &Entity<InputState>| {
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child(label))
                    .child(gpui_kit::component::input::Input::new(input).aria_label(label))
            };
            providers = providers.child(
                v_flex()
                    .gap_3()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .child(div().font_semibold().child(match edit {
                        Edit::Add => self.tr("Thêm nhà cung cấp", "Add provider"),
                        Edit::Provider(_) => self.tr("Sửa nhà cung cấp", "Edit provider"),
                    }))
                    .child(field(self.tr("Tên", "Name"), &self.ai.name))
                    .child(field("ezRouter URL", &self.ai.endpoint))
                    .child(field(self.tr("ID mô hình", "Model ID"), &self.ai.model))
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_sm().child(self.tr("Khóa API", "API key")))
                            .child(
                                Input::new(&self.ai.key)
                                    .content_type(InputContentType::Password)
                                    .aria_label(self.tr("Khóa API", "API key")),
                            )
                            .children(matches!(edit, Edit::Provider(_)).then(|| {
                                div().text_xs().text_color(muted).child(self.tr(
                                    "Để trống để giữ khóa hiện có.",
                                    "Leave blank to keep the saved key.",
                                ))
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("ai-save-provider")
                                    .primary()
                                    .label(self.tr("Lưu", "Save"))
                                    .on_click(cx.listener(|state, _, window, cx| {
                                        state.save_ai_provider(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("ai-cancel-provider")
                                    .outline()
                                    .label(self.tr("Hủy", "Cancel"))
                                    .on_click(cx.listener(|state, _, window, cx| {
                                        state.ai.edit = None;
                                        state
                                            .ai
                                            .key
                                            .update(cx, |key, cx| key.set_value("", window, cx));
                                        state.message = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }
        workspace::panel("ai-router-settings", "AI Router", providers, cx)
    }

    fn edit_ai_provider(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let existing = match edit {
            Edit::Add => None,
            Edit::Provider(index) => self.ai.settings.providers.get(index),
        };
        let name = existing.map_or("", |provider| provider.name.as_str());
        let endpoint = existing.map_or(ai_router::DEFAULT_URL, |provider| {
            provider.endpoint.as_str()
        });
        let model = existing.map_or("", |provider| provider.model.as_str());
        self.ai
            .name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        self.ai
            .endpoint
            .update(cx, |field, cx| field.set_value(endpoint, window, cx));
        self.ai
            .model
            .update(cx, |field, cx| field.set_value(model, window, cx));
        self.ai
            .key
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.ai.edit = Some(edit);
        self.message = None;
        cx.notify();
    }

    fn save_ai_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.ai.edit else { return };
        let mut settings = self.ai.settings.clone();
        let previous = match edit {
            Edit::Add => None,
            Edit::Provider(index) => settings.providers.get(index),
        };
        let result = ai_router::Provider::new(
            &self.ai.name.read(cx).value(),
            &self.ai.endpoint.read(cx).value(),
            &self.ai.model.read(cx).value(),
            &self.ai.key.read(cx).value(),
            previous,
        );
        let provider = match result {
            Ok(provider) => provider,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        match edit {
            Edit::Add => {
                if settings.active_provider().is_none() {
                    settings.active = Some(settings.providers.len());
                }
                settings.providers.push(provider);
            }
            Edit::Provider(index) => {
                let Some(entry) = settings.providers.get_mut(index) else {
                    return;
                };
                *entry = provider;
            }
        }
        if self.save_ai_settings(settings, cx) {
            self.ai.edit = None;
            self.ai
                .key
                .update(cx, |key, cx| key.set_value("", window, cx));
            cx.notify();
        }
    }

    fn remove_ai_provider(&mut self, index: usize, cx: &mut Context<Self>) {
        let mut settings = self.ai.settings.clone();
        if self.ai.edit.is_some() || index >= settings.providers.len() {
            return;
        }
        settings.providers.remove(index);
        settings.active = settings.active.and_then(|active| {
            if active == index {
                (!settings.providers.is_empty()).then_some(0)
            } else {
                Some(active - usize::from(active > index))
            }
        });
        self.save_ai_settings(settings, cx);
    }

    fn save_ai_settings(&mut self, settings: ai_router::Settings, cx: &mut Context<Self>) -> bool {
        let Some(store) = &self.store else {
            return false;
        };
        match settings.write(store.root()) {
            Ok(()) => {
                self.ai.settings = settings;
                self.message = None;
                cx.notify();
                true
            }
            Err(error) => {
                self.message = Some(format!("AI Router settings: {error:#}"));
                cx.notify();
                false
            }
        }
    }

    pub(super) fn dubbing_ai_tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let provider = self.ai.settings.active_provider();
        let router_label = provider.map_or_else(
            || {
                self.tr(
                    "Thêm nhà cung cấp trong Thiết lập → AI Router.",
                    "Add a provider in Settings → AI Router.",
                )
                .into()
            },
            |provider| format!("{} · {}", provider.name, provider.model),
        );
        let disabled = self.ai.pending.is_some() || self.busy || self.dub_choosing;
        let router_disabled = disabled || provider.is_none();
        let subtitles = self.subtitle_text.read(cx).value();
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(router_label),
            )
            .children(provider.is_none().then(|| {
                Button::new("configure-dub-ai-router")
                    .outline()
                    .label(self.tr("Mở thiết lập AI Router", "Open AI Router settings"))
                    .disabled(self.busy || self.dub_choosing)
                    .on_click(cx.listener(|state, _, window, cx| {
                        if state.save_dub_project(cx).is_some() {
                            state.dismiss_dub_editor();
                            window.close_dialog(cx);
                            state.ai.open = true;
                            state.page = Page::Setup;
                            cx.notify();
                        }
                    }))
            }))
            .child(
                Textarea::new(&self.ai.prompt)
                    .h(px(70.))
                    .disabled(self.ai.pending.is_some()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("ai-review-subtitles")
                            .outline()
                            .label(self.tr("Rà soát phụ đề", "Review subtitles"))
                            .disabled(router_disabled || subtitles.trim().is_empty())
                            .on_click(
                                cx.listener(|state, _, _, cx| state.run_dubbing_ai(Action::Review, cx)),
                            ),
                    )
                    .child(
                        Button::new("ai-generate-subtitles")
                            .outline()
                            .label(self.tr("Tạo nội dung", "Generate content"))
                            .disabled(router_disabled || self.ai.prompt.read(cx).value().trim().is_empty())
                            .on_click(
                                cx.listener(|state, _, _, cx| state.run_dubbing_ai(Action::Generate, cx)),
                            ),
                    ),
            )
            .children(self.ai.pending.as_ref().map(|_| {
                div()
                    .text_sm()
                    .child(self.tr("Đang xử lý phụ đề…", "Processing subtitles…"))
            }))
            .children(self.ai.draft.as_ref().map(|draft| {
                let stale = subtitles != draft.original;
                let language_available = self.draft_language_available(draft);
                let title = match draft.action {
                    Action::Translate(language) => format!(
                        "{} · {}",
                        self.tr("Bản dịch", "Translation"),
                        voice_catalog::language_label(self.engine, language.code, self.english)
                            .unwrap_or(language.label)
                    ),
                    _ => self.tr("Bản nháp AI", "AI draft").to_owned(),
                };
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_semibold()
                            .text_sm()
                            .child(title),
                    )
                    .child(
                        div()
                            .id("dub-ai-preview")
                            .max_h(px(170.))
                            .overflow_y_scroll()
                            .p_2()
                            .rounded_md()
                            .bg(cx.theme().muted)
                            .text_sm()
                            .child(draft.output.clone()),
                    )
                    .children(stale.then(|| {
                        div().text_sm().child(self.tr(
                            "Phụ đề đã thay đổi. Hãy chạy lại để tạo bản nháp mới.",
                            "The subtitles changed. Run the action again to create a new draft.",
                        ))
                    }))
                    .children((!language_available).then(|| {
                        div().text_sm().child(self.tr(
                            "Chọn bộ máy hỗ trợ ngôn ngữ bản dịch để áp dụng.",
                            "Select a dubbing engine that supports this language to apply the translation.",
                        ))
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("ai-apply-subtitles")
                                    .primary()
                                    .label(self.tr("Áp dụng phụ đề", "Apply subtitles"))
                                    .disabled(stale || !language_available || self.busy || self.ai.pending.is_some())
                                    .on_click(cx.listener(|state, _, window, cx| {
                                        if let Some(draft) = &state.ai.draft
                                            && state.subtitle_text.read(cx).value()
                                                == draft.original
                                            && !state.busy
                                            && state.draft_language_available(draft)
                                        {
                                            let draft = state.ai.draft.take().unwrap();
                                            if let Some(project) = state.dub.editor.as_mut() {
                                                if project.subtitles != draft.output {
                                                    project.take_id = None;
                                                    project.export = None;
                                                }
                                                project.subtitles = draft.output.clone();
                                                project.reviewed = matches!(draft.action, Action::Review);
                                            }
                                            if let Action::Translate(language) = draft.action
                                                && state.language != language.code
                                            {
                                                state.audition.stop();
                                                state.language = language.code;
                                                state.voice = voice_catalog::voice_for_language(
                                                    state.engine, state.voice, language.code,
                                                );
                                                state.save_preferences();
                                            }
                                            state.subtitle_text.update(cx, |field, cx| {
                                                field.set_value(draft.output, window, cx)
                                            });
                                            state.dub.show_cues = true;
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(
                                Button::new("ai-discard-subtitles")
                                    .ghost()
                                    .label(self.tr("Bỏ bản nháp", "Discard draft"))
                                    .on_click(cx.listener(|state, _, _, cx| {
                                        state.ai.draft = None;
                                        cx.notify();
                                    })),
                            ),
                    )
            }))
            .child(self.dubbing_translation_controls(disabled, subtitles.trim().is_empty(), cx))
    }

    fn translator(&self) -> Translator {
        self.ai.translator.unwrap_or_else(|| {
            if self.ai.settings.active_provider().is_some() {
                Translator::AiRouter
            } else {
                Translator::Google
            }
        })
    }

    fn draft_language_available(&self, draft: &AiDraft) -> bool {
        match draft.action {
            Action::Translate(target) => self
                .engine
                .languages()
                .iter()
                .any(|language| language.code == target.code),
            _ => true,
        }
    }

    fn dubbing_translation_controls(
        &self,
        disabled: bool,
        empty: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let translator = self.translator();
        let languages = self.engine.languages();
        let language = self
            .ai
            .translation_language
            .and_then(|code| languages.iter().find(|language| language.code == code))
            .or_else(|| {
                languages
                    .iter()
                    .find(|language| language.code == self.language && language.code != "auto")
            })
            .or_else(|| languages.iter().find(|language| language.code != "auto"))
            .copied()
            .unwrap_or(languages[0]);
        let language_label =
            voice_catalog::language_label(self.engine, language.code, self.english)
                .unwrap_or(language.label);
        let options = [
            (Translator::AiRouter, "AI Router"),
            (Translator::Google, "Google Translate"),
        ];
        let engine = self.engine;
        let english = self.english;
        let translator_control = Button::new("dub-translator")
            .outline()
            .label(if translator == Translator::AiRouter {
                "AI Router"
            } else {
                "Google Translate"
            })
            .dropdown_caret(true)
            .accessibility_label(self.tr("Dịch vụ dịch", "Translation service"))
            .disabled(disabled)
            .dropdown_menu(move |mut menu, _, _| {
                for (service, name) in options {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(translator == service)
                            .on_click(move |_, _, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.ai.translator = Some(service);
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });
        let studio = cx.entity().downgrade();
        let language_control = Button::new("dub-translation-language")
            .outline()
            .label(language_label)
            .dropdown_caret(true)
            .accessibility_label(self.tr("Ngôn ngữ đích", "Target language"))
            .disabled(disabled || languages.len() == 1)
            .dropdown_menu(move |mut menu, _, _| {
                for target in languages.iter().filter(|item| item.code != "auto") {
                    let code = target.code;
                    let studio = studio.clone();
                    let label = voice_catalog::language_label(engine, code, english)
                        .unwrap_or(target.label);
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(language.code == code)
                            .on_click(move |_, _, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.ai.translation_language = Some(code);
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(self.tr("Dịch phụ đề", "Subtitle translation")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(translator_control)
                    .child(language_control)
                    .child(
                        Button::new("translate-subtitles")
                            .outline()
                            .label(self.tr("Dịch", "Translate"))
                            .disabled(
                                disabled
                                    || empty
                                    || (translator == Translator::AiRouter
                                        && self.ai.settings.active_provider().is_none()),
                            )
                            .on_click(cx.listener(move |state, _, _, cx| {
                                state.run_dubbing_ai(Action::Translate(language), cx)
                            })),
                    ),
            )
            .children((translator == Translator::Google).then(|| {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.tr(
                        "Dịch sẽ gửi văn bản phụ đề đến Google.",
                        "Translate sends the subtitle text to Google.",
                    ))
            }))
    }

    fn run_dubbing_ai(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.ai.pending.is_some() || self.busy || self.dub_choosing {
            return;
        }
        let Some(project) = &self.dub.editor else {
            return;
        };
        let provider = self.ai.settings.active_provider().cloned();
        let google =
            matches!(action, Action::Translate(_)) && self.translator() == Translator::Google;
        if provider.is_none() && !google {
            return;
        }
        let project_id = project.id.clone();
        let duration = project.video.as_ref().and_then(|video| video.duration);
        let original = self.subtitle_text.read(cx).value();
        let input = if matches!(action, Action::Generate) {
            self.ai.prompt.read(cx).value()
        } else {
            original.clone()
        };
        let target_language = self
            .engine
            .languages()
            .iter()
            .find(|language| language.code == self.language && language.code != "auto")
            .map_or(
                if self.english {
                    "English"
                } else {
                    "Vietnamese"
                },
                |language| language.label,
            );
        self.ai.pending = Some(project_id);
        self.ai.draft = None;
        self.message = None;
        let session = self.ai.session.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match action {
                        Action::Review => provider.unwrap().review(&input),
                        Action::Generate => {
                            provider
                                .unwrap()
                                .generate(&input, target_language, duration)
                        }
                        Action::Translate(language) => {
                            let service = if google {
                                translation::Service::Google
                            } else {
                                translation::Service::AiRouter(provider.unwrap())
                            };
                            service.translate(&input, language)
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.ai.pending = None;
                if Arc::ptr_eq(&session, &state.ai.session) && state.dub.editor.is_some() {
                    match result {
                        Ok(output) => {
                            state.ai.draft = Some(AiDraft {
                                original,
                                output,
                                action,
                            })
                        }
                        Err(error) => state.message = Some(format!("{error:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(all(test, feature = "ui-smoke"))]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;
    use std::time::{Duration, Instant};

    #[::core::prelude::v1::test]
    #[ignore = "run with an isolated VIE_DESKTOP_DATA_DIR and installed Turbo runtime"]
    fn settings_provider_applies_review_and_dubs_the_project() -> Result<()> {
        apply_and_dub(Action::Review, "Xin chao Viet Nam.")
    }

    #[::core::prelude::v1::test]
    #[ignore = "run with an isolated VIE_DESKTOP_DATA_DIR and installed Turbo runtime"]
    fn settings_provider_applies_translation_and_dubs_the_project() -> Result<()> {
        apply_and_dub(
            Action::Translate(backend::Language {
                code: "vi",
                label: "Vietnamese",
            }),
            "Hello, Vietnam.",
        )
    }

    fn apply_and_dub(action: Action, source: &str) -> Result<()> {
        let store = TakeStore::open()?;
        assert!(std::env::var_os("VIE_DESKTOP_DATA_DIR").is_some());
        let (url, mock) = ai_router::tests::mock_reply(r#"["Xin chào Việt Nam."]"#)?;
        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            Some("Dubbing AI editor test"),
            gpui_kit::platform::current_platform(true).text_system(),
        );
        let (handle, studio) = app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(1420.), px(1120.)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut studio = Studio::new(window, cx);
                        studio.page = Page::Setup;
                        studio
                    })
                },
            )
            .unwrap()
        });
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("settings-ai-router-tab", cx);
            window.click("ai-add-provider", cx);
            let state = studio.read(cx);
            let fields = [
                (state.ai.name.clone(), "Local router"),
                (state.ai.endpoint.clone(), url.as_str()),
                (state.ai.model.clone(), "fixture/model"),
                (state.ai.key.clone(), ai_router::tests::TEST_KEY),
            ];
            for (field, text) in fields {
                field.update(cx, |field, cx| field.set_value(text, window, cx));
            }
            window.click("ai-save-provider", cx);
            let settings = ai_router::Settings::read(store.root()).unwrap();
            assert_eq!(settings.active_provider().unwrap().model, "fixture/model");

            window.click(("page", Page::Subtitles as usize), cx);
            window.click("add-dub-project", cx);
            let field = studio.read(cx).subtitle_text.clone();
            field.update(cx, |field, cx| {
                field.set_value(
                    format!("1\n00:00:01,500 --> 00:00:04,000\n{source}"),
                    window,
                    cx,
                )
            });
            window.render_frame(cx);
            match action {
                Action::Translate(_) => {
                    assert_ne!(window.find("translate-subtitles").disabled(), Some(true));
                    window.click("translate-subtitles", cx);
                }
                _ => {
                    assert_ne!(window.find("ai-review-subtitles").disabled(), Some(true));
                    studio.update(cx, |studio, cx| studio.run_dubbing_ai(action, cx));
                }
            }
        })
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            app.run_until_parked();
            if app.read(|cx| studio.read(cx).ai.pending.is_none()) {
                break;
            }
            assert!(Instant::now() < deadline, "AI Router did not finish");
            std::thread::sleep(Duration::from_millis(20));
        }
        mock.join().unwrap();
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let draft = studio.read(cx).ai.draft.as_ref().unwrap();
            let cue = subtitles::parse(&draft.output).unwrap().remove(0);
            assert_eq!((cue.start_ms, cue.end_ms), (1500, 4000));
            window.scroll(
                "ai-review-subtitles",
                ScrollDelta::Pixels(point(px(0.), px(-360.))),
                cx,
            );
            window.click("ai-apply-subtitles", cx);
            let state = studio.read(cx);
            assert_eq!(
                state.dub.editor.as_ref().unwrap().reviewed,
                matches!(action, Action::Review)
            );
            assert!(
                state
                    .subtitle_text
                    .read(cx)
                    .value()
                    .contains("Xin chào Việt Nam.")
            );
            studio.update(cx, |studio, cx| studio.run_srt(cx));
        })
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            app.run_until_parked();
            if app.read(|cx| !studio.read(cx).busy) {
                break;
            }
            assert!(Instant::now() < deadline, "Dubbed audio did not finish");
            std::thread::sleep(Duration::from_millis(25));
        }
        let projects = crate::dubbing_projects::Project::load(store.root())?;
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].reviewed, matches!(action, Action::Review));
        app.read(|cx| {
            let state = studio.read(cx);
            let take = state
                .current_dub_take(cx)
                .unwrap_or_else(|| panic!("{:?}", state.message));
            assert_eq!(projects[0].take_id.as_deref(), Some(take.id.as_str()));
            assert!(store.wav(take).is_file());
            assert!(store.subtitle_file(take).is_file());
        });
        Ok(())
    }
}
