use std::time::Duration;

use gpui_kit::{
    assets::IconName,
    component::slider::{Slider, SliderEvent, SliderState, SliderValue},
};

use super::*;

pub(super) fn seek_slider(
    cx: &mut Context<Studio>,
    subscriptions: &mut Vec<Subscription>,
) -> Entity<SliderState> {
    let slider = cx.new(|_| SliderState::new().max(100.).step(0.));
    subscriptions.push(
        cx.subscribe(&slider, |studio, _, event: &SliderEvent, cx| match event {
            SliderEvent::Change(value) if studio.can_seek_read_audio() => {
                if let Some((_, percent)) = &mut studio.read_scrub {
                    *percent = value.start();
                } else if let Some(take) = &studio.selected {
                    studio.read_scrub = Some((take.id.clone(), value.start()));
                }
                cx.notify();
            }
            SliderEvent::Release(_) => {
                if let Some((id, percent)) = studio.read_scrub.take()
                    && studio.selected.as_ref().is_some_and(|take| take.id == id)
                    && studio.can_seek_read_audio()
                {
                    studio.seek_read_audio(percent);
                }
                studio.read_slider_synced = None;
                cx.notify();
            }
            _ => {}
        }),
    );
    slider
}

pub(super) fn take_duration(take: &Take) -> Duration {
    Duration::try_from_secs_f64(take.duration).unwrap_or_default()
}

pub(super) fn player_time(duration: Duration) -> String {
    let total = duration.as_secs();
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        total / 60 % 60,
        total % 60
    )
}

impl Studio {
    fn can_seek_read_audio(&self) -> bool {
        self.page == Page::Studio
            && self.store.is_some()
            && self
                .selected
                .as_ref()
                .is_some_and(|take| !take_duration(take).is_zero())
            && self.document_run.is_none()
            && !self.audition.active()
    }

    fn seek_read_audio(&mut self, percent: f32) {
        let (Some(store), Some(take)) = (&self.store, &self.selected) else {
            return;
        };
        let target = take_duration(take).mul_f64(f64::from(percent.clamp(0., 100.)) / 100.);
        let result = (|| -> Result<()> {
            if let Some(playback) = self
                .playback
                .as_ref()
                .filter(|playback| !playback.sink.empty())
            {
                playback.seek(target)?;
            } else {
                let playback = Playback::open(store.wav(take), true)?;
                playback.seek(target)?;
                self.playback = Some(playback);
            }
            Ok(())
        })();
        self.message = result.err().map(|error| format!("{error:#}"));
    }

    pub(super) fn read_player(
        &mut self,
        generate: Option<Button>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let take = self.selected.as_ref();
        let detail = self.audition_detail().unwrap_or_else(|| {
            take.map(|take| format!("{} · {}", self.tr("Bản thu", "Recording"), take.engine))
                .unwrap_or_else(|| self.tr("Chưa chọn bản thu", "No take selected").into())
        });
        let duration = take.map_or(Duration::ZERO, take_duration);
        let can_seek = self.can_seek_read_audio();
        let elapsed = if let Some((id, percent)) = &self.read_scrub
            && can_seek
            && take.is_some_and(|take| &take.id == id)
        {
            duration.mul_f64(f64::from(*percent) / 100.)
        } else {
            let elapsed =
                self.playback
                    .as_ref()
                    .filter(|_| can_seek)
                    .map_or(Duration::ZERO, |playback| {
                        if playback.sink.empty() {
                            duration
                        } else {
                            playback.sink.get_pos().min(duration)
                        }
                    });
            let percent = if duration.is_zero() {
                0.
            } else {
                (100. * elapsed.div_duration_f64(duration)) as f32
            };
            if self.read_slider_synced != Some(percent) {
                self.read_slider_synced = Some(percent);
                if self.read_seek_slider.read(cx).value() != SliderValue::Single(percent) {
                    self.read_seek_slider
                        .update(cx, |slider, cx| slider.set_value(percent, window, cx));
                }
            }
            elapsed
        };
        v_flex()
            .id("read-player")
            .px_4()
            .py_3()
            .gap_2()
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(div().flex_1().text_sm().text_color(muted).child(detail))
                    .child(self.take_export_actions(cx))
                    .children(generate),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(self.play_take_button(cx))
                            .child(self.stop_read_player_button(cx)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(player_time(elapsed)),
                    )
                    .child(
                        div()
                            .id("read-seek-slider")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Slider::new(&self.read_seek_slider)
                                    .disabled(!can_seek)
                                    .accessibility_label(
                                        self.tr("Vị trí phát", "Playback position"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(player_time(duration)),
                    ),
            )
            .children(
                self.audition_error()
                    .map(|message| div().text_sm().text_color(muted).child(message.to_owned())),
            )
    }

    pub(super) fn play_take_button(&self, cx: &mut Context<Self>) -> Button {
        let playing = self
            .playback
            .as_ref()
            .is_some_and(|p| !p.sink.empty() && !p.sink.is_paused());
        let icon_only = self.page == Page::Studio;
        let auditioning = self.audition.active();
        let label = if auditioning && !icon_only {
            self.tr("Dừng giọng mẫu", "Stop preview")
        } else if playing && !auditioning {
            self.tr("Tạm dừng", "Pause")
        } else {
            self.tr("Phát", "Play")
        };
        Button::new("play")
            .outline()
            .when_else(
                icon_only,
                |button| {
                    button
                        .icon(if playing && !auditioning {
                            IconName::Pause
                        } else {
                            IconName::Play
                        })
                        .tooltip(label)
                        .accessibility_label(label)
                },
                |button| button.label(label),
            )
            .disabled(
                (auditioning && icon_only)
                    || (!auditioning && (self.selected.is_none() || self.store.is_none()))
                    || self.document_run.as_ref().is_some_and(|run| run.preparing),
            )
            .on_click(cx.listener(|state, _, _, cx| state.play(cx)))
    }

    fn stop_read_player_button(&self, cx: &mut Context<Self>) -> Button {
        let label = self.tr("Dừng", "Stop");
        Button::new("read-stop")
            .outline()
            .icon(IconName::Square)
            .tooltip(label)
            .accessibility_label(label)
            .disabled(
                self.playback.is_none() && !self.audition.active() && self.document_run.is_none(),
            )
            .on_click(cx.listener(|state, _, _, cx| {
                state.audition.stop();
                state.stop_document(cx);
                state.playback = None;
                state.playback_watch = None;
                state.read_scrub = None;
                state.read_slider_synced = None;
                cx.notify();
            }))
    }

    pub(super) fn take_export_actions(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let srt = self
            .selected
            .as_ref()
            .filter(|take| take.has_subtitles)
            .map(|_| {
                Button::new("export-srt")
                    .outline()
                    .label(self.tr("Xuất SRT", "Export SRT"))
                    .on_click(cx.listener(|state, _, _, cx| state.export(true, cx)))
            });
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("export")
                    .outline()
                    .label(self.tr("Xuất WAV", "Export WAV"))
                    .disabled(self.selected.is_none() || self.store.is_none())
                    .on_click(cx.listener(|state, _, _, cx| state.export(false, cx))),
            )
            .child(self.export_mp3_button(cx))
            .children(srt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn player_time_includes_hours_and_zero_padding() {
        assert_eq!(player_time(Duration::ZERO), "00:00:00");
        assert_eq!(player_time(Duration::from_secs(75)), "00:01:15");
        assert_eq!(player_time(Duration::from_secs(3661)), "01:01:01");
    }

    #[cfg(all(windows, feature = "ui-smoke"))]
    #[::core::prelude::v1::test]
    #[ignore = "requires a Windows audio output and a scratch VIE_DESKTOP_DATA_DIR"]
    fn read_player_seeks_pauses_and_stops() -> Result<()> {
        use gpui_kit::test::TestWindowExt;

        assert!(std::env::var_os("VIE_DESKTOP_DATA_DIR").is_some());
        let store = TakeStore::open()?;
        let mut bytes = Cursor::new(Vec::new());
        {
            let mut wav = hound::WavWriter::new(
                &mut bytes,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 8_000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )?;
            for _ in 0..40_000 {
                wav.write_sample(0i16)?;
            }
            wav.finalize()?;
        }
        let request = Engine::Turbo.smoke_request();
        let take = store.save(
            &request,
            backend::Artifact {
                wav: bytes.into_inner(),
                duration_seconds: 5.,
                sample_rate: 8_000,
            },
            studio::SourceKind::Text,
            &request.text,
            None,
        )?;
        let mut app = TestAppContext::build_with_text_system(
            TestDispatcher::new(0),
            Some("Read player test"),
            gpui_kit::platform::current_platform(true).text_system(),
        );
        let (handle, studio) = app.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Default::default(),
                        size: size(px(1040.), px(780.)),
                    })),
                    focus: false,
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| {
                        let mut studio = Studio::new(window, cx);
                        studio.selected = Some(take);
                        studio
                    })
                },
            )
            .unwrap()
        });
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("read-seek-slider", cx);
        })
        .unwrap();
        app.run_until_parked();
        app.read(|cx| {
            let state = studio.read(cx);
            let playback = state.playback.as_ref().unwrap_or_else(|| {
                panic!("seek did not open audio: {:?}", state.message);
            });
            assert!(playback.sink.is_paused());
            let position = playback.sink.get_pos().as_secs_f64();
            assert!(
                (position - 2.5).abs() < 0.2,
                "seek landed at {position:?}, slider {:?}",
                state.read_seek_slider.read(cx).value()
            );
        });
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("play", cx);
            assert!(!studio.read(cx).playback.as_ref().unwrap().sink.is_paused());
            window.click("play", cx);
            assert!(studio.read(cx).playback.as_ref().unwrap().sink.is_paused());
            let bounds = window.find("read-seek-slider").bounds();
            window.click_at(
                "read-seek-slider",
                point(bounds.size.width / 4., bounds.size.height / 2.),
                cx,
            );
        })
        .unwrap();
        app.run_until_parked();
        app.read(|cx| {
            let playback = studio.read(cx).playback.as_ref().unwrap();
            assert!(playback.sink.is_paused());
            assert!((playback.sink.get_pos().as_secs_f64() - 1.25).abs() < 0.2);
        });
        app.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("read-stop", cx);
            window.render_frame(cx);
            let state = studio.read(cx);
            assert!(state.playback.is_none());
            assert!(state.selected.is_some());
            assert_eq!(
                state.read_seek_slider.read(cx).value(),
                SliderValue::Single(0.)
            );
            window.click("play", cx);
            let playback = studio.read(cx).playback.as_ref().unwrap();
            assert!(!playback.sink.is_paused());
            assert!(playback.sink.get_pos() < Duration::from_secs(1));
        })
        .unwrap();
        Ok(())
    }
}
