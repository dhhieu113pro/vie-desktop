//! Short, transient demos for individual local presets.
use super::*;
use gpui_kit::assets::IconName;
use std::sync::atomic::Ordering::Acquire;
use voice_catalog::VoiceRow;

#[derive(Default)]
pub(super) struct Audition {
    pending: Option<Pending>,
    playing: Option<Playing>,
    error: Option<String>,
}

struct Pending {
    voice: &'static str,
    name: &'static str,
    cancelled: Arc<AtomicBool>,
}

struct Playing {
    voice: &'static str,
    name: &'static str,
    playback: Playback,
    token: Arc<AtomicBool>,
}

impl Audition {
    pub(super) fn preview(&self) -> Option<&Playback> {
        self.playing.as_ref().map(|v| &v.playback)
    }
    fn loading(&self) -> Option<&Pending> {
        self.pending
            .as_ref()
            .filter(|item| !item.cancelled.load(Acquire))
    }

    pub(super) fn active(&self) -> bool {
        self.loading().is_some() || self.playing.is_some()
    }

    pub(super) fn stop(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancelled.store(true, Ordering::Release);
        }
        self.playing = None;
        self.error = None;
    }

    fn finish(&mut self, token: &Arc<AtomicBool>) -> Option<Pending> {
        if !self
            .pending
            .as_ref()
            .is_some_and(|item| Arc::ptr_eq(&item.cancelled, token))
        {
            return None;
        }
        let item = self.pending.take()?;
        (!item.cancelled.load(Acquire)).then_some(item)
    }
}

impl Studio {
    pub(super) fn audition_button(&self, voice: VoiceRow, cx: &mut Context<Self>) -> Button {
        let id = voice.voice.id;
        let loading = self.audition.loading().is_some_and(|item| item.voice == id);
        let playing = self
            .audition
            .playing
            .as_ref()
            .is_some_and(|item| item.voice == id);
        let (icon, label) = if loading {
            (
                IconName::Loader,
                self.tr("Hủy tạo giọng mẫu", "Cancel voice preview"),
            )
        } else if playing {
            (
                IconName::Square,
                self.tr("Dừng giọng mẫu", "Stop voice preview"),
            )
        } else if self.worker.is_none() {
            (
                IconName::Play,
                self.tr("Không thể tạo giọng mẫu", "Voice preview unavailable"),
            )
        } else {
            (IconName::Play, self.tr("Nghe giọng mẫu", "Preview voice"))
        };
        Button::new(SharedString::from(format!("audition-{id}")))
            .ghost()
            .icon(icon)
            .w(px(34.))
            .h(px(40.))
            .flex_shrink_0()
            .accessibility_label(format!("{label}: {}", voice.name))
            .tooltip(label)
            .disabled(
                !loading
                    && !playing
                    && (self.busy || self.worker.is_none() || self.audition.pending.is_some()),
            )
            .on_click(cx.listener(move |state, _, _, cx| state.audition_voice(voice, cx)))
    }

    pub(super) fn audition_detail(&self) -> Option<String> {
        if let Some(item) = self.audition.loading() {
            Some(format!(
                "{} {}",
                self.tr("Đang tạo giọng mẫu:", "Preparing preview:"),
                item.name
            ))
        } else {
            self.audition.playing.as_ref().map(|item| {
                format!(
                    "{} {}",
                    self.tr("Đang nghe giọng mẫu:", "Previewing voice:"),
                    item.name
                )
            })
        }
    }

    pub(super) fn audition_error(&self) -> Option<&str> {
        self.audition.error.as_deref()
    }

    fn audition_voice(&mut self, voice: VoiceRow, cx: &mut Context<Self>) {
        let id = voice.voice.id;
        if self.audition.loading().is_some_and(|item| item.voice == id)
            || self
                .audition
                .playing
                .as_ref()
                .is_some_and(|item| item.voice == id)
        {
            self.audition.stop();
            cx.notify();
            return;
        }
        if self.busy || self.audition.pending.is_some() || self.page != Page::Studio {
            return;
        }
        self.start_preview(
            id,
            voice.name,
            request(self.engine, self.language, voice, self.english),
            1.,
            cx,
        );
    }

    pub(super) fn play_clone_sample(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.audition.stop();
        let (tx, rx) = futures_channel::oneshot::channel();
        let _ = tx.send(Ok(bytes));
        self.await_demo(
            "reference",
            self.tr("Đoạn mẫu", "Reference"),
            rx,
            Arc::new(AtomicBool::new(false)),
            1.,
            cx,
        );
    }

    pub(super) fn start_preview(
        &mut self,
        id: &'static str,
        name: &'static str,
        req: Request,
        speed: f32,
        cx: &mut Context<Self>,
    ) {
        self.audition.stop();
        let cancel = Arc::new(AtomicBool::new(false));
        let receiver = self
            .worker
            .as_ref()
            .ok_or_else(|| anyhow!("No synthesis worker"))
            .and_then(|worker| worker.audition(req, cancel.clone()));
        let receiver = match receiver {
            Ok(receiver) => receiver,
            Err(error) => {
                self.set_audition_error(error, cx);
                return;
            }
        };
        self.await_demo(id, name, receiver, cancel, speed, cx);
    }
    fn await_demo(
        &mut self,
        id: &'static str,
        name: &'static str,
        receiver: futures_channel::oneshot::Receiver<Result<Vec<u8>>>,
        cancel: Arc<AtomicBool>,
        speed: f32,
        cx: &mut Context<Self>,
    ) {
        let page = self.page;
        let tracking = if id == "clone-preview" {
            let control = Arc::new(generation::Control::default());
            let text = self.clone_ui.text.read(cx).value().to_string();
            self.begin_generation(
                control.clone(),
                &text,
                format!("{name} · {speed:.2}×"),
                true,
                cx,
            );
            Some(control)
        } else {
            None
        };
        self.audition.error = None;
        self.audition.pending = Some(Pending {
            voice: id,
            name,
            cancelled: cancel.clone(),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = receiver
                .await
                .map_err(|_| anyhow!("The synthesis worker stopped"))
                .and_then(|result| result);
            let result = if (speed - 1.).abs() > 0.001 {
                cx.background_executor()
                    .spawn(async move { crate::clone_audio::tempo(result?, speed) })
                    .await
            } else {
                result
            };
            let playing = this
                .update(cx, |state, cx| {
                    if tracking.as_ref().is_some_and(|token| {
                        state
                            .generation
                            .as_ref()
                            .is_some_and(|g| Arc::ptr_eq(token, &g.control))
                    }) {
                        state.generation = None;
                    }
                    let item = state.audition.finish(&cancel);
                    cx.notify();
                    let Some(item) = item else {
                        return false;
                    };
                    if state.busy || state.page != page {
                        return false;
                    }
                    match result.and_then(|wav| Playback::from_wav(wav)) {
                        Ok(playback) => {
                            if let Some(take) = &state.playback {
                                take.sink.pause();
                            }
                            playback.sink.set_volume(state.transport.gain());
                            playback.sink.play();
                            state.audition.playing = Some(Playing {
                                voice: item.voice,
                                name: item.name,
                                playback,
                                token: cancel.clone(),
                            });
                            true
                        }
                        Err(error) => {
                            state.set_audition_error(error, cx);
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !playing {
                return;
            }
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let done = this.update(cx, |state, cx| {
                    if let Some(item) = &state.audition.playing {
                        cx.notify();
                        // Superseded or stopped playback is never cleared by an old watcher.
                        if state.audition_token_matches(&cancel) && item.playback.sink.empty() {
                            state.audition.playing = None;
                            cx.notify();
                        }
                    }
                    !state.audition_token_matches(&cancel)
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }

    fn audition_token_matches(&self, token: &Arc<AtomicBool>) -> bool {
        self.audition
            .playing
            .as_ref()
            .is_some_and(|item| Arc::ptr_eq(&item.token, token))
    }

    fn set_audition_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.audition.error = Some(format!(
            "{} {error:#}",
            self.tr("Giọng mẫu không khả dụng:", "Preview unavailable:")
        ));
        cx.notify();
    }
}

fn request(engine: Engine, language: &'static str, voice: VoiceRow, english: bool) -> Request {
    let language = voice
        .fixed_language
        .unwrap_or_else(|| match (language, english) {
            ("auto", true) => "en",
            ("auto", false) => "vi",
            _ => language,
        });
    Request {
        engine,
        voice: voice.voice.id.into(),
        language: Some(language.into()),
        speed: 1.0,
        text: phrase(language).into(),
    }
}

fn phrase(language: &str) -> &'static str {
    match language {
        "vi" => "Xin chào! Đây là giọng đọc mẫu của Vie Studio.",
        "en" | "en-us" | "en-gb" => "Hello! This is a voice preview from Vie Studio.",
        "ja" => "こんにちは。これは Vie Studio の音声サンプルです。",
        "ko" => "안녕하세요. Vie Studio의 음성 샘플입니다.",
        "fr" => "Bonjour ! Voici un exemple de voix de Vie Studio.",
        "de" => "Hallo! Das ist eine Stimmprobe von Vie Studio.",
        "es" => "¡Hola! Esta es una muestra de voz de Vie Studio.",
        "pt" => "Olá! Esta é uma amostra de voz do Vie Studio.",
        "it" => "Ciao! Questo è un esempio di voce di Vie Studio.",
        "ru" => "Здравствуйте! Это пример озвучки от Vie Studio.",
        "id" => "Halo! Ini contoh suara dari Vie Studio.",
        "hi" => "नमस्ते! यह Vie Studio की आवाज़ का एक नमूना है।",
        "ar" => "مرحبًا! هذه عينة صوتية من Vie Studio.",
        "tr" => "Merhaba! Bu, Vie Studio'dan bir ses örneği.",
        "nl" => "Hallo! Dit is een stemvoorbeeld van Vie Studio.",
        "pl" => "Cześć! To próbka głosu z Vie Studio.",
        "uk" => "Вітаю! Це зразок голосу від Vie Studio.",
        "sv" => "Hej! Här är ett röstprov från Vie Studio.",
        "da" => "Hej! Her er en stemmeprøve fra Vie Studio.",
        "fi" => "Hei! Tässä on ääninäyte Vie Studiosta.",
        "el" => "Γεια σας! Αυτό είναι ένα δείγμα φωνής από το Vie Studio.",
        "cs" => "Dobrý den! Toto je ukázka hlasu z Vie Studio.",
        "sk" => "Dobrý deň! Toto je ukážka hlasu z Vie Studio.",
        "hu" => "Szia! Ez a Vie Studio hangmintája.",
        "ro" => "Bună! Aceasta este o mostră de voce din Vie Studio.",
        "bg" => "Здравейте! Това е гласова проба от Vie Studio.",
        "hr" => "Bok! Ovo je primjer glasa iz Vie Studija.",
        "sl" => "Živjo! To je glasovni vzorec iz Vie Studia.",
        "et" => "Tere! See on Vie Studio häälenäidis.",
        "lv" => "Sveiki! Šis ir Vie Studio balss paraugs.",
        "lt" => "Sveiki! Tai „Vie Studio“ balso pavyzdys.",
        _ => "Hello! This is a voice preview from Vie Studio.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn tests_each_supported_locale_and_preserves_the_auditioned_voice() {
        for engine in Engine::ALL {
            for language in engine.languages() {
                for voice in voice_catalog::visible(
                    engine,
                    language.code,
                    voice_catalog::VoiceFilter::All,
                    "",
                ) {
                    let demo = request(engine, language.code, voice, false);
                    assert_eq!(demo.voice, voice.voice.id);
                    assert_eq!(demo.speed, 1.0);
                    assert_ne!(demo.language.as_deref(), Some("auto"));
                    assert!(demo.validate().is_ok(), "{demo:?}");
                    if !demo.language.as_deref().unwrap_or("").starts_with("en") {
                        assert_ne!(demo.text, phrase("en"));
                    }
                }
            }
        }
    }

    #[::core::prelude::v1::test]
    fn cancelled_preview_is_drained_without_replacing_a_new_preview() {
        let mut audition = Audition::default();
        let a = Arc::new(AtomicBool::new(false));
        let stale = Arc::new(AtomicBool::new(false));
        audition.pending = Some(Pending {
            voice: "test",
            name: "Test",
            cancelled: a.clone(),
        });
        assert!(audition.active());
        assert!(audition.finish(&stale).is_none());
        assert!(audition.active());
        audition.stop();
        assert!(!audition.active());
        assert!(a.load(Acquire));
        assert!(audition.finish(&a).is_none());
        assert!(audition.pending.is_none());
    }
}
