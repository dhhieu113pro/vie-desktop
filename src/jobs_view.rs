use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    base::{Progress as ProgressBar, ProgressTrack},
    component::{popover::Popover, progress::Progress, spinner::Spinner},
};

use super::*;

enum Status<'a> {
    Generation(&'a generation::Progress),
    Activity { label: String, percent: Option<f32> },
}

type Cancel = Box<dyn Fn()>;
type ActiveJob<'a> = (&'static str, Status<'a>, Option<Cancel>);

fn cancel_flag<T: 'static>(progress: &Arc<T>, flag: fn(&T) -> &AtomicBool) -> Option<Cancel> {
    if flag(progress).load(Ordering::Relaxed) {
        return None;
    }
    let progress = progress.clone();
    Some(Box::new(move || {
        flag(&progress).store(true, Ordering::Relaxed)
    }))
}

fn cancel_download(progress: &Arc<models::Progress>) -> Option<Cancel> {
    (progress.phase.load(Ordering::Relaxed) != models::FINISHING)
        .then(|| cancel_flag(progress, |progress| &progress.cancelled))
        .flatten()
}

impl Studio {
    pub(super) fn has_active_jobs(&self) -> bool {
        !self.active_jobs().is_empty()
    }

    pub(super) fn jobs_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let studio = cx.entity().downgrade();
        let count = self.active_jobs().len();
        let label = self.tr("Công việc", "Jobs");
        Popover::new("jobs-dropdown")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("jobs")
                    .outline()
                    .icon(IconName::ListOrdered)
                    .tooltip(label)
                    .accessibility_label(format!("{label} ({count})"))
                    .when(count > 0, |button| {
                        button.icon(Spinner::new()).label(count.to_string())
                    }),
            )
            .content(move |_, _, cx| {
                studio.upgrade().map_or_else(
                    || div().into_any_element(),
                    |studio| studio.read(cx).jobs_list(cx).into_any_element(),
                )
            })
    }

    fn jobs_list(&self, cx: &App) -> impl IntoElement + use<> {
        let jobs = self.active_jobs();
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let cancel_label = self.tr("Hủy", "Cancel");
        v_flex()
            .w(px(310.))
            .gap_2()
            .child(
                div()
                    .font_semibold()
                    .child(self.tr("Công việc đang chạy", "Running jobs")),
            )
            .when(jobs.is_empty(), |list| {
                list.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(self.tr("Không có công việc đang chạy.", "No jobs running.")),
                )
            })
            .child(
                v_flex()
                    .id("active-jobs")
                    .max_h(px(340.))
                    .overflow_y_scroll()
                    .children(jobs.into_iter().enumerate().map(
                        |(index, (title, status, cancel))| {
                            let details = match status {
                                Status::Generation(progress) => {
                                    self.generation_status(progress, cx).into_any_element()
                                }
                                Status::Activity { label, percent } => v_flex()
                                    .gap_1()
                                    .child(div().text_sm().text_color(muted).child(label))
                                    .children(percent.map(|percent| {
                                        Progress::new(("job-progress", index)).value(percent)
                                    }))
                                    .into_any_element(),
                            };
                            v_flex()
                                .gap_1()
                                .py_2()
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .gap_2()
                                        .child(div().text_sm().font_semibold().child(title))
                                        .children(cancel.map(|cancel| {
                                            Button::new(("cancel-job", index))
                                                .outline()
                                                .label(cancel_label)
                                                .accessibility_label(format!(
                                                    "{cancel_label} · {title}"
                                                ))
                                                .on_click(move |_, window, _| {
                                                    cancel();
                                                    window.refresh();
                                                })
                                        })),
                                )
                                .child(details)
                        },
                    )),
            )
    }

    fn active_jobs(&self) -> Vec<ActiveJob<'_>> {
        let mut jobs = Vec::new();
        let running = self.tr("Đang chạy…", "Running…");
        let cancelling = self.tr("Đang hủy…", "Cancelling…");
        let activity = |label: &str| Status::Activity {
            label: label.into(),
            percent: None,
        };
        let units = |done: u64, total: u64, cancelled: bool| {
            if cancelled {
                activity(cancelling)
            } else {
                Status::Activity {
                    label: format!("{done} / {total}"),
                    percent: percent(done, total),
                }
            }
        };
        let download = |progress: &models::Progress, prefix: &str| {
            let state = if progress.cancelled.load(Ordering::Relaxed) {
                cancelling
            } else {
                match progress.phase.load(Ordering::Relaxed) {
                    models::TRANSFERRING => {
                        self.tr("Đang tải và kiểm tra…", "Downloading and verifying…")
                    }
                    models::EXTRACTING => self.tr("Đang giải nén…", "Extracting…"),
                    models::FINISHING => self.tr("Đang hoàn tất…", "Finishing…"),
                    _ => self.tr("Đang chuẩn bị…", "Preparing…"),
                }
            };
            let done = progress.received.load(Ordering::Relaxed);
            let total = progress.total.load(Ordering::Relaxed);
            Status::Activity {
                label: if total == 0 {
                    format!("{prefix}{state}")
                } else {
                    format!(
                        "{prefix}{state} {:.0} / {:.0} MB",
                        done as f64 / 1e6,
                        total as f64 / 1e6
                    )
                },
                percent: percent(done, total),
            }
        };
        if let Some(progress) = &self.generation {
            jobs.push((
                if progress.document {
                    self.tr("Tạo giọng cho tài liệu", "Document audio")
                } else {
                    self.tr("Tạo giọng đọc", "Speech generation")
                },
                Status::Generation(progress),
                if matches!(
                    progress.phase(),
                    generation::Phase::Saving { .. } | generation::Phase::Cancelling
                ) {
                    None
                } else {
                    let progress = progress.clone();
                    Some(Box::new(move || progress.cancel()) as Cancel)
                },
            ));
        }
        if let Some((engine, progress)) = &self.model_install {
            jobs.push((
                self.tr("Tải bộ máy", "Model download"),
                download(progress, &format!("{} · ", engine.label())),
                cancel_download(progress),
            ));
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(progress) = &self.cuda_install {
            jobs.push((
                self.tr("Tải hỗ trợ CUDA", "CUDA download"),
                download(progress, ""),
                cancel_download(progress),
            ));
        }
        for (title, job) in [
            (
                self.tr("Tạo hội thoại", "Dialogue generation"),
                &self.dialogue_progress,
            ),
            (
                self.tr("Tạo bản lồng tiếng", "Dub generation"),
                &self.subtitle_progress,
            ),
        ] {
            if let Some((progress, total)) = job {
                jobs.push((
                    title,
                    units(
                        progress.complete.load(Ordering::Relaxed) as u64,
                        *total as u64,
                        progress.cancelled.load(Ordering::Relaxed),
                    ),
                    cancel_flag(progress, |progress| &progress.cancelled),
                ));
            }
        }
        if let Some(cancelled) = &self.batch_cancel {
            jobs.push((
                self.tr("Tạo hàng loạt", "Batch generation"),
                units(
                    self.batch_takes.len() as u64,
                    self.batch_total as u64,
                    cancelled.load(Ordering::Relaxed),
                ),
                cancel_flag(cancelled, |flag| flag),
            ));
        }
        if let Some((progress, total)) = &self.batch_archive {
            jobs.push((
                self.tr("Xuất hàng loạt", "Batch export"),
                units(
                    progress.complete.load(Ordering::Relaxed) as u64,
                    *total as u64,
                    progress.cancelled.load(Ordering::Relaxed),
                ),
                cancel_flag(progress, |progress| &progress.cancelled),
            ));
        }
        if let Some((page, progress, total)) = &self.slide_video {
            let title = if *page == Page::Lecture {
                self.tr("Xuất video bài giảng", "Lecture video export")
            } else {
                self.tr("Xuất video", "Video export")
            };
            jobs.push((
                title,
                units(
                    progress.complete.load(Ordering::Relaxed) as u64,
                    *total as u64,
                    progress.cancelled.load(Ordering::Relaxed),
                ),
                cancel_flag(progress, |progress| &progress.cancelled),
            ));
        }
        if let Some(cancelled) = &self.video_export {
            jobs.push((
                self.tr("Xuất video lồng tiếng", "Dubbed video export"),
                activity(if cancelled.load(Ordering::Relaxed) {
                    cancelling
                } else {
                    running
                }),
                cancel_flag(cancelled, |flag| flag),
            ));
        }
        if let Some(progress) = &self.youtube_download {
            let (label, percent) = self.youtube_progress(progress);
            jobs.push((
                self.tr(
                    "Nhập video và phụ đề YouTube",
                    "YouTube video and transcript",
                ),
                Status::Activity { label, percent },
                cancel_flag(progress, |progress| &progress.cancelled),
            ));
        }
        if self.document_run.as_ref().is_some_and(|run| run.preparing) {
            jobs.push((
                self.tr("Chuẩn bị đọc tài liệu", "Prepare document narration"),
                activity(running),
                None,
            ));
        }
        for (active, title) in [
            (
                self.ai.pending.is_some(),
                self.tr("Xử lý phụ đề", "Subtitle processing"),
            ),
            (self.mp3_exporting, self.tr("Xuất MP3", "MP3 export")),
            (
                self.clone_enrolling,
                self.tr("Tạo giọng tùy chỉnh", "Custom voice creation"),
            ),
            (
                self.document_loading,
                self.tr("Mở tài liệu", "Document import"),
            ),
            (
                self.document_saving,
                self.tr("Lưu tài liệu", "Document save"),
            ),
            (self.model_remove, self.tr("Xóa bộ máy", "Model removal")),
        ] {
            if active {
                jobs.push((title, activity(running), None));
            }
        }
        jobs
    }

    pub(super) fn youtube_progress(
        &self,
        progress: &youtube_import::Progress,
    ) -> (String, Option<f32>) {
        use youtube_import::Stage;
        if progress.cancelled.load(Ordering::Relaxed) {
            return (self.tr("Đang hủy…", "Cancelling…").into(), None);
        }
        let snapshot = progress.snapshot();
        let stage = match snapshot.stage {
            Stage::Preparing => self.tr("Đang kết nối với YouTube…", "Connecting to YouTube…"),
            Stage::Downloading => self.tr("Đang tải video", "Downloading video"),
            Stage::Extras => self.tr(
                "Đang tải ảnh và phụ đề…",
                "Fetching thumbnail and captions…",
            ),
            Stage::Transcribing => self.tr("Đang chép lời…", "Transcribing audio…"),
            Stage::Saving => self.tr("Đang lưu video…", "Saving video…"),
        };
        let received = file_size(snapshot.received);
        match (snapshot.stage, snapshot.total) {
            (Stage::Downloading, Some(total)) => {
                let percent = percent(snapshot.received, total);
                let mark = if snapshot.estimated { "≈" } else { "" };
                let total = file_size(total);
                let value = (percent.unwrap_or_default() * 10.).floor() / 10.;
                (
                    format!("{stage} · {mark}{value:.1}% · {received} / {mark}{total}"),
                    percent,
                )
            }
            (Stage::Downloading, None) => (format!("{stage} · {received}"), None),
            (Stage::Preparing, _) => (stage.into(), None),
            _ => (format!("{stage} · {received}"), None),
        }
    }

    fn generation_status(
        &self,
        progress: &generation::Progress,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let id = "job-generation-progress";
        let (label, estimate, extra) = match progress.phase() {
            generation::Phase::Preparing => (self.tr("Đang chuẩn bị…", "Preparing…"), None, None),
            generation::Phase::Loading => {
                (self.tr("Đang tải bộ máy…", "Loading engine…"), None, None)
            }
            generation::Phase::Generating { since, gpu } => {
                let expected = self.generation_timings.estimate(progress, gpu);
                let elapsed = since.elapsed();
                let estimate = expected
                    .filter(|expected| *expected > elapsed)
                    .map(|expected| {
                        (
                            100. * elapsed.as_secs_f32() / expected.as_secs_f32(),
                            expected - elapsed,
                        )
                    });
                let extra = if expected.is_none() {
                    Some(self.tr("Đang ước tính thời gian…", "Estimating time…"))
                } else if estimate.is_none() {
                    Some(self.tr("Lâu hơn dự kiến", "Taking longer than estimated"))
                } else {
                    None
                };
                (
                    self.tr("Đang tạo giọng đọc…", "Generating speech…"),
                    estimate,
                    extra,
                )
            }
            generation::Phase::Cancelling => (self.tr("Đang hủy…", "Cancelling…"), None, None),
            generation::Phase::Saving { .. } => {
                (self.tr("Đang lưu âm thanh…", "Saving audio…"), None, None)
            }
        };
        let duration = progress.started.elapsed();
        let elapsed = format!("{} {}", self.tr("Đã chạy", "Elapsed"), clock_time(duration));
        let timing = if let Some((_, remaining)) = estimate {
            format!(
                "{elapsed} · {} {}",
                clock_time(remaining.saturating_add(Duration::from_millis(999))),
                self.tr("còn lại (ước tính)", "estimated remaining")
            )
        } else if let Some(extra) = extra {
            format!("{elapsed} · {extra}")
        } else {
            elapsed
        };
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .flex_wrap()
                    .gap_2()
                    .child(div().text_sm().font_semibold().child(label))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(timing),
                    ),
            )
            .child(if let Some((percent, _)) = estimate {
                Progress::new(id)
                    .accessibility_label(label)
                    .value(percent)
                    .into_any_element()
            } else {
                loading_bar(id, label, duration, cx).into_any_element()
            })
    }
}

fn percent(done: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| 100. * done.min(total) as f32 / total as f32)
}

fn file_size(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} B"),
        1000..=999_999 => format!("{:.1} KB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

fn clock_time(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn loading_bar(
    id: &'static str,
    label: &'static str,
    elapsed: Duration,
    cx: &App,
) -> impl IntoElement {
    let color = cx.theme().tokens.progress_bar;
    let cycle = (elapsed.as_secs_f32() % 2.4) / 2.4;
    let offset = 0.72 * (1. - (2. * cycle - 1.).abs());

    // Use the same clock as the elapsed-time label so a live job always moves.
    ProgressBar::new(id)
        .indeterminate(true)
        .accessibility_label(label)
        .relative()
        .w_full()
        .h(px(6.))
        .child(
            ProgressTrack::new()
                .absolute()
                .size_full()
                .rounded_full()
                .bg(color.opacity(0.2)),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id}-sweep")))
                .test_support()
                .absolute()
                .top_0()
                .left(relative(offset))
                .w(relative(0.28))
                .h_full()
                .rounded_full()
                .bg(color),
        )
}

#[cfg(all(test, feature = "ui-smoke"))]
mod tests {
    use gpui_kit::test::TestWindowExt;

    use super::*;

    #[::core::prelude::v1::test]
    #[ignore = "run with an isolated VIE_DESKTOP_DATA_DIR"]
    fn jobs_show_progress_in_the_header_without_a_footer_status() {
        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            Some("Read compatibility test"),
            gpui_kit::platform::current_platform(true).text_system(),
        );
        let (handle, studio) = app.update(|cx| {
            gpui_kit::init(cx);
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
                        studio.generation = Some(Arc::new(generation::Progress::new(
                            Engine::Turbo,
                            100,
                            1.0,
                            false,
                        )));
                        studio
                    })
                },
            )
            .unwrap()
        });
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("play").is_some());
            assert!(window.try_find("read-generation-progress").is_none());
            assert!(window.try_find("job-generation-progress").is_none());
            #[cfg(windows)]
            {
                let language = window.find("toggle-language").bounds();
                let minimize = window.find("minimize").bounds();
                let maximize = window.find("maximize").bounds();
                let close = window.find("close").bounds();
                assert!(language.origin.x < minimize.origin.x);
                assert!(
                    minimize.origin.x < maximize.origin.x && maximize.origin.x < close.origin.x
                );
                assert!(minimize.origin.y <= language.origin.y);
                assert!(language.origin.y < minimize.origin.y + minimize.size.height);
            }
            window.click(("page", Page::Setup as usize), cx);
        })
        .unwrap();
        app.run_until_parked();
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("play").is_none());
            window.click("jobs", cx);
        })
        .unwrap();
        app.run_until_parked();
        let first_loading_position = app
            .update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window
                    .find("job-generation-progress-sweep")
                    .bounds()
                    .origin
                    .x
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(230));
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let loading_position = window
                .find("job-generation-progress-sweep")
                .bounds()
                .origin
                .x;
            assert_ne!(first_loading_position, loading_position);
            window.click(("cancel-job", 0usize), cx);
            assert!(matches!(
                studio.read(cx).generation.as_ref().unwrap().phase(),
                generation::Phase::Cancelling
            ));
            studio.update(cx, |studio, cx| {
                studio.generation = None;
                cx.notify();
            });
        })
        .unwrap();
        app.run_until_parked();
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("job-generation-progress").is_none());
        })
        .unwrap();

        app.simulate_keystrokes(handle.into(), "escape");
        for (button, keys) in [
            ("toggle-appearance", "down down down enter"),
            ("toggle-language", "down down enter"),
        ] {
            app.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window.click(button, cx);
            })
            .unwrap();
            app.run_until_parked();
            app.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find("popup-menu").is_some());
            })
            .unwrap();
            app.simulate_keystrokes(handle.into(), keys);
            app.run_until_parked();
        }
        app.read(|cx| {
            let studio = studio.read(cx);
            assert_eq!(studio.appearance, Appearance::Dark);
            assert!(studio.english);
        });
    }
}
