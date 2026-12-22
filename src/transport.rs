//! Shared playback controls for saved takes, previews and the video editor.
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use std::time::Duration;

const BINS: usize = 1024;

pub(super) fn envelope<R: std::io::Read>(input: R) -> Result<Arc<[f32]>> {
    let mut reader = hound::WavReader::new(input)?;
    let length = reader.len() as u64;
    let mut peaks = vec![0f32; BINS];
    if length == 0 {
        return Ok(peaks.into());
    }
    let mut add = |i: usize, sample: f32| {
        let index = (i as u64 * BINS as u64 / length) as usize;
        peaks[index] += sample * sample;
    };
    if reader.spec().sample_format == hound::SampleFormat::Float {
        for (i, s) in reader.samples::<f32>().enumerate() {
            add(i, s?);
        }
    } else {
        for (i, s) in reader.samples::<i32>().enumerate() {
            add(i, s? as f32);
        }
    }
    for energy in &mut peaks {
        *energy = energy.sqrt();
    }
    let peak = peaks.iter().copied().fold(f32::EPSILON, f32::max);
    for level in &mut peaks {
        *level = (*level / peak).sqrt();
    }
    Ok(peaks.into())
}

#[derive(Default)]
pub(super) struct Wave {
    path: Option<PathBuf>,
    peaks: Arc<[f32]>,
    script: Option<String>,
    cues: Vec<subtitles::Cue>,
}

pub(super) struct Transport {
    wave: Wave,
    seek: Entity<SliderState>,
    volume: Entity<SliderState>,
    gain: f32,
    muted: bool,
    scrub: Option<f32>,
}

pub(super) fn clock(seconds: f64) -> String {
    let secs = seconds as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

impl Transport {
    pub fn new(window: &mut Window, cx: &mut Context<Studio>) -> Self {
        let seek = cx.new(|_| SliderState::new().max(1000.).step(1.));
        let volume = cx.new(|_| SliderState::new().max(100.).step(1.));
        volume.update(cx, |slider, cx| slider.set_value(100., window, cx));
        cx.subscribe_in(&seek, window, |s, _, event: &SliderEvent, _, cx| {
            match event {
                SliderEvent::Change(SliderValue::Single(v)) => s.transport.scrub = Some(*v / 1000.),
                SliderEvent::Release(SliderValue::Single(v)) => {
                    s.transport.scrub = None;
                    s.seek_audio(*v / 1000., cx);
                }
                _ => {}
            }
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&volume, window, |s, _, event: &SliderEvent, _, cx| {
            if let SliderEvent::Change(SliderValue::Single(v))
            | SliderEvent::Release(SliderValue::Single(v)) = event
            {
                s.transport.gain = *v / 100.;
                s.transport.muted = false;
                s.update_gain();
                cx.notify();
            }
        })
        .detach();
        Self {
            wave: Wave::default(),
            seek,
            volume,
            gain: 1.,
            muted: false,
            scrub: None,
        }
    }

    pub fn cues(&self) -> &[subtitles::Cue] {
        &self.wave.cues
    }
    pub fn script(&self) -> Option<String> {
        self.wave.script.clone()
    }
    pub fn gain(&self) -> f32 {
        if self.muted { 0. } else { self.gain }
    }
}

impl Studio {
    pub(super) fn prepare_wave(&mut self, cx: &mut Context<Self>) {
        let path = if self.page == Page::Subtitles {
            self.video_wave_path()
        } else {
            self.store
                .as_ref()
                .zip(self.selected.as_ref())
                .map(|(s, t)| s.wav(t))
        };
        if self.transport.wave.path == path {
            return;
        }
        self.transport.scrub = None;
        self.transport.wave = Wave {
            path: path.clone(),
            ..Default::default()
        };
        let Some(path) = path else { return };
        let captions = self.selected.as_ref().is_some_and(|t| t.has_subtitles);
        let script = if self.page == Page::Subtitles {
            None
        } else {
            self.store
                .as_ref()
                .zip(self.selected.as_ref())
                .map(|(store, t)| {
                    if captions {
                        store.subtitle_file(t)
                    } else {
                        store.original_path(t)
                    }
                })
        };
        cx.spawn(async move |this, cx| {
            let source = path.clone();
            let (result, script, cues) = cx
                .background_executor()
                .spawn(async move {
                    let script = script.and_then(|path| std::fs::read_to_string(path).ok());
                    let cues = if captions {
                        script
                            .as_deref()
                            .and_then(|s| subtitles::parse(s).ok())
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    let script = script.filter(|_| cues.is_empty()).map(|text| {
                        let mut preview: String = text.chars().take(6000).collect();
                        if preview.len() < text.len() {
                            preview.push('…');
                        }
                        preview
                    });
                    let peaks = File::open(source)
                        .ok()
                        .and_then(|f| envelope(std::io::BufReader::new(f)).ok())
                        .unwrap_or_default();
                    (peaks, script, cues)
                })
                .await;
            {
                let _ = this.update(cx, |s, cx| {
                    if s.transport.wave.path.as_ref() == Some(&path) {
                        s.transport.wave.peaks = result;
                        s.transport.wave.script = script;
                        s.transport.wave.cues = cues;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn update_gain(&self) {
        for p in [self.playback.as_ref(), self.audition.preview()]
            .into_iter()
            .flatten()
        {
            p.sink.set_volume(self.transport.gain());
        }
        self.apply_video_volume();
    }

    pub(super) fn seek_audio(&mut self, fraction: f32, cx: &mut Context<Self>) {
        if self.audition.active() {
            if let Some(p) = self.audition.preview() {
                if let Err(e) = p
                    .sink
                    .try_seek(Duration::from_secs_f64(p.duration * fraction as f64))
                {
                    self.message = Some(e.to_string());
                }
            }
            return;
        }
        let Some((store, take)) = self.store.as_ref().zip(self.selected.as_ref()) else {
            return;
        };
        let target = Duration::from_secs_f64(take.duration.max(0.) * fraction as f64);
        // Live audio cannot seek, so switch to the saved file first.
        if self
            .playback
            .as_ref()
            .is_none_or(|p| p.live || p.sink.empty())
        {
            let paused = self.playback.as_ref().is_none_or(|p| p.sink.is_paused());
            match Playback::with_source_from_file(store.wav(take), true) {
                Ok(p) => {
                    p.sink.set_volume(self.transport.gain());
                    if !paused {
                        p.sink.play();
                    }
                    self.playback = Some(p);
                    self.watch_playback(cx);
                }
                Err(e) => {
                    self.message = Some(e.to_string());
                    return;
                }
            }
        }
        if let Some(p) = &self.playback {
            if let Err(e) = p.sink.try_seek(target) {
                self.message = Some(e.to_string());
            }
        }
    }

    pub(super) fn volume_controls(
        &self,
        compact: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = self.transport.gain() == 0.;
        let label = if muted {
            self.tr("Bật tiếng", "Unmute")
        } else {
            self.tr("Tắt tiếng", "Mute")
        };
        h_flex()
            .gap_1()
            .child(
                Button::new("monitor-mute")
                    .ghost()
                    .icon(if muted {
                        IconName::VolumeX
                    } else {
                        IconName::Volume2
                    })
                    .tooltip(label)
                    .accessibility_label(label)
                    .on_click(cx.listener(|s, _, window, cx| {
                        if s.transport.gain == 0. {
                            s.transport
                                .volume
                                .update(cx, |v, cx| v.set_value(100., window, cx));
                            s.transport.gain = 1.;
                            s.transport.muted = false;
                        } else {
                            s.transport.muted = !s.transport.muted;
                        }
                        s.update_gain();
                        cx.notify();
                    })),
            )
            .when(!compact, |row| {
                row.child(
                    div().w(px(68.)).child(
                        Slider::new(&self.transport.volume)
                            .accessibility_label(self.tr("Âm lượng", "Volume")),
                    ),
                )
            })
    }

    pub(super) fn waveform(
        &self,
        slider: &Entity<SliderState>,
        fraction: f32,
        enabled: bool,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let peaks = self
            .audition
            .preview()
            .filter(|_| self.page != Page::Subtitles)
            .map(|p| p.preview.clone())
            .unwrap_or_else(|| self.transport.wave.peaks.clone());
        let active = cx.theme().foreground;
        let idle = cx.theme().muted_foreground.opacity(0.46);
        let progress = fraction.clamp(0., 1.);
        div()
            .relative()
            .flex_1()
            .min_w(px(42.))
            .h(px(34.))
            .rounded_md()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        let bars = ((width / 4.5) as usize).clamp(1, BINS);
                        for i in 0..bars {
                            let start = i * peaks.len() / bars;
                            let end = (i + 1) * peaks.len() / bars;
                            let peak = peaks[start..end].iter().copied().fold(0., f32::max);
                            let h = 2. + peak * (height - 6.);
                            let x = (i as f32 + 0.5) / bars as f32;
                            let origin =
                                bounds.origin + point(px(x * width - 1.35), px((height - h) * 0.5));
                            window.paint_quad(
                                fill(
                                    Bounds::new(origin, size(px(2.7), px(h))),
                                    if x < progress { active } else { idle },
                                )
                                .corner_radii(px(1.35)),
                            );
                        }
                        if enabled {
                            let origin = bounds.origin + point(px(progress * (width - 1.)), px(1.));
                            window.paint_quad(fill(
                                Bounds::new(origin, size(px(1.5), px(height - 2.))),
                                active,
                            ));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .opacity(0.)
                    .child(
                        Slider::new(slider)
                            .disabled(!enabled)
                            .accessibility_label(self.tr("Vị trí phát", "Playback position")),
                    ),
            )
    }
}

pub(super) fn play_button(id: &'static str, playing: bool, preview: bool) -> Button {
    Button::new(id)
        .primary()
        .icon(if preview {
            IconName::Square
        } else if playing {
            IconName::Pause
        } else {
            IconName::Play
        })
        .w(px(34.))
        .h(px(34.))
        .rounded_full()
        .flex_shrink_0()
}

impl Studio {
    pub(super) fn audio_row(
        &self,
        label: &'static str,
        playing: bool,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let preview = self.audition.active();
        let player = if preview {
            self.audition.preview()
        } else {
            self.playback.as_ref()
        };
        let duration = if preview {
            player.map_or(0., |p| p.duration)
        } else {
            self.selected.as_ref().map_or(0., |t| t.duration)
        };
        let elapsed = player.map_or(0., |p| {
            if p.sink.empty() {
                duration
            } else {
                p.sink.get_pos().as_secs_f64().min(duration)
            }
        });
        let fraction = self.transport.scrub.unwrap_or_else(|| {
            if duration > 0. {
                (elapsed / duration) as f32
            } else {
                0.
            }
        });
        let compact = window.viewport_size().width < px(720.);
        let studio = cx.entity().downgrade();
        let captions = self.selected.as_ref().is_some_and(|t| t.has_subtitles);
        let export = Button::new("export")
            .outline()
            .dropdown_caret(true)
            .label(if self.mp3_exporting {
                self.tr("Đang xuất…", "Exporting…")
            } else {
                self.tr("Xuất file", "Export")
            })
            .disabled(
                self.deleting
                    || self.mp3_exporting
                    || self.selected.is_none()
                    || self.store.is_none()
                    || preview,
            )
            .dropdown_menu(move |mut menu, _, _| {
                for format in ["WAV", "MP3", "SRT"] {
                    if format == "SRT" && !captions {
                        continue;
                    }
                    let studio = studio.clone();
                    menu = menu.item(PopupMenuItem::new(format).on_click(move |_, _, cx| {
                        let _ = studio.update(cx, |s, cx| {
                            if format == "MP3" {
                                s.export_mp3(cx)
                            } else {
                                s.export(format == "SRT", cx)
                            }
                        });
                    }));
                }
                menu
            });
        if self.transport.scrub.is_none()
            && let SliderValue::Single(last) = self.transport.seek.read(cx).value()
            && (last - fraction * 1000.).abs() >= 0.5
        {
            self.transport.seek.update(cx, |slider, cx| {
                slider.set_value(fraction * 1000., window, cx)
            });
        }
        h_flex()
            .gap_3()
            .w_full()
            .child(
                play_button("play", playing, preview)
                    .disabled(!enabled)
                    .tooltip(label)
                    .accessibility_label(label)
                    .on_click(cx.listener(|s, _, _, cx| s.play(cx))),
            )
            .child(self.waveform(&self.transport.seek, fraction, enabled && duration > 0., cx))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "{} / {}",
                        clock(fraction as f64 * duration),
                        clock(duration)
                    )),
            )
            .child(export)
            .child(self.volume_controls(compact, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn peaks_follow_actual_audio_and_silence() {
        let mut buf = Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 24000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::new(&mut buf, spec).unwrap();
        for i in 0..BINS * 2 {
            wav.write_sample(if i == BINS + 1 { -32000i16 } else { 0 })
                .unwrap();
        }
        wav.finalize().unwrap();
        buf.set_position(0);
        let peaks = envelope(buf).unwrap();
        assert_eq!(peaks[BINS / 2], 1.);
        assert_eq!(peaks.iter().sum::<f32>(), 1.);
        assert_eq!(clock(427.24), "7:07");
    }
}
