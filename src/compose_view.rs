use super::*;
use gpui_kit::component::input::Input;
use std::path::Path;

pub(super) struct Editor {
    project: compose::Project,
    index: usize,
    title: Entity<InputState>,
    narration: Entity<TextareaState>,
    choosing: bool,
    saving: bool,
    transferring_project: bool,
    _subscriptions: Vec<Subscription>,
}

impl Editor {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Studio>, root: Option<&Path>) -> Self {
        let project = root
            .and_then(|root| compose::read_draft(root).ok())
            .unwrap_or_default();
        let title =
            cx.new(|cx| InputState::new(window, cx).placeholder("Tiêu đề cảnh / Scene title"));
        let narration = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(5)
                .placeholder("Lời dẫn tùy chọn / Optional narration")
        });
        let subscriptions = vec![
            cx.subscribe_in(&title, window, |_, _, _: &InputEvent, _, cx| cx.notify()),
            cx.subscribe_in(&narration, window, |_, _, _: &InputEvent, _, cx| {
                cx.notify()
            }),
        ];
        let editor = Self {
            project,
            index: 0,
            title,
            narration,
            choosing: false,
            saving: false,
            transferring_project: false,
            _subscriptions: subscriptions,
        };
        editor.load(window, cx);
        editor
    }

    fn current(&self) -> &compose::Scene {
        &self.project.scenes[self.index]
    }

    fn snapshot(&self, cx: &App) -> compose::Project {
        let mut project = self.project.clone();
        let scene = &mut project.scenes[self.index];
        scene.title = self.title.read(cx).value().to_string();
        scene.narration = self.narration.read(cx).value().to_string();
        project
    }

    fn load(&self, window: &mut Window, cx: &mut App) {
        self.title.update(cx, |s, cx| {
            s.set_value(self.current().title.clone(), window, cx)
        });
        self.narration.update(cx, |s, cx| {
            s.set_value(self.current().narration.clone(), window, cx)
        });
    }

    fn step(&mut self, by: isize, reorder: bool, window: &mut Window, cx: &mut App) {
        let next = self
            .index
            .saturating_add_signed(by)
            .min(self.project.scenes.len() - 1);
        if next != self.index {
            self.project = self.snapshot(cx);
            if reorder {
                self.project.scenes.swap(next, self.index);
            }
            self.index = next;
            self.load(window, cx);
        }
    }
}

impl Studio {
    pub(super) fn compose_page(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let e = &self.compose;
        let count = e.project.scenes.len();
        let muted = cx.theme().muted_foreground;
        let preview = e
            .current()
            .image
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.tr("Nền đen", "Dark title card").into());
        let has_content = !e.title.read(cx).value().trim().is_empty()
            || !e.narration.read(cx).value().trim().is_empty()
            || e.project.scenes.iter().enumerate().any(|(index, scene)| {
                scene.image.is_some()
                    || (index != e.index
                        && (!scene.title.trim().is_empty() || !scene.narration.trim().is_empty()))
            });
        let ready = !self.busy && !e.choosing && self.worker.is_some() && has_content;
        let editor = v_flex().gap_3()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Ghép cảnh, ảnh và lời dẫn tại máy. Dùng giọng đã chọn trong Phòng thu. Cần FFmpeg.",
                "Build a video from scenes, stills, and optional narration. Uses your Studio voice locally. Requires FFmpeg.",
            )))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("compose-format").outline()
                    .label(if e.project.portrait { self.tr("Dọc 9:16", "Portrait 9:16") } else { self.tr("Ngang 16:9", "Landscape 16:9") })
                    .on_click(cx.listener(|s, _, _, cx| { s.compose.project.portrait ^= true; cx.notify(); })))
                .child(Button::new("compose-save").outline().label(self.tr("Lưu bản nháp", "Save local draft"))
                    .disabled(e.saving || self.store.is_none()).on_click(cx.listener(|s, _, _, cx| s.compose_save(cx))))
                .child(Button::new("compose-open-project").outline().label(self.tr("Mở dự án JSON…", "Open JSON project…"))
                    .disabled(e.choosing || e.transferring_project)
                    .on_click(cx.listener(|s, _, window, cx| s.open_compose_project(window, cx))))
                .child(Button::new("compose-export-project").outline().label(self.tr("Xuất dự án văn bản…", "Export text project…"))
                    .disabled(e.transferring_project)
                    .on_click(cx.listener(|s, _, _, cx| s.export_compose_project(cx)))))
            .child(div().text_sm().text_color(muted).child(self.tr(
                "JSON giữ tiêu đề và lời dẫn. Hãy chọn lại ảnh sau khi mở dự án.",
                "JSON carries scene titles and narration. Reattach stills after opening a project.",
            )))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("compose-prev").outline().label("‹").disabled(e.index == 0 || e.choosing)
                    .on_click(cx.listener(|s, _, window, cx| { s.compose.step(-1, false, window, cx); cx.notify(); })))
                .child(div().text_sm().child(format!("{} {} / {count}", self.tr("Cảnh", "Scene"), e.index + 1)))
                .child(Button::new("compose-next").outline().label("›").disabled(e.index + 1 >= count || e.choosing)
                    .on_click(cx.listener(|s, _, window, cx| { s.compose.step(1, false, window, cx); cx.notify(); })))
                .child(Button::new("compose-earlier").outline().label(self.tr("Đưa lên", "Move earlier")).disabled(e.index == 0 || e.choosing)
                    .on_click(cx.listener(|s, _, window, cx| { s.compose.step(-1, true, window, cx); cx.notify(); })))
                .child(Button::new("compose-later").outline().label(self.tr("Đưa xuống", "Move later")).disabled(e.index + 1 >= count || e.choosing)
                    .on_click(cx.listener(|s, _, window, cx| { s.compose.step(1, true, window, cx); cx.notify(); })))
                .child(Button::new("compose-add").outline().label(self.tr("Thêm cảnh", "Add scene")).disabled(count >= compose::MAX_SCENES || e.choosing)
                    .on_click(cx.listener(|s, _, window, cx| {
                        if s.compose.project.scenes.len() < compose::MAX_SCENES {
                            s.compose.project = s.compose.snapshot(cx);
                            s.compose.index += 1;
                            s.compose.project.scenes.insert(s.compose.index, compose::Scene::default());
                            s.compose.load(window, cx);
                            cx.notify();
                        }
                    })))
                .child(Button::new("compose-remove").outline().label(self.tr("Xóa cảnh", "Remove scene")).disabled(count <= 1 || e.choosing)
                    .on_click(cx.listener(|s, _, window, cx| s.compose_remove(window, cx)))))
            .child(Input::new(&e.title))
            .child(Textarea::new(&e.narration).h(px(120.)))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("compose-image").outline().label(self.tr("Chọn ảnh…", "Choose image…"))
                    .disabled(e.choosing).on_click(cx.listener(|s, _, _, cx| s.compose_image(cx))))
                .child(Button::new("compose-clear").ghost().label(self.tr("Bỏ ảnh", "Clear image"))
                    .disabled(e.current().image.is_none() || e.choosing)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.compose.project.scenes[s.compose.index].image = None;
                        cx.notify();
                    })))
                .child(div().text_sm().text_color(muted).child(preview.chars().take(96).collect::<String>())))
            ;
        let scene_title = e.title.read(cx).value();
        let mut output = v_flex()
            .gap_3()
            .child(
                v_flex()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .p_4()
                    .min_h(px(137.))
                    .rounded_lg()
                    .bg(rgb(0x161616))
                    .text_color(rgb(0xf5f5f5))
                    .child(div().text_base().font_semibold().child(
                        if scene_title.trim().is_empty() {
                            self.tr("Tiêu đề cảnh", "Scene title").into()
                        } else {
                            scene_title
                        },
                    ))
                    .children(e.current().image.clone().map(|path| {
                        img(path)
                            .w_full()
                            .h(px(145.))
                            .object_fit(ObjectFit::Contain)
                    }))
                    .child(div().text_xs().child(preview)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("compose-export")
                            .primary()
                            .label(self.tr("Xuất MP4…", "Export MP4…"))
                            .disabled(!ready)
                            .on_click(cx.listener(|s, _, _, cx| {
                                let video = compose::Video::Compose(s.compose.snapshot(cx));
                                s.start_slide_video(video, Page::Compose, cx);
                            })),
                    )
                    .child(self.cancel_slide_video_button(Page::Compose, cx)),
            );
        if let Some(progress) = self.slide_video_status(Page::Compose) {
            output = output.child(progress);
        }
        workspace::split(
            wide,
            7.,
            workspace::panel(
                "compose-scenes-panel",
                self.tr("Cảnh & lời dẫn", "Scenes and narration"),
                editor,
                cx,
            ),
            workspace::panel(
                "compose-output-panel",
                self.tr("Xem trước & xuất", "Preview and export"),
                output,
                cx,
            ),
        )
    }

    fn compose_save(&mut self, cx: &mut Context<Self>) {
        let Some(store) = &self.store else { return };
        let root = store.root().to_owned();
        let project = self.compose.snapshot(cx);
        self.compose.saving = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { compose::save_draft(&root, &project) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.compose.saving = false;
                s.message = Some(match result {
                    Ok(()) => s.tr("Đã lưu bản nháp video.", "Video draft saved.").into(),
                    Err(error) => format!("{error:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn set_compose_project(
        &mut self,
        project: compose::Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compose.project = project;
        self.compose.index = 0;
        self.compose.load(window, cx);
        self.page = Page::Compose;
        self.message = Some(
            self.tr(
                "Đã mở dự án. Ảnh và thiết lập giọng không được nhập.",
                "Project opened. Images and voice settings were not imported.",
            )
            .into(),
        );
        cx.notify();
    }

    fn open_compose_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compose.choosing || self.compose.transferring_project {
            return;
        }
        let original = self.compose.snapshot(cx);
        let confirm = window.prompt(
            PromptLevel::Info,
            self.tr(
                "Mở dự án thay nội dung hiện tại?",
                "Open another Compose project?",
            ),
            Some(self.tr(
                "Bản nháp đã lưu không thay đổi. Chỉ nhập văn bản và khung hình.",
                "Your saved local draft is unchanged. Imports carry text and aspect ratio only.",
            )),
            &[self.tr("Hủy", "Cancel"), self.tr("Mở JSON", "Open JSON")],
            cx,
        );
        self.compose.transferring_project = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                if confirm.await != Ok(1) {
                    return Ok::<_, anyhow::Error>(None);
                }
                let picker = this.update_in(cx, |_, _, cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("Open Compose JSON".into()),
                    })
                })?;
                let Some(path) = picker.await??.and_then(|paths| paths.into_iter().next()) else {
                    return Ok(None);
                };
                Ok(Some(
                    cx.background_executor()
                        .spawn(async move { compose_project::open(&path) })
                        .await?,
                ))
            }
            .await;
            let _ = this.update_in(cx, |s, window, cx| {
                s.compose.transferring_project = false;
                match result {
                    Ok(Some(project))
                        if !s.compose.choosing
                            && s.compose.snapshot(cx) == original
                            && s.page == Page::Compose =>
                    {
                        s.set_compose_project(project, window, cx)
                    }
                    Ok(Some(_)) => {
                        s.message = Some(
                            s.tr(
                                "Bản nháp đã thay đổi; không thay thế.",
                                "Compose changed while opening; the draft was not replaced.",
                            )
                            .into(),
                        )
                    }
                    Ok(None) => {}
                    Err(error) => s.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_compose_project(&mut self, cx: &mut Context<Self>) {
        if self.compose.transferring_project {
            return;
        }
        let project = self.compose.snapshot(cx);
        let directory = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let picker = cx.prompt_for_new_path(&directory, Some("vie-compose.json"));
        self.compose.transferring_project = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok::<_, anyhow::Error>(false);
                };
                let path = if path.extension().is_none() {
                    path.with_extension("json")
                } else {
                    path
                };
                cx.background_executor()
                    .spawn(async move { compose_project::export(&path, &project) })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.compose.transferring_project = false;
                match result {
                    Ok(true) => {
                        s.message = Some(
                            s.tr("Đã xuất dự án văn bản.", "Text project exported.")
                                .into(),
                        )
                    }
                    Ok(false) => {}
                    Err(error) => s.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn compose_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let original = self.compose.snapshot(cx);
        let index = self.compose.index;
        if original.scenes.len() <= 1 {
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            self.tr("Xóa cảnh này?", "Remove this scene?"),
            None,
            &[self.tr("Hủy", "Cancel"), self.tr("Xóa", "Remove")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(1) {
                return;
            }
            let _ = this.update_in(cx, |s, window, cx| {
                if s.compose.index == index
                    && s.compose.snapshot(cx) == original
                    && !s.compose.choosing
                {
                    s.compose.project = original;
                    s.compose.project.scenes.remove(index);
                    s.compose.index = index.min(s.compose.project.scenes.len() - 1);
                    s.compose.load(window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn compose_image(&mut self, cx: &mut Context<Self>) {
        let index = self.compose.index;
        self.compose.choosing = true;
        cx.notify();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a JPG, PNG or WebP image".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await??.and_then(|paths| paths.into_iter().next()) else {
                    return Ok::<_, anyhow::Error>(None);
                };
                cx.background_executor()
                    .spawn(async move {
                        compose::image_kind(&path)?;
                        Ok(Some(path))
                    })
                    .await
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.compose.choosing = false;
                match result {
                    Ok(Some(path)) => s.compose.project.scenes[index].image = Some(path),
                    Ok(None) => {}
                    Err(error) => s.message = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn slide_video_status(&self, page: Page) -> Option<Div> {
        let (owner, p, total) = self.slide_video.as_ref()?;
        (*owner == page).then(|| {
            div().text_sm().child(format!(
                "{}: {} / {total}",
                self.tr("Đã dựng", "Rendered"),
                p.complete.load(Ordering::Relaxed)
            ))
        })
    }

    pub(super) fn cancel_slide_video_button(&self, page: Page, cx: &mut Context<Self>) -> Button {
        Button::new("slide-video-cancel")
            .outline()
            .label(self.tr("Dừng xuất MP4", "Cancel MP4 export"))
            .disabled(
                self.slide_video.as_ref().is_none_or(|(owner, p, _)| {
                    *owner != page || p.cancelled.load(Ordering::Relaxed)
                }),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some((owner, p, _)) = &s.slide_video
                    && *owner == page
                {
                    p.cancelled.store(true, Ordering::Relaxed);
                }
                cx.notify();
            }))
    }

    pub(super) fn start_slide_video(
        &mut self,
        video: compose::Video,
        page: Page,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(worker) = self.worker.clone() else {
            return;
        };
        let request = Request {
            engine: self.engine,
            voice: self.current_voice().to_owned(),
            language: Some(self.language.into()),
            speed: self.speed as f32 / 100.,
            text: String::new(),
        };
        let total = video.len();
        let folder = dirs::video_dir()
            .or_else(dirs::download_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let picker = cx.prompt_for_new_path(
            &folder,
            Some(if page == Page::Lecture {
                "vie-lecture.mp4"
            } else {
                "vie-video.mp4"
            }),
        );
        let progress = Arc::new(compose::Progress::default());
        let expected = progress.clone();
        self.slide_video = Some((page, expected.clone(), total));
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok::<_, anyhow::Error>(None);
                };
                let path = if path.extension().is_none() {
                    path.with_extension("mp4")
                } else {
                    path
                };
                progress.check()?;
                worker
                    .slide_video(video, request, path.clone(), progress)?
                    .await
                    .map_err(|_| anyhow!("The synthesis worker stopped"))??;
                Ok(Some(path))
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                s.slide_video = None;
                s.message = match result {
                    Ok(Some(path)) => Some(format!(
                        "{}: {}",
                        s.tr("Đã xuất video", "Video exported"),
                        path.display()
                    )),
                    Ok(None) => None,
                    Err(error) => Some(format!("{error:#}")),
                };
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
                    .update(cx, |s, cx| {
                        let running = s
                            .slide_video
                            .as_ref()
                            .is_some_and(|(_, p, _)| Arc::ptr_eq(p, &expected));
                        if running {
                            cx.notify();
                        }
                        running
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
