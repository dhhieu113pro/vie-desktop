use super::*;
use crate::dubbing_projects::Video;
use gpui_kit::component::{input::Input, progress::Progress};

impl Studio {
    pub(super) fn video_source_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let video = self
            .dub
            .editor
            .as_ref()
            .and_then(|project| project.video.as_ref());
        let thumbnail = video
            .and_then(|video| video.thumbnail.as_ref())
            .filter(|path| path.is_file());
        let export = self
            .dub
            .editor
            .as_ref()
            .and_then(|project| project.export.as_ref())
            .filter(|path| path.is_file());
        let name = video
            .and_then(|video| video.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                self.tr("Chưa chọn video", "No source video selected")
                    .into()
            });
        v_flex()
            .gap_2()
            .child(
                v_flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .p_3()
                    .min_h(px(100.))
                    .rounded_md()
                    .bg(cx.theme().muted)
                    .when_else(
                        thumbnail.is_some(),
                        |preview| {
                            preview.children(thumbnail.map(|path| {
                                img(path.clone())
                                    .w_full()
                                    .h(px(130.))
                                    .object_fit(ObjectFit::Contain)
                            }))
                        },
                        |preview| {
                            preview.child(gpui_kit::component::Icon::new(
                                gpui_kit::assets::IconName::Video,
                            ))
                        },
                    )
                    .child(div().text_sm().text_center().child(name))
                    .children(video.and_then(|video| video.duration).map(|duration| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(read_player::player_time(duration))
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(video.map(|video| {
                        self.open_dub_video_button(
                            "open-dub-source",
                            self.tr("Phát video nguồn", "Play source"),
                            video.path.clone(),
                            cx,
                        )
                    }))
                    .children(export.map(|path| {
                        self.open_dub_video_button(
                            "open-dub-result",
                            self.tr("Phát video lồng tiếng", "Play dubbed video"),
                            path.clone(),
                            cx,
                        )
                    })),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("choose-dub-source")
                            .outline()
                            .disabled(self.busy || self.dub_choosing)
                            .label(if self.dub_choosing {
                                self.tr("Đang mở video…", "Opening video…")
                            } else {
                                self.tr("Chọn MP4/MOV…", "Choose MP4/MOV…")
                            })
                            .on_click(
                                cx.listener(|s, _, window, cx| s.choose_dub_source(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("clear-dub-source")
                            .ghost()
                            .label(self.tr("Bỏ video", "Clear video"))
                            .disabled(self.busy || self.dub_choosing || video.is_none())
                            .on_click(cx.listener(|s, _, window, cx| {
                                if let Some(project) = s.dub.editor.as_mut() {
                                    project.video = None;
                                    project.export = None;
                                    project.youtube_url = None;
                                }
                                s.dub
                                    .youtube
                                    .update(cx, |field, cx| field.set_value("", window, cx));
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().font_semibold().child("YouTube"))
                    .child(
                        Input::new(&self.dub.youtube)
                            .aria_label("YouTube URL")
                            .disabled(self.busy || self.dub_choosing),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("import-youtube")
                                    .outline()
                                    .label(if self.youtube_download.is_some() {
                                        self.tr("Đang tải từ YouTube…", "Importing from YouTube…")
                                    } else {
                                        self.tr("Nhập từ YouTube", "Import from YouTube")
                                    })
                                    .disabled(
                                        self.busy
                                            || self.dub_choosing
                                            || self.dub.youtube.read(cx).value().trim().is_empty(),
                                    )
                                    .on_click(
                                        cx.listener(|s, _, window, cx| {
                                            s.import_youtube(window, cx)
                                        }),
                                    ),
                            )
                            .children(self.youtube_download.as_ref().map(|progress| {
                                Button::new("cancel-youtube")
                                    .ghost()
                                    .label(self.tr("Hủy tải", "Cancel import"))
                                    .disabled(progress.cancelled.load(Ordering::Relaxed))
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        if let Some(progress) = &s.youtube_download {
                                            progress.cancelled.store(true, Ordering::Relaxed);
                                        }
                                        cx.notify();
                                    }))
                            })),
                    )
                    .children(self.youtube_download.as_ref().map(|progress| {
                        let (label, percent) = self.youtube_progress(progress);
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(label),
                            )
                            .children(percent.map(|percent| {
                                Progress::new("youtube-import-progress").value(percent)
                            }))
                    })),
            )
    }

    fn open_dub_video_button(
        &self,
        id: &'static str,
        label: &'static str,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .outline()
            .label(label)
            .on_click(cx.listener(move |s, _, _, cx| {
                match dubbing::check_video_source(&path).and_then(|()| {
                    reqwest::Url::from_file_path(&path).map_err(|()| anyhow!("Invalid video path"))
                }) {
                    Ok(url) => cx.open_url(url.as_str()),
                    Err(error) => {
                        s.message = Some(format!("{error:#}"));
                        cx.notify();
                    }
                }
            }))
    }

    fn choose_dub_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.dub_choosing {
            return;
        }
        let Some(project_id) = self.dub.editor.as_ref().map(|project| project.id.clone()) else {
            return;
        };
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                self.tr("Chọn video MP4 hoặc MOV", "Choose an MP4 or MOV video")
                    .into(),
            ),
        });
        self.dub_choosing = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let Some(path) = picker.await??.and_then(|files| files.into_iter().next()) else {
                    return Ok::<_, anyhow::Error>(None);
                };
                cx.background_executor()
                    .spawn(async move { Video::open(path).map(Some) })
                    .await
            }
            .await;
            let _ = this.update_in(cx, |s, window, cx| {
                s.dub_choosing = false;
                if let Some(project) = s
                    .dub
                    .editor
                    .as_mut()
                    .filter(|project| project.id == project_id)
                {
                    match result {
                        Ok(Some(video)) => {
                            project.video = Some(video);
                            project.export = None;
                            project.youtube_url = None;
                            s.dub
                                .youtube
                                .update(cx, |field, cx| field.set_value("", window, cx));
                            s.message = None;
                        }
                        Ok(None) => {}
                        Err(error) => s.message = Some(format!("{error:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_youtube(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.dub_choosing {
            return;
        }
        let Some(store) = &self.store else { return };
        let root = store.root().to_owned();
        let link = match youtube_import::Link::parse(&self.dub.youtube.read(cx).value()) {
            Ok(link) => link,
            Err(error) => {
                self.message = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        let Some(project_id) = self.save_dub_project(cx) else {
            return;
        };
        let needs_subtitles = self.subtitle_text.read(cx).value().trim().is_empty();
        let progress = Arc::new(youtube_import::Progress::default());
        self.youtube_download = Some(progress.clone());
        self.dub.processing = Some(project_id.clone());
        self.busy = true;
        self.message = None;
        cx.notify();
        let tracked = Arc::downgrade(&progress);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if !this
                    .update(cx, |state, cx| {
                        let active = state
                            .youtube_download
                            .as_ref()
                            .is_some_and(|progress| Arc::downgrade(progress).ptr_eq(&tracked));
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let url = link.url.clone();
            let job_id = project_id.clone();
            let tracked = progress.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    youtube_import::download(&root, &job_id, &link, needs_subtitles, &tracked)
                })
                .await;
            let _ = this.update_in(cx, |state, window, cx| {
                state.youtube_download = None;
                state.dub.processing = None;
                state.busy = false;
                state.message = Some(match result {
                    Ok(imported) => {
                        let transcription_error = imported.transcription_error.clone();
                        match state.apply_youtube_import(&project_id, &url, imported, window, cx) {
                            Ok(true) => state
                                .tr(
                                    "Đã nhập video YouTube và tạo phụ đề.",
                                    "Imported the YouTube video and populated its subtitles.",
                                )
                                .into(),
                            Ok(false) if let Some(error) = transcription_error => format!(
                                "{} {error}",
                                state.tr(
                                    "Đã nhập video YouTube. Chưa thể tạo bản chép lời.",
                                    "YouTube video imported. Automatic transcription could not finish.",
                                )
                            ),
                            Ok(false) => state
                                .tr("Đã nhập video YouTube.", "Imported the YouTube video.")
                                .into(),
                            Err(error) => format!("{error:#}"),
                        }
                    }
                    Err(_) if progress.cancelled.load(Ordering::Relaxed) => state
                        .tr("Đã hủy nhập từ YouTube.", "YouTube import cancelled.")
                        .into(),
                    Err(error) => format!("{error:#}"),
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn video_export_controls(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let take = self.current_dub_take(cx);
        let has_video = self
            .dub
            .editor
            .as_ref()
            .is_some_and(|project| project.video.is_some());
        let selected = self.selected.as_ref().filter(|take| take.has_subtitles);
        let hint = take.map_or_else(
            || {
                self.tr(
                    "Tạo bản lồng tiếng để xuất.",
                    "Generate dubbed audio to export.",
                )
                .into()
            },
            |take| {
                format!(
                    "{}: “{}”",
                    self.tr("Bản lồng tiếng", "Dubbed take"),
                    take.excerpt
                )
            },
        );
        let busy = self.busy || self.deleting || self.store.is_none();
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(hint),
            )
            .children(has_video.then(|| {
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.tr(
                        "Xuất MP4 cần FFmpeg và ffprobe.",
                        "MP4 export requires FFmpeg and ffprobe.",
                    ))
            }))
            .children(
                selected
                    .filter(|selected| take.is_none_or(|take| take.id != selected.id))
                    .map(|_| {
                        Button::new("attach-dub-take")
                            .outline()
                            .label(self.tr(
                                "Dùng bản thu đã chọn trong Lịch sử",
                                "Use the selected History take",
                            ))
                            .disabled(busy)
                            .on_click(cx.listener(|s, _, window, cx| s.attach_dub_take(window, cx)))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .children(
                        [
                            (false, "export", "Xuất WAV", "Export WAV"),
                            (true, "export-srt", "Xuất SRT", "Export SRT"),
                        ]
                        .map(|(subtitle, id, vi, en)| {
                            Button::new(id)
                                .outline()
                                .label(self.tr(vi, en))
                                .disabled(busy || take.is_none())
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if let Some(take) = s.current_dub_take(cx).cloned() {
                                        s.export_take(&take, subtitle, cx);
                                    }
                                }))
                        }),
                    )
                    .child(
                        Button::new("video-export")
                            .outline()
                            .label(if self.video_export.is_some() {
                                self.tr("Đang xuất video…", "Exporting video…")
                            } else {
                                self.tr("Xuất MP4…", "Export MP4…")
                            })
                            .disabled(busy || self.dub_choosing || take.is_none() || !has_video)
                            .on_click(cx.listener(|s, _, _, cx| s.export_dubbed_video(cx))),
                    )
                    .children(self.video_export.as_ref().map(|cancel| {
                        Button::new("video-stop")
                            .ghost()
                            .label(self.tr("Dừng xuất", "Cancel video export"))
                            .disabled(cancel.load(Ordering::Relaxed))
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some(cancel) = &s.video_export {
                                    cancel.store(true, Ordering::Relaxed);
                                }
                                cx.notify();
                            }))
                    })),
            )
    }

    fn attach_dub_take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(store), Some(take), Some(project)) = (
            &self.store,
            self.selected.as_ref().filter(|take| take.has_subtitles),
            self.dub.editor.as_mut(),
        ) else {
            return;
        };
        match text_import::read_ext(&store.subtitle_file(take), "srt") {
            Ok(subtitles) => {
                self.subtitle_text
                    .update(cx, |field, cx| field.set_value(&subtitles, window, cx));
                project.subtitles = subtitles;
                project.take_id = Some(take.id.clone());
                project.export = None;
                self.message = None;
            }
            Err(error) => self.message = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    fn export_dubbed_video(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.deleting || self.dub_choosing {
            return;
        }
        let Some(take) = self.current_dub_take(cx).cloned() else {
            return;
        };
        let Some(video) = self
            .dub
            .editor
            .as_ref()
            .and_then(|project| project.video.as_ref())
            .map(|video| video.path.clone())
        else {
            return;
        };
        let Some(store) = &self.store else { return };
        let wav = store.wav(&take);
        let captions = store.subtitle_file(&take);
        let Some(project_id) = self.save_dub_project(cx) else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.video_export = Some(cancel.clone());
        self.dub.processing = Some(project_id.clone());
        self.busy = true;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = async {
                let suggested = video
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .filter(|name| !name.is_empty())
                    .map(|name| format!("{name}-dubbed.mp4"))
                    .unwrap_or_else(|| String::from("vie-dubbed.mp4"));
                let parent = video
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                let dest_picker = this.update(cx, |_, cx| {
                    cx.prompt_for_new_path(&parent, Some(&suggested))
                })?;
                let Some(destination) = dest_picker.await?? else {
                    return Ok::<_, anyhow::Error>(None);
                };
                let destination = if destination.extension().is_none() {
                    destination.with_extension("mp4")
                } else {
                    destination
                };
                let path = destination.clone();
                cx.background_executor()
                    .spawn(async move { dubbing::export(&video, &wav, &captions, &path, &cancel) })
                    .await?;
                Ok(Some(destination))
            }
            .await;
            let _ = this.update(cx, |s, cx| {
                s.video_export = None;
                s.dub.processing = None;
                s.busy = false;
                s.message = match result {
                    Ok(Some(path)) => {
                        match s.finish_dub_project(&project_id, None, Some(path.clone())) {
                            Ok(()) => Some(format!(
                                "{}: {}",
                                s.tr("Đã xuất video lồng tiếng", "Dubbed video exported"),
                                path.display()
                            )),
                            Err(error) => Some(format!("{error:#}")),
                        }
                    }
                    Ok(None) => None,
                    Err(error) => Some(format!("{error:#}")),
                };
                cx.notify();
            });
        })
        .detach();
    }
}
