use super::*;
use std::{
    sync::atomic::{AtomicU8, Ordering},
    time::{Duration, Instant},
};

const WORKING: u8 = 0;
const STOPPED: u8 = 1;
const SAVING: u8 = 2;

#[derive(Default)]
pub(super) struct Control {
    state: AtomicU8,
    progress: Arc<dialogue::Progress>,
}
impl Control {
    pub fn begin_save(&self) -> Result<()> {
        anyhow::ensure!(
            self.state
                .compare_exchange(WORKING, SAVING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "Generation stopped"
        );
        Ok(())
    }
    fn cancel(&self) {
        if self
            .state
            .compare_exchange(WORKING, STOPPED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.progress.cancelled.store(true, Ordering::Release);
        }
    }
    pub fn stopped(&self) -> bool {
        self.state.load(Ordering::Acquire) == STOPPED
    }
    pub fn render(
        &self,
        request: Request,
        mut say: impl FnMut(Request) -> Result<backend::Artifact>,
    ) -> Result<backend::Artifact> {
        let parts = segments(&request.text);
        anyhow::ensure!(!self.stopped(), "Generation stopped");
        if parts.len() <= 1 {
            return say(request);
        }
        let turns = parts
            .into_iter()
            .map(|text| Request {
                text,
                ..request.clone()
            })
            .collect();
        dialogue::render(
            dialogue::Job {
                turns,
                gap_ms: 80,
                progress: self.progress.clone(),
            },
            say,
        )
    }
}

// Keep short scripts together. Long scripts yield between sentence groups so
// cancellation can discard all partial PCM before the store sees it.
fn segments(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut length = 0;
    for part in text.split_inclusive(['.', '!', '?', '。', '！', '？', '\n']) {
        current.push_str(part);
        length += part.chars().count();
        if parts.len() + 1 < dialogue::MAX_TURNS && length >= 200 && !current.trim().is_empty() {
            parts.push(std::mem::take(&mut current));
            length = 0;
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

pub(super) struct Generation {
    pub control: Arc<Control>,
    started: Instant,
    estimate: f32,
    count: usize,
    label: String,
    pub preview: bool,
}

impl Studio {
    pub(super) fn begin_generation(
        &mut self,
        control: Arc<Control>,
        text: &str,
        label: String,
        preview: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = &self.playback {
            p.sink.pause();
        }
        let estimate = if text.is_empty() {
            6.
        } else {
            2. + text.split_whitespace().count() as f32
                * if backend::using_cuda() { 0.12 } else { 0.5 }
        };
        let count = if preview {
            1
        } else {
            segments(text).len().max(1)
        };
        self.generation = Some(Generation {
            control: control.clone(),
            started: Instant::now(),
            estimate,
            count,
            label,
            preview,
        });
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                if !this
                    .update(cx, |s, cx| {
                        let same = s
                            .generation
                            .as_ref()
                            .is_some_and(|g| Arc::ptr_eq(&g.control, &control));
                        if same {
                            cx.notify();
                        }
                        same
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn generation_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let job = self.generation.as_ref()?;
        let status = job.control.state.load(Ordering::Acquire);
        let elapsed = job.started.elapsed().as_secs_f32();
        let done = job.control.progress.complete.load(Ordering::Relaxed);
        let part = done.min(job.count - 1) as f32;
        let estimate = (part
            + (1. - (-(elapsed / job.estimate * job.count as f32 - part).max(0.)).exp()).min(0.97))
            / job.count as f32;
        let percent = if status == SAVING {
            99
        } else {
            (estimate * 100.).round().clamp(1., 98.) as u32
        };
        let title = if status == STOPPED {
            self.tr(
                "Đang dừng sau đoạn hiện tại…",
                "Stopping after the current segment…",
            )
        } else if status == SAVING {
            self.tr("Đang lưu…", "Saving…")
        } else if self.clone_enrolling {
            self.tr("Đang tạo giọng…", "Creating voice…")
        } else if job.preview {
            self.tr("Đang tạo bản nghe thử…", "Preparing preview…")
        } else {
            self.tr("Đang tổng hợp âm thanh…", "Synthesizing speech…")
        };
        let muted = cx.theme().muted_foreground;
        let bar = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .text_xs()
                    .child(self.tr("Tiến trình ước tính", "Estimated progress"))
                    .child(div().font_semibold().child(format!("{percent}%"))),
            )
            .child(
                div()
                    .w_full()
                    .h(px(7.))
                    .rounded_full()
                    .bg(cx.theme().muted)
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(cx.theme().foreground)
                            .w(relative(percent as f32 / 100.)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(div().flex_1().truncate().child(title))
                    .child(format!(
                        "{} {}",
                        self.tr("Đã chạy", "Elapsed"),
                        transport::clock(elapsed as f64)
                    )),
            );
        Some(
            h_flex()
                .w_full()
                .gap_3()
                .child(transport::play_button("pending-play", false, false).disabled(true))
                .child(bar)
                .child(
                    Button::new("pending-export")
                        .outline()
                        .dropdown_caret(true)
                        .disabled(true)
                        .label(self.tr("Xuất file", "Export")),
                )
                .child(self.volume_controls(false, cx))
                .into_any_element(),
        )
    }
    pub(super) fn generation_actions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let job = self.generation.as_ref()?;
        Some(
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().size(px(8.)).rounded_full().bg(rgb(0xe6a329)))
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(self.tr("Đang tạo giọng nói", "Generating speech")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(job.label.clone()),
                        ),
                )
                .child(
                    Button::new("stop-generation")
                        .danger()
                        .w_full()
                        .icon(gpui_kit::assets::IconName::Square)
                        .label(self.tr("Dừng tạo", "Stop generation"))
                        .disabled(job.control.state.load(Ordering::Acquire) != WORKING)
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(job) = &s.generation {
                                job.control.cancel();
                                if job.preview {
                                    s.audition.stop();
                                    s.generation = None;
                                    s.message =
                                        Some(s.tr("Đã dừng nghe thử.", "Preview stopped.").into());
                                }
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn cancelled_render_never_commits() {
        let control = Control::default();
        let mut req = Engine::Turbo.smoke_request();
        req.text = "Xin chào các bạn. ".repeat(50);
        let mut calls = 0;
        let result = control.render(req, |_| {
            calls += 1;
            control.cancel();
            backend::encode_wav(&[0.1; 300], 24000)
        });
        assert!(result.is_err());
        assert_eq!(calls, 1);
        assert!(control.begin_save().is_err());
        let completed = Control::default();
        completed.begin_save().unwrap();
        completed.cancel();
        assert!(!completed.stopped());
    }
}
