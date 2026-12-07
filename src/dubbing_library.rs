use std::time::Duration;

use anyhow::Context as _;
use gpui_kit::{
    assets::IconName,
    component::{
        Selectable,
        dialog::DialogFooter,
        input::Input,
        menu::{DropdownMenu, PopupMenuItem},
    },
};

use super::*;
use crate::dubbing_projects::{Project, VoiceSettings};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Draft,
    Working,
    AudioReady,
    Exported,
}

impl Status {
    fn label(self, studio: &Studio) -> &'static str {
        match self {
            Self::Draft => studio.tr("Bản nháp", "Draft"),
            Self::Working => studio.tr("Đang xử lý", "Processing"),
            Self::AudioReady => studio.tr("Đã tạo âm thanh", "Audio ready"),
            Self::Exported => studio.tr("Đã xuất video", "Exported"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Length {
    Short,
    Medium,
    Long,
    Unknown,
}

impl Length {
    fn of(duration: Option<Duration>) -> Self {
        match duration.map(|duration| duration.as_secs()) {
            Some(0..=59) => Self::Short,
            Some(60..=299) => Self::Medium,
            Some(_) => Self::Long,
            None => Self::Unknown,
        }
    }

    fn label(self, studio: &Studio) -> &'static str {
        match self {
            Self::Short => studio.tr("Dưới 1 phút", "Under 1 minute"),
            Self::Medium => studio.tr("Từ 1 đến dưới 5 phút", "1 to under 5 minutes"),
            Self::Long => studio.tr("Từ 5 phút", "5 minutes or more"),
            Self::Unknown => studio.tr("Chưa rõ thời lượng", "Unknown length"),
        }
    }
}

pub(super) struct Library {
    projects: Vec<Project>,
    query: Entity<InputState>,
    title: Entity<InputState>,
    pub youtube: Entity<InputState>,
    status: Option<Status>,
    length: Option<Length>,
    grid: bool,
    pub show_cues: bool,
    pub editor: Option<Project>,
    pub processing: Option<String>,
}

impl Library {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Studio>,
        subscriptions: &mut Vec<Subscription>,
        store: Option<&TakeStore>,
        message: &mut Option<String>,
    ) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Tìm video hoặc phụ đề / Search videos or subtitles")
        });
        let title = cx.new(|cx| InputState::new(window, cx));
        let youtube = cx
            .new(|cx| InputState::new(window, cx).placeholder("https://www.youtube.com/watch?v=…"));
        for field in [&query, &title, &youtube] {
            subscriptions.push(cx.subscribe_in(
                field,
                window,
                |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ));
        }
        let projects = store
            .map(|store| Project::load(store.root()))
            .transpose()
            .unwrap_or_else(|error| {
                *message = Some(format!("{error:#}"));
                None
            })
            .unwrap_or_default();
        Self {
            projects,
            query,
            title,
            youtube,
            status: None,
            length: None,
            grid: true,
            show_cues: true,
            editor: None,
            processing: None,
        }
    }

    fn add_or_replace(&mut self, project: Project) {
        if let Some(previous) = self.projects.iter_mut().find(|item| item.id == project.id) {
            *previous = project;
        } else {
            self.projects.insert(0, project);
        }
    }

    pub(super) fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }
}

impl Studio {
    fn dub_status(&self, project: &Project) -> Status {
        if self.dub.processing.as_deref() == Some(project.id.as_str())
            || self.ai.pending.as_deref() == Some(project.id.as_str())
        {
            Status::Working
        } else if project.export.as_ref().is_some_and(|path| path.is_file()) {
            Status::Exported
        } else if self.dub_take(project).is_some() {
            Status::AudioReady
        } else {
            Status::Draft
        }
    }

    pub(super) fn dubbing_library(
        &self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let query = self.dub.query.read(cx).value().to_lowercase();
        let keywords: Vec<_> = query.split_whitespace().collect();
        let mut rows = h_flex().flex_wrap().items_start();
        let mut count = 0;
        for project in &self.dub.projects {
            let status = self.dub_status(project);
            let duration = project.video.as_ref().and_then(|video| video.duration);
            if self.dub.status.is_some_and(|filter| filter != status)
                || self
                    .dub
                    .length
                    .is_some_and(|filter| filter != Length::of(duration))
                || !project.matches(&keywords)
            {
                continue;
            }
            count += 1;
            let id = project.id.clone();
            let name = project.title_or_filename();
            let title = if name.is_empty() {
                self.tr("Video chưa đặt tên", "Untitled video")
            } else {
                name
            };
            let source = project
                .video
                .as_ref()
                .and_then(|video| video.path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.tr("Chưa chọn video", "No source video").into());
            let length = duration.map_or_else(
                || Length::Unknown.label(self).to_owned(),
                read_player::player_time,
            );
            let details = v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().truncate().font_semibold().child(title.to_owned()))
                .child(div().truncate().text_sm().text_color(muted).child(source))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(format!("{} · {length}", status.label(self))),
                );
            let thumbnail = project
                .video
                .as_ref()
                .and_then(|video| video.thumbnail.as_ref())
                .filter(|path| path.is_file());
            let artwork = h_flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded_md()
                .overflow_hidden()
                .bg(cx.theme().muted)
                .text_color(muted)
                .when_else(
                    self.dub.grid,
                    |icon| {
                        icon.w_full()
                            .h(px(if thumbnail.is_some() { 144. } else { 74. }))
                    },
                    |icon| icon.w(px(78.)).h(px(44.)),
                )
                .when_else(
                    thumbnail.is_some(),
                    |artwork| {
                        artwork.children(thumbnail.map(|path| {
                            img(path.clone())
                                .w_full()
                                .h_full()
                                .object_fit(ObjectFit::Cover)
                        }))
                    },
                    |artwork| artwork.child(gpui_kit::component::Icon::new(IconName::Video)),
                );
            let edit = Button::new(SharedString::from(format!("edit-dub-project-{id}")))
                .outline()
                .label(self.tr("Sửa", "Edit"))
                .disabled(self.busy || self.dub_choosing)
                .on_click(
                    cx.listener(move |s, _, window, cx| s.open_dub_editor(Some(&id), window, cx)),
                );
            rows = rows.child(
                div()
                    .w(if wide && self.dub.grid {
                        relative(0.5)
                    } else {
                        relative(1.)
                    })
                    .pr_2()
                    .pb_2()
                    .child(
                        div()
                            .flex()
                            .when_else(
                                self.dub.grid,
                                |card| card.flex_col(),
                                |card| card.flex_row().items_center(),
                            )
                            .gap_3()
                            .p_3()
                            .rounded_lg()
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(artwork)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_1()
                                    .min_w_0()
                                    .child(details)
                                    .child(edit),
                            ),
                    ),
            );
        }
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .child(self.tr("Phụ đề và lồng tiếng", "Subtitles and dubbing")),
                    )
                    .child(
                        Button::new("add-dub-project")
                            .primary()
                            .icon(IconName::Plus)
                            .label(self.tr("Thêm mới", "Add new"))
                            .disabled(self.busy || self.store.is_none() || self.dub_choosing)
                            .on_click(
                                cx.listener(|s, _, window, cx| s.open_dub_editor(None, window, cx)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(190.))
                            .child(Input::new(&self.dub.query)),
                    )
                    .child(self.dub_status_filter(cx))
                    .child(self.dub_length_filter(cx))
                    .child(self.dub_view_toggle(false, cx))
                    .child(self.dub_view_toggle(true, cx)),
            )
            .when_else(
                count == 0,
                |library| {
                    let empty = if self.dub.projects.is_empty() {
                        self.tr(
                            "Chưa có video. Chọn Thêm mới để bắt đầu.",
                            "No videos yet. Choose Add new to start.",
                        )
                    } else {
                        self.tr(
                            "Không tìm thấy video phù hợp.",
                            "No videos match your search.",
                        )
                    };
                    library.child(div().p_5().text_sm().text_color(muted).child(empty))
                },
                |library| library.child(rows),
            )
    }

    fn dub_view_toggle(&self, grid: bool, cx: &mut Context<Self>) -> Button {
        let (icon, label) = if grid {
            (IconName::LayoutGrid, self.tr("Dạng lưới", "Grid view"))
        } else {
            (IconName::List, self.tr("Dạng danh sách", "List view"))
        };
        Button::new(if grid { "dub-grid" } else { "dub-list" })
            .outline()
            .selected(self.dub.grid == grid)
            .icon(icon)
            .tooltip(label)
            .accessibility_label(label)
            .on_click(cx.listener(move |state, _, _, cx| {
                state.dub.grid = grid;
                cx.notify();
            }))
    }

    fn dub_status_filter(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let selected = self.dub.status;
        let all = self.tr("Mọi trạng thái", "All statuses");
        let options = [
            Status::Draft,
            Status::Working,
            Status::AudioReady,
            Status::Exported,
        ]
        .map(|status| (Some(status), status.label(self)));
        Button::new("dub-status-filter")
            .outline()
            .label(selected.map_or(all, |status| status.label(self)))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (status, label) in std::iter::once((None, all)).chain(options) {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(status == selected)
                            .on_click(move |_, _, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.dub.status = status;
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn dub_length_filter(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let selected = self.dub.length;
        let all = self.tr("Mọi thời lượng", "All lengths");
        let options = [Length::Short, Length::Medium, Length::Long, Length::Unknown]
            .map(|length| (Some(length), length.label(self)));
        Button::new("dub-length-filter")
            .outline()
            .label(selected.map_or(all, |length| length.label(self)))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (length, label) in std::iter::once((None, all)).chain(options) {
                    let studio = studio.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(length == selected)
                            .on_click(move |_, _, cx| {
                                let _ = studio.update(cx, |state, cx| {
                                    state.dub.length = length;
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
    }

    pub(super) fn open_dub_editor(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dub.editor.is_some() || self.busy || self.store.is_none() {
            return;
        }
        let project = if let Some(id) = id {
            let Some(project) = self.dub.projects.iter().find(|project| project.id == id) else {
                return;
            };
            project.clone()
        } else {
            Project::new()
        };
        self.dub
            .title
            .update(cx, |field, cx| field.set_value(&project.title, window, cx));
        self.subtitle_text.update(cx, |field, cx| {
            field.set_value(&project.subtitles, window, cx)
        });
        self.dub.youtube.update(cx, |field, cx| {
            field.set_value(project.youtube_url.as_deref().unwrap_or(""), window, cx)
        });
        if let Some(voice) = &project.voice
            && self
                .model_roots()
                .is_some_and(|roots| roots.readiness_issue(voice.engine).is_none())
        {
            self.audition.stop();
            self.engine = voice.engine;
            self.language = self
                .engine
                .languages()
                .iter()
                .find(|language| language.code == voice.language)
                .map_or(self.engine.default_language(), |language| language.code);
            let requested = self
                .engine
                .voices()
                .iter()
                .find(|preset| preset.id == voice.voice)
                .map_or(self.engine.default_voice(), |preset| preset.id);
            self.voice = voice_catalog::voice_for_language(self.engine, requested, self.language);
            self.selected_clone = (self.engine == Engine::Turbo
                && self
                    .custom_voices
                    .iter()
                    .any(|custom| custom.id == voice.voice))
            .then(|| voice.voice.clone());
            self.speed = if self.engine.supports_speed() {
                voice.speed.clamp(75, 150)
            } else {
                100
            };
            self.voice_filter = voice_catalog::VoiceFilter::All;
            self.voice_query
                .update(cx, |query, cx| query.set_value("", window, cx));
        }
        self.dub.editor = Some(project);
        self.dub.show_cues = true;
        self.ai.begin_editor(window, cx);
        self.message = None;
        let title = if id.is_some() {
            self.tr("Sửa video", "Edit video")
        } else {
            self.tr("Thêm video", "Add video")
        };
        let studio = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, app| {
            let Some(studio) = studio.upgrade() else {
                return dialog;
            };
            studio.update(app, |state, cx| {
                let wide = window.viewport_size().width >= px(900.);
                dialog
                    .title(title)
                    .width(px(900.))
                    .centered()
                    .overlay_closable(false)
                    .on_close(cx.listener(|state, _, _, cx| {
                        state.dismiss_dub_editor();
                        cx.notify();
                    }))
                    .child(
                        v_flex()
                            .gap_4()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(state.tr("Tên video", "Video title")),
                            )
                            .child(Input::new(&state.dub.title).disabled(state.busy))
                            .child(state.subtitle_editor_controls(wide, cx))
                            .children(state.message.clone().map(|message| {
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(message)
                            })),
                    )
                    .footer(state.dub_editor_footer(cx))
            })
        });
        cx.notify();
    }

    fn dub_editor_footer(&self, cx: &mut Context<Self>) -> DialogFooter {
        DialogFooter::new()
            .child(
                Button::new("cancel-dub-project")
                    .outline()
                    .label(self.tr("Đóng", "Close"))
                    .on_click(cx.listener(|s, _, window, cx| {
                        s.dismiss_dub_editor();
                        s.message = None;
                        window.close_dialog(cx);
                        cx.notify();
                    })),
            )
            .child(
                Button::new("save-dub-project")
                    .primary()
                    .label(self.tr("Lưu", "Save"))
                    .disabled(self.busy || self.dub_choosing)
                    .on_click(cx.listener(|s, _, window, cx| {
                        if s.save_dub_project(cx).is_some() {
                            s.dismiss_dub_editor();
                            s.message = None;
                            window.close_dialog(cx);
                            cx.notify();
                        }
                    })),
            )
    }

    pub(super) fn save_dub_project(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let mut project = self.dub.editor.clone()?;
        project.title = self.dub.title.read(cx).value().trim().to_owned();
        let subtitles = self.subtitle_text.read(cx).value().to_string();
        if project.subtitles != subtitles {
            project.subtitles = subtitles;
            project.take_id = None;
            project.export = None;
            project.reviewed = false;
        }
        project.voice = Some(VoiceSettings {
            engine: self.engine,
            voice: self.current_voice().to_owned(),
            language: self.language.into(),
            speed: self.speed,
        });
        let id = project.id.clone();
        match self.persist_dub_project(project) {
            Ok(()) => Some(id),
            Err(error) => {
                self.message = Some(format!("{error:#}"));
                cx.notify();
                None
            }
        }
    }

    pub(super) fn dismiss_dub_editor(&mut self) {
        self.dub.editor = None;
        self.ai.reset_editor();
        self.inline_voice_page = None;
        self.audition.stop();
    }

    pub(super) fn persist_dub_project(&mut self, project: Project) -> Result<()> {
        let store = self.store.as_ref().context("No project storage")?;
        project.save(store.root())?;
        if let Some(editor) = self
            .dub
            .editor
            .as_mut()
            .filter(|editor| editor.id == project.id)
        {
            *editor = project.clone();
        }
        self.dub.add_or_replace(project);
        Ok(())
    }

    pub(super) fn apply_youtube_import(
        &mut self,
        project_id: &str,
        url: &str,
        imported: youtube_import::Imported,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool> {
        let mut project = self
            .dub
            .project(project_id)
            .cloned()
            .context("Dubbing project not found")?;
        project.youtube_url = Some(url.to_owned());
        project.video = Some(imported.video);
        project.export = None;
        if project.title.trim().is_empty() {
            project.title = imported.title;
        }
        let mut captions_imported = false;
        if project.subtitles.trim().is_empty()
            && let Some(captions) = imported.captions
        {
            project.subtitles = captions;
            project.take_id = None;
            project.reviewed = false;
            captions_imported = true;
        }
        self.persist_dub_project(project.clone())?;
        if self
            .dub
            .editor
            .as_ref()
            .is_some_and(|draft| draft.id == project_id)
        {
            self.dub
                .title
                .update(cx, |field, cx| field.set_value(&project.title, window, cx));
            self.dub
                .youtube
                .update(cx, |field, cx| field.set_value(url, window, cx));
            if captions_imported {
                self.subtitle_text.update(cx, |field, cx| {
                    field.set_value(&project.subtitles, window, cx)
                });
                self.dub.show_cues = true;
            }
        }
        Ok(captions_imported)
    }

    pub(super) fn finish_dub_project(
        &mut self,
        id: &str,
        take_id: Option<String>,
        export: Option<PathBuf>,
    ) -> Result<()> {
        let mut project = self
            .dub
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
            .context("Dubbing project not found")?;
        if let Some(take_id) = take_id {
            project.take_id = Some(take_id);
        }
        project.export = export;
        self.persist_dub_project(project)
    }

    fn dub_take(&self, project: &Project) -> Option<&Take> {
        let id = project.take_id.as_ref()?;
        self.takes
            .iter()
            .find(|take| &take.id == id && take.has_subtitles)
    }

    pub(super) fn current_dub_take(&self, cx: &App) -> Option<&Take> {
        let project = self.dub.editor.as_ref()?;
        (self.subtitle_text.read(cx).value().as_ref() == project.subtitles)
            .then(|| self.dub_take(project))
            .flatten()
    }
}

#[cfg(all(test, feature = "ui-smoke"))]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    #[ignore = "run with an isolated VIE_DESKTOP_DATA_DIR"]
    fn gallery_filters_projects_and_saves_modal_edits() -> Result<()> {
        let store = TakeStore::open()?;
        assert!(std::env::var_os("VIE_DESKTOP_DATA_DIR").is_some());
        assert!(Project::load(store.root())?.is_empty());
        let mut short = Project::new();
        short.title = "Station interview".into();
        short.subtitles = "Airport shuttle".into();
        short.video = Some(crate::dubbing_projects::Video {
            thumbnail: None,
            path: store.root().join("station.mp4"),
            duration: Some(Duration::from_secs(42)),
        });
        short.save(store.root())?;
        let mut exported = Project::new();
        exported.title = "Long documentary".into();
        exported.video = Some(crate::dubbing_projects::Video {
            thumbnail: None,
            path: store.root().join("documentary.mov"),
            duration: Some(Duration::from_secs(120)),
        });
        let output = store.root().join("documentary-dubbed.mp4");
        std::fs::write(&output, b"export fixture")?;
        exported.export = Some(output);
        exported.save(store.root())?;
        let short_button = SharedString::from(format!("edit-dub-project-{}", short.id));
        let exported_button = SharedString::from(format!("edit-dub-project-{}", exported.id));

        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            Some("Dubbing library test"),
            gpui_kit::platform::current_platform(true).text_system(),
        );
        let (handle, studio) = app.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(1240.), px(920.)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut studio = Studio::new(window, cx);
                        studio.page = Page::Subtitles;
                        studio
                    })
                },
            )
            .unwrap()
        });
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(exported_button.clone()).is_some());
            assert!(window.try_find(short_button.clone()).is_some());
            window.click("dub-list", cx);
            assert!(!studio.read(cx).dub.grid);
            let query = studio.read(cx).dub.query.clone();
            query.update(cx, |input, cx| input.set_value("AIRPORT", window, cx));
            window.render_frame(cx);
            assert!(window.try_find(short_button.clone()).is_some());
            assert!(window.try_find(exported_button.clone()).is_none());
            query.update(cx, |input, cx| input.set_value("", window, cx));
            window.render_frame(cx);
            window.click("dub-length-filter", cx);
        })
        .unwrap();
        app.simulate_keystrokes(handle, "down down enter");
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(studio.read(cx).dub.length == Some(Length::Short));
            assert!(window.try_find(short_button.clone()).is_some());
            assert!(window.try_find(exported_button.clone()).is_none());
            window.click("dub-length-filter", cx);
        })
        .unwrap();
        app.simulate_keystrokes(handle, "down enter");
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(studio.read(cx).dub.length.is_none());
            window.click("dub-status-filter", cx);
        })
        .unwrap();
        app.simulate_keystrokes(handle, "down down down down down enter");
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(studio.read(cx).dub.status == Some(Status::Exported));
            assert!(window.try_find(short_button.clone()).is_none());
            assert!(window.try_find(exported_button.clone()).is_some());
            window.click("add-dub-project", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            let title = studio.read(cx).dub.title.clone();
            title.update(cx, |input, cx| input.set_value("Fresh project", window, cx));
            window.click("save-dub-project", cx);
            assert!(!window.has_active_dialog(cx));
            window.click(exported_button.clone(), cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert_eq!(
                studio.read(cx).dub.title.read(cx).value().to_string(),
                "Long documentary"
            );
            title.update(cx, |input, cx| {
                input.set_value("Updated documentary", window, cx)
            });
            window.click("save-dub-project", cx);
        })
        .unwrap();
        let projects = Project::load(store.root())?;
        assert!(
            projects
                .iter()
                .any(|project| project.title == "Fresh project")
        );
        assert!(
            projects
                .iter()
                .any(|project| project.id == exported.id && project.title == "Updated documentary")
        );
        Ok(())
    }
}
