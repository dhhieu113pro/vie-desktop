use super::*;
use gpui_kit::component::input::Input;

pub(super) struct Editor {
    project: lecture::Project,
    page: usize,
    step: usize,
    title: Entity<InputState>,
    lecturer: Entity<InputState>,
    slide_title: Entity<InputState>,
    bullets: Entity<TextareaState>,
    narration: Entity<TextareaState>,
    working: bool,
    progress: Option<(Arc<dialogue::Progress>, usize)>,
    _subscriptions: Vec<Subscription>,
}

impl Editor {
    pub(super) fn new(
        window: &mut Window,
        cx: &mut Context<Studio>,
        root: Option<&std::path::Path>,
    ) -> Self {
        let project = root
            .and_then(|root| lecture::read(&lecture::draft_path(root)).ok())
            .unwrap_or_default();
        let title =
            cx.new(|cx| InputState::new(window, cx).placeholder("Lecture title / Tên bài giảng"));
        let lecturer =
            cx.new(|cx| InputState::new(window, cx).placeholder("Lecturer / Giảng viên"));
        let slide_title =
            cx.new(|cx| InputState::new(window, cx).placeholder("Slide title / Tiêu đề slide"));
        let bullets = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("One bullet per line / Mỗi ý một dòng")
        });
        let narration = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(4)
                .placeholder("Speaker notes / Lời dẫn")
        });
        let mut subscriptions = [&title, &lecturer, &slide_title]
            .into_iter()
            .map(|x| cx.subscribe_in(x, window, |_, _, _: &InputEvent, _, cx| cx.notify()))
            .collect::<Vec<_>>();
        subscriptions.extend(
            [&bullets, &narration]
                .into_iter()
                .map(|x| cx.subscribe_in(x, window, |_, _, _: &InputEvent, _, cx| cx.notify())),
        );
        let mut editor = Self {
            project,
            page: 0,
            step: 0,
            title,
            lecturer,
            slide_title,
            bullets,
            narration,
            working: false,
            progress: None,
            _subscriptions: subscriptions,
        };
        editor.load_fields(window, cx);
        editor
    }

    fn current_slide(&self, cx: &App) -> lecture::Slide {
        lecture::Slide {
            title: self.slide_title.read(cx).value().to_string(),
            bullets: self
                .bullets
                .read(cx)
                .value()
                .lines()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .collect(),
            narration: self.narration.read(cx).value().to_string(),
        }
    }

    fn snapshot(&self, cx: &App) -> lecture::Project {
        let mut p = self.project.clone();
        p.title = self.title.read(cx).value().to_string();
        p.lecturer = self.lecturer.read(cx).value().to_string();
        p.slides[self.page] = self.current_slide(cx);
        p
    }

    fn load_slide(&self, window: &mut Window, cx: &mut App) {
        let slide = &self.project.slides[self.page];
        self.slide_title.update(cx, |state, cx| {
            state.set_value(slide.title.clone(), window, cx)
        });
        self.bullets.update(cx, |state, cx| {
            state.set_value(slide.bullets.join("\n"), window, cx)
        });
        self.narration.update(cx, |state, cx| {
            state.set_value(slide.narration.clone(), window, cx)
        });
    }

    fn load_fields(&mut self, window: &mut Window, cx: &mut App) {
        self.title.update(cx, |state, cx| {
            state.set_value(self.project.title.clone(), window, cx)
        });
        self.lecturer.update(cx, |state, cx| {
            state.set_value(self.project.lecturer.clone(), window, cx)
        });
        self.load_slide(window, cx);
    }

    fn replace(&mut self, project: lecture::Project, window: &mut Window, cx: &mut App) {
        self.project = project;
        self.page = 0;
        self.load_fields(window, cx);
    }

    fn navigate(&mut self, offset: isize, window: &mut Window, cx: &mut App) {
        let page = self
            .page
            .saturating_add_signed(offset)
            .min(self.project.slides.len() - 1);
        if page != self.page {
            self.project = self.snapshot(cx);
            self.page = page;
            self.load_slide(window, cx);
        }
    }

    fn insert(&mut self, window: &mut Window, cx: &mut App) {
        if self.project.slides.len() >= lecture::MAX_SLIDES {
            return;
        }
        self.project = self.snapshot(cx);
        self.page += 1;
        self.project
            .slides
            .insert(self.page, lecture::Slide::default());
        self.load_slide(window, cx);
    }
}

#[derive(Clone, Copy)]
enum Export {
    Project,
    Html,
}

impl Studio {
    pub(super) fn lecture_page(
        &mut self,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let editor = &self.lecture;
        let current = editor.current_slide(cx);
        let can_render = !self.busy
            && !editor.working
            && self.worker.is_some()
            && !editor.snapshot(cx).narrations().is_empty();
        let count = editor.project.slides.len();
        let mut preview =
            v_flex()
                .gap_3()
                .p_4()
                .border_1()
                .border_color(border)
                .rounded_lg()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(self.tr("XEM TRƯỚC", "SLIDE PREVIEW")),
                )
                .child(div().text_2xl().font_semibold().child(
                    if current.title.trim().is_empty() {
                        self.tr("(Chưa có tiêu đề)", "(Untitled slide)").into()
                    } else {
                        current.title
                    },
                ));
        for bullet in current.bullets.iter().take(20) {
            preview = preview.child(div().text_sm().child(format!(
                "• {}",
                bullet.chars().take(300).collect::<String>()
            )));
        }
        let sources = v_flex().gap_3()
            .child(div().text_sm().text_color(muted).child(self.tr(
                "Soạn slide và lời dẫn trên máy. Dùng bộ máy và giọng đã chọn trong Phòng thu.",
                "Edit slides and narration locally. Narration uses the engine and voice selected in Studio.",
            )))
            .child(h_flex().gap_2().flex_wrap()
                .child(Button::new("lecture-save").outline().label(self.tr("Lưu bản nháp", "Save local draft"))
                    .disabled(editor.working || self.store.is_none())
                    .on_click(cx.listener(|state, _, _, cx| state.lecture_save(cx))))
                .child(Button::new("lecture-open").outline().label(self.tr("Mở dự án…", "Open project…"))
                    .disabled(editor.working)
                    .on_click(cx.listener(|state, _, window, cx| state.lecture_open(window, cx))))
                .child(Button::new("lecture-outline").outline().label(self.tr("Dùng tài liệu làm dàn ý", "Outline from open document"))
                    .disabled(editor.working || self.document.is_none())
                    .on_click(cx.listener(|state, _, window, cx| state.lecture_outline(window, cx)))))
            .child(h_flex().gap_3().child(div().flex_1().child(Input::new(&editor.title)))
                .child(div().flex_1().child(Input::new(&editor.lecturer))))
            .child(Button::new("lecture-open-outline").primary().label(self.tr("Soạn dàn ý", "Edit outline"))
                .on_click(cx.listener(|state, _, _, cx| { state.lecture.step = 3; cx.notify(); })));
        let outline =
            v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("lecture-prev")
                                .outline()
                                .label("‹")
                                .disabled(editor.page == 0)
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.lecture.navigate(-1, window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_sm()
                                .child(format!("Slide {} / {count}", editor.page + 1)),
                        )
                        .child(
                            Button::new("lecture-next")
                                .outline()
                                .label("›")
                                .disabled(editor.page + 1 >= count)
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.lecture.navigate(1, window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("lecture-add")
                                .outline()
                                .label(self.tr("Thêm slide", "Add slide"))
                                .disabled(count >= lecture::MAX_SLIDES)
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.lecture.insert(window, cx);
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("lecture-remove")
                                .outline()
                                .label(self.tr("Xóa slide", "Remove slide"))
                                .disabled(count <= 1)
                                .on_click(cx.listener(|state, _, window, cx| {
                                    state.lecture_remove(window, cx)
                                })),
                        ),
                )
                .child(Input::new(&editor.slide_title))
                .child(Textarea::new(&editor.bullets).h(px(84.)))
                .child(Textarea::new(&editor.narration).h(px(96.)));
        let mut narration = v_flex()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(format!(
                "{} · {}%",
                self.engine.label(),
                self.speed
            )))
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(
                        Button::new("lecture-render")
                            .primary()
                            .label(self.tr("Tạo lời dẫn WAV", "Generate narration WAV"))
                            .disabled(!can_render)
                            .on_click(cx.listener(|state, _, _, cx| state.lecture_render(cx))),
                    )
                    .child(
                        Button::new("lecture-stop")
                            .outline()
                            .label(self.tr("Dừng sau slide này", "Stop after this slide"))
                            .disabled(
                                editor
                                    .progress
                                    .as_ref()
                                    .is_none_or(|(p, _)| p.cancelled.load(Ordering::Relaxed)),
                            )
                            .on_click(cx.listener(|state, _, _, cx| {
                                if let Some((p, _)) = &state.lecture.progress {
                                    p.cancelled.store(true, Ordering::Relaxed);
                                }
                                cx.notify();
                            })),
                    ),
            );
        let mut export = v_flex().gap_3().child(h_flex().gap_2().flex_wrap()
                .child(Button::new("lecture-export").outline().label(self.tr("Xuất dự án…", "Export project…"))
                    .on_click(cx.listener(|state, _, _, cx| state.lecture_export(Export::Project, cx))))
                .child(Button::new("lecture-html").outline().label(self.tr("Xuất HTML…", "Export slides as HTML…"))
                    .on_click(cx.listener(|state, _, _, cx| state.lecture_export(Export::Html, cx))))
                .child(Button::new("lecture-mp4").outline().label(self.tr("Xuất video MP4…", "Export lecture MP4…"))
                    .disabled(!can_render)
                    .on_click(cx.listener(|s, _, _, cx| {
                        let project = s.lecture.snapshot(cx);
                        s.start_slide_video(compose::Video::Lecture(project), Page::Lecture, cx);
                    })))
                .child(self.cancel_slide_video_button(Page::Lecture, cx)))
            .child(div().text_sm().text_color(muted).child(self.tr(
                "MP4 gồm tiêu đề, các ý chính và lời dẫn từ Vie. Cần FFmpeg; chia slide dài để dễ đọc.",
                "MP4 includes visible titles and bullets with local Vie narration. Requires FFmpeg; split crowded slides."
            )));
        if let Some((p, total)) = &editor.progress {
            narration = narration.child(div().text_sm().child(format!(
                "{}: {} / {total}",
                self.tr("Đã tạo", "Rendered"),
                p.complete.load(Ordering::Relaxed)
            )));
        }
        if let Some(progress) = self.slide_video_status(Page::Lecture) {
            export = export.child(progress);
        }
        let labels = [
            self.tr("Nguồn", "Source"),
            self.tr("Giọng đọc", "Voice"),
            self.tr("Xuất", "Export"),
            self.tr("Dàn ý", "Outline"),
        ];
        let mut steps = h_flex().gap_2().flex_wrap();
        for (step, label) in labels.into_iter().enumerate() {
            let button = Button::new(("lecture-step", step))
                .label(format!("{}. {label}", step + 1))
                .on_click(cx.listener(move |state, _, _, cx| {
                    state.lecture.step = step;
                    cx.notify();
                }));
            steps = steps.child(if step == editor.step {
                button.primary()
            } else {
                button.outline()
            });
        }
        let body = match editor.step {
            0 => workspace::panel("lecture-sources", labels[0], sources, cx),
            1 => workspace::panel("lecture-voice", labels[1], narration, cx),
            2 => workspace::panel("lecture-export-panel", labels[2], export, cx),
            _ => workspace::split(
                wide,
                7.,
                workspace::panel("lecture-outline-panel", labels[3], outline, cx),
                workspace::panel(
                    "lecture-slide-preview",
                    self.tr("Xem trước slide", "Slide preview"),
                    preview,
                    cx,
                ),
            ),
        };
        v_flex()
            .gap_4()
            .child(
                div()
                    .text_2xl()
                    .font_semibold()
                    .child(self.tr("Bài giảng", "Lecture Studio")),
            )
            .child(steps)
            .child(body)
    }

    fn lecture_save(&mut self, cx: &mut Context<Self>) {
        let Some(store) = &self.store else {
            return;
        };
        if self.lecture.working {
            return;
        }
        let path = lecture::draft_path(store.root());
        let project = self.lecture.snapshot(cx);
        self.lecture.working = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { lecture::write_project(&path, &project) })
                .await;
            let _ = this.update(cx, |state, cx| {
                state.lecture.working = false;
                state.message = Some(match result {
                    Ok(()) => state.tr("Đã lưu bản nháp.", "Draft saved.").into(),
                    Err(error) => format!("{error:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn lecture_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lecture.working {
            return;
        }
        let original = self.lecture.snapshot(cx);
        let confirm = window.prompt(
            PromptLevel::Info,
            self.tr(
                "Mở dự án thay bản nháp đang hiển thị?",
                "Open a project in place of the current draft?",
            ),
            Some(self.tr(
                "Lưu bản nháp trước nếu cần.",
                "Save your local draft first if you want to keep it.",
            )),
            &[self.tr("Hủy", "Cancel"), self.tr("Mở", "Open")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if confirm.await != Ok(1) {
                return;
            }
            let picker = this
                .update_in(cx, |_, _, cx| {
                    cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("Open Vie lecture project".into()),
                    })
                })
                .ok();
            let Some(picker) = picker else {
                return;
            };
            let result = async {
                let Some(path) = picker.await??.and_then(|paths| paths.into_iter().next()) else {
                    return Ok::<_, anyhow::Error>(None);
                };
                let project = cx
                    .background_executor()
                    .spawn(async move { lecture::read(&path) })
                    .await?;
                Ok(Some(project))
            }
            .await;
            let _ = this.update_in(cx, |state, window, cx| {
                match result {
                    Ok(Some(project)) if state.lecture.snapshot(cx) == original => {
                        state.lecture.replace(project, window, cx);
                        state.message = None;
                    }
                    Ok(Some(_)) => {
                        state.message = Some(
                            state
                                .tr(
                                    "Bản nháp đã thay đổi; không ghi đè.",
                                    "The draft changed; it was not replaced.",
                                )
                                .into(),
                        )
                    }
                    Ok(None) => return,
                    Err(err) => state.message = Some(format!("{err:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn lecture_outline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = &self.document else {
            return;
        };
        let project = lecture::Project::outline(&doc.name, &doc.pages);
        let original = self.lecture.snapshot(cx);
        let answer = window.prompt(
            PromptLevel::Info,
            self.tr(
                "Thay bản nháp bằng dàn ý từ tài liệu?",
                "Replace this draft with an outline from the document?",
            ),
            Some(self.tr(
                "Mỗi trang/phần có văn bản thành một slide, tối đa 60.",
                "Each nonempty page or section becomes one slide, up to 60.",
            )),
            &[
                self.tr("Hủy", "Cancel"),
                self.tr("Tạo dàn ý", "Create outline"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(1) {
                return;
            }
            let _ = this.update_in(cx, |state, window, cx| {
                if state.lecture.snapshot(cx) == original {
                    state.lecture.replace(project, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn lecture_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let original = self.lecture.snapshot(cx);
        let page = self.lecture.page;
        if original.slides.len() <= 1 {
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            self.tr("Xóa slide này?", "Remove this slide?"),
            None,
            &[self.tr("Hủy", "Cancel"), self.tr("Xóa", "Remove")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await != Ok(1) {
                return;
            }
            let _ = this.update_in(cx, |state, window, cx| {
                if state.lecture.page != page || state.lecture.snapshot(cx) != original {
                    return;
                }
                state.lecture.project = original;
                state.lecture.project.slides.remove(page);
                state.lecture.page = page.min(state.lecture.project.slides.len() - 1);
                state.lecture.load_slide(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn lecture_export(&mut self, format: Export, cx: &mut Context<Self>) {
        let project = self.lecture.snapshot(cx);
        let folder = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir);
        let (filename, extension) = match format {
            Export::Project => ("vie-lecture.json", "json"),
            Export::Html => ("vie-lecture.html", "html"),
        };
        let picker = cx.prompt_for_new_path(&folder, Some(filename));
        cx.spawn(async move |this, cx| {
            let result = async {
                let Some(path) = picker.await?? else {
                    return Ok::<_, anyhow::Error>(false);
                };
                let path = if path.extension().is_none() {
                    path.with_extension(extension)
                } else {
                    path
                };
                cx.background_executor()
                    .spawn(async move {
                        match format {
                            Export::Project => lecture::write_project(&path, &project),
                            Export::Html => lecture::write_atomic(
                                &path,
                                lecture::presentation(&project)?.as_bytes(),
                            ),
                        }
                    })
                    .await?;
                Ok(true)
            }
            .await;
            let _ = this.update(cx, |state, cx| {
                state.message = Some(match result {
                    Ok(true) => state.tr("Đã xuất bài giảng.", "Lecture exported.").into(),
                    Ok(false) => return,
                    Err(err) => format!("{err:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn lecture_render(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        let project = self.lecture.snapshot(cx);
        if let Err(error) = project.validate() {
            self.message = Some(error.to_string());
            cx.notify();
            return;
        }
        let narrations = project.narrations();
        if narrations.is_empty() {
            return;
        }
        let engine = self.engine;
        let voice = self.current_voice().to_owned();
        let language = Some(self.language.to_owned());
        let speed = self.speed as f32 / 100.;
        let request = Request {
            engine,
            voice: format!("{} · {voice}", self.tr("Bài giảng", "Lecture")),
            language: language.clone(),
            speed,
            text: narrations.join("\n\n"),
        };
        let turns = narrations
            .into_iter()
            .map(|text| Request {
                engine,
                voice: voice.clone(),
                language: language.clone(),
                speed,
                text,
            })
            .collect::<Vec<_>>();
        let count = turns.len();
        let progress = Arc::new(dialogue::Progress::default());
        let job = dialogue::Job {
            turns,
            gap_ms: 300,
            progress: progress.clone(),
        };
        let receiver = match worker.lecture(request, job) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.lecture.progress = Some((progress, count));
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = receiver
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|r| r);
            let _ = this.update(cx, |state, cx| {
                state.lecture.progress = None;
                state.busy = false;
                match result {
                    Ok(take) => {
                        state.playback = None;
                        state.selected = Some(take.clone());
                        state.takes.insert(0, take);
                        state.message =
                            Some(state.tr("Đã lưu lời dẫn.", "Narration saved.").into());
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
                        if state.lecture.progress.is_none() {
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
