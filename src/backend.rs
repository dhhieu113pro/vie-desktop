//! Local, synchronous synthesis adapter. Own one Backend on a dedicated worker;
//! never load models or run inference on the GUI thread.

use anyhow::{Context as _, Result, anyhow, bail};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::io::Cursor;
use std::path::PathBuf;
use vie_core::{OrtEnv, kokoro, supertonic, vieneu};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Turbo,
    Kokoro,
    Supertonic,
}

#[derive(Clone, Copy, Debug)]
pub struct Voice {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Language {
    pub code: &'static str,
    pub label: &'static str,
}

const TURBO_VOICES: &[Voice] = &[
    Voice {
        id: "ngoc_huyen",
        label: "Ngọc Huyền",
    },
    Voice {
        id: "minh_quan_pro",
        label: "Hải Đăng",
    },
    Voice {
        id: "mai_anh",
        label: "Mai Anh",
    },
    Voice {
        id: "ngoc_linh",
        label: "Ngọc Linh",
    },
    Voice {
        id: "my_duyen",
        label: "Mỹ Duyên",
    },
    Voice {
        id: "anh_khoi",
        label: "Thiện Minh",
    },
    Voice {
        id: "doan_trang",
        label: "Đoan Trang",
    },
    Voice {
        id: "duc_tri",
        label: "Đức Trí",
    },
    Voice {
        id: "kim_thanh",
        label: "Kim Thanh",
    },
    Voice {
        id: "manh_dung",
        label: "Quốc Tuấn",
    },
    Voice {
        id: "minh_duc",
        label: "Minh Đức",
    },
    Voice {
        id: "minh_triet",
        label: "Minh Triết",
    },
    Voice {
        id: "ngoc_tran",
        label: "Ngọc Trân",
    },
    Voice {
        id: "pham_tuyen",
        label: "Phạm Tuyên",
    },
    Voice {
        id: "quang_son",
        label: "Quang Sơn",
    },
    Voice {
        id: "quynh_anh",
        label: "Quỳnh Anh",
    },
    Voice {
        id: "thai_son",
        label: "Thái Sơn",
    },
    Voice {
        id: "thanh_binh",
        label: "Thanh Bình",
    },
    Voice {
        id: "thien_tam_duc",
        label: "Thiền Tâm Đức",
    },
    Voice {
        id: "thuc_doan",
        label: "Thục Đoan",
    },
    Voice {
        id: "thuy_dung",
        label: "Thùy Dung",
    },
    Voice {
        id: "truc_ly",
        label: "Trúc Ly",
    },
    Voice {
        id: "xuan_vinh",
        label: "Xuân Vĩnh",
    },
    Voice {
        id: "adam",
        label: "Adam",
    },
    Voice {
        id: "adam_bua",
        label: "Adam bựa",
    },
];

const KOKORO_VOICES: &[Voice] = &[
    Voice {
        id: "af_heart",
        label: "Heart · US",
    },
    Voice {
        id: "af_alloy",
        label: "Alloy · US",
    },
    Voice {
        id: "af_aoede",
        label: "Aoede · US",
    },
    Voice {
        id: "af_bella",
        label: "Bella · US",
    },
    Voice {
        id: "af_jessica",
        label: "Jessica · US",
    },
    Voice {
        id: "af_kore",
        label: "Kore · US",
    },
    Voice {
        id: "af_nicole",
        label: "Nicole · US",
    },
    Voice {
        id: "af_nova",
        label: "Nova · US",
    },
    Voice {
        id: "af_river",
        label: "River · US",
    },
    Voice {
        id: "af_sarah",
        label: "Sarah · US",
    },
    Voice {
        id: "af_sky",
        label: "Sky · US",
    },
    Voice {
        id: "am_adam",
        label: "Adam · US",
    },
    Voice {
        id: "am_echo",
        label: "Echo · US",
    },
    Voice {
        id: "am_eric",
        label: "Eric · US",
    },
    Voice {
        id: "am_fenrir",
        label: "Fenrir · US",
    },
    Voice {
        id: "am_liam",
        label: "Liam · US",
    },
    Voice {
        id: "am_michael",
        label: "Michael · US",
    },
    Voice {
        id: "am_onyx",
        label: "Onyx · US",
    },
    Voice {
        id: "am_puck",
        label: "Puck · US",
    },
    Voice {
        id: "am_santa",
        label: "Santa · US",
    },
    Voice {
        id: "bf_alice",
        label: "Alice · UK",
    },
    Voice {
        id: "bf_emma",
        label: "Emma · UK",
    },
    Voice {
        id: "bf_isabella",
        label: "Isabella · UK",
    },
    Voice {
        id: "bf_lily",
        label: "Lily · UK",
    },
    Voice {
        id: "bm_daniel",
        label: "Daniel · UK",
    },
    Voice {
        id: "bm_fable",
        label: "Fable · UK",
    },
    Voice {
        id: "bm_george",
        label: "George · UK",
    },
    Voice {
        id: "bm_lewis",
        label: "Lewis · UK",
    },
    Voice {
        id: "ef_dora",
        label: "Dora · ES",
    },
    Voice {
        id: "em_alex",
        label: "Alex · ES",
    },
    Voice {
        id: "em_santa",
        label: "Santa · ES",
    },
];

const SUPERTONIC_VOICES: &[Voice] = &[
    Voice {
        id: "F1",
        label: "F1",
    },
    Voice {
        id: "F2",
        label: "F2",
    },
    Voice {
        id: "F3",
        label: "F3",
    },
    Voice {
        id: "F4",
        label: "F4",
    },
    Voice {
        id: "F5",
        label: "F5",
    },
    Voice {
        id: "M1",
        label: "M1",
    },
    Voice {
        id: "M2",
        label: "M2",
    },
    Voice {
        id: "M3",
        label: "M3",
    },
    Voice {
        id: "M4",
        label: "M4",
    },
    Voice {
        id: "M5",
        label: "M5",
    },
];

const TURBO_LANGUAGES: &[Language] = &[Language {
    code: "vi",
    label: "Tiếng Việt",
}];

const KOKORO_LANGUAGES: &[Language] = &[
    Language {
        code: "auto",
        label: "Auto",
    },
    Language {
        code: "en-us",
        label: "English (US)",
    },
    Language {
        code: "en-gb",
        label: "English (UK)",
    },
    Language {
        code: "es",
        label: "Español",
    },
];

const SUPERTONIC_LANGUAGES: &[Language] = &[
    Language {
        code: "auto",
        label: "Auto",
    },
    Language {
        code: "vi",
        label: "Tiếng Việt",
    },
    Language {
        code: "en",
        label: "English",
    },
    Language {
        code: "ja",
        label: "日本語",
    },
    Language {
        code: "ko",
        label: "한국어",
    },
    Language {
        code: "fr",
        label: "Français",
    },
    Language {
        code: "de",
        label: "Deutsch",
    },
    Language {
        code: "es",
        label: "Español",
    },
    Language {
        code: "pt",
        label: "Português",
    },
    Language {
        code: "it",
        label: "Italiano",
    },
    Language {
        code: "ru",
        label: "Русский",
    },
    Language {
        code: "id",
        label: "Bahasa Indonesia",
    },
    Language {
        code: "hi",
        label: "हिन्दी",
    },
    Language {
        code: "ar",
        label: "العربية",
    },
    Language {
        code: "tr",
        label: "Türkçe",
    },
    Language {
        code: "nl",
        label: "Nederlands",
    },
    Language {
        code: "pl",
        label: "Polski",
    },
    Language {
        code: "uk",
        label: "Українська",
    },
    Language {
        code: "sv",
        label: "Svenska",
    },
    Language {
        code: "da",
        label: "Dansk",
    },
    Language {
        code: "fi",
        label: "Suomi",
    },
    Language {
        code: "el",
        label: "Ελληνικά",
    },
    Language {
        code: "cs",
        label: "Čeština",
    },
    Language {
        code: "sk",
        label: "Slovenčina",
    },
    Language {
        code: "hu",
        label: "Magyar",
    },
    Language {
        code: "ro",
        label: "Română",
    },
    Language {
        code: "bg",
        label: "Български",
    },
    Language {
        code: "hr",
        label: "Hrvatski",
    },
    Language {
        code: "sl",
        label: "Slovenščina",
    },
    Language {
        code: "et",
        label: "Eesti",
    },
    Language {
        code: "lv",
        label: "Latviešu",
    },
    Language {
        code: "lt",
        label: "Lietuvių",
    },
];

impl Engine {
    pub const ALL: [Self; 3] = [Self::Turbo, Self::Kokoro, Self::Supertonic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Turbo => "VieNeu Turbo",
            Self::Kokoro => "Kokoro",
            Self::Supertonic => "Supertonic 3",
        }
    }

    pub fn voices(self) -> &'static [Voice] {
        match self {
            Self::Turbo => TURBO_VOICES,
            Self::Kokoro => KOKORO_VOICES,
            Self::Supertonic => SUPERTONIC_VOICES,
        }
    }

    pub fn languages(self) -> &'static [Language] {
        match self {
            Self::Turbo => TURBO_LANGUAGES,
            Self::Kokoro => KOKORO_LANGUAGES,
            Self::Supertonic => SUPERTONIC_LANGUAGES,
        }
    }

    pub fn default_voice(self) -> &'static str {
        self.voices()[0].id
    }

    pub fn default_language(self) -> &'static str {
        self.languages()[0].code
    }

    pub fn supports_speed(self) -> bool {
        self != Self::Turbo
    }

    pub(crate) fn model_id(self) -> &'static str {
        match self {
            Self::Turbo => "vieneu-turbo",
            Self::Kokoro => "kokoro",
            Self::Supertonic => "supertonic-3",
        }
    }

    pub fn smoke_request(self) -> Request {
        let (language, text) = match self {
            Self::Kokoro => ("en-us", "Hello from Vie Studio."),
            Self::Turbo | Self::Supertonic => ("vi", "Xin chào, đây là giọng nói từ Vie Studio."),
        };
        Request {
            engine: self,
            voice: self.default_voice().into(),
            language: Some(language.into()),
            speed: 1.,
            text: text.into(),
        }
    }

    pub(crate) fn required_model_file(self) -> &'static str {
        match self {
            Self::Turbo => "vieneu_turbo/config.json",
            Self::Kokoro => "kokoro/onnx/model.onnx",
            Self::Supertonic => "supertonic/onnx/tts.json",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub engine: Engine,
    pub voice: String,
    pub language: Option<String>,
    pub speed: f32,
    pub text: String,
}

impl Request {
    pub fn validate(&self) -> Result<()> {
        if self.text.trim().is_empty() {
            bail!("Enter some text to generate audio.");
        }
        let custom = self.engine == Engine::Turbo && crate::custom_voices::is_id(&self.voice);
        if !custom
            && !self
                .engine
                .voices()
                .iter()
                .any(|voice| voice.id == self.voice)
        {
            bail!("Choose a preset voice for {}.", self.engine.label());
        }
        if let Some(language) = self.language.as_deref() {
            if !self
                .engine
                .languages()
                .iter()
                .any(|option| option.code == language)
            {
                bail!("Choose a language supported by {}.", self.engine.label());
            }
        }
        if !self.speed.is_finite() || !(0.5..=2.0).contains(&self.speed) {
            bail!("Speech speed must be between 0.5× and 2×.");
        }
        if !self.engine.supports_speed() && (self.speed - 1.0).abs() > f32::EPSILON {
            bail!("VieNeu Turbo supports 1× synthesis speed.");
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Artifact {
    pub wav: Vec<u8>,
    pub duration_seconds: f64,
    pub sample_rate: u32,
}

// On an i7-12700H under WSL, 8 or more threads were too slow to read aloud live.
const TURBO_THREADS: usize = 4;

enum LoadedEngine {
    Turbo(Box<vieneu::engine::Engine>),
    Kokoro(Box<kokoro::KokoroEngine>),
    Supertonic(Box<supertonic::SupertonicEngine>),
}

impl LoadedEngine {
    fn kind(&self) -> Engine {
        match self {
            Self::Turbo(_) => Engine::Turbo,
            Self::Kokoro(_) => Engine::Kokoro,
            Self::Supertonic(_) => Engine::Supertonic,
        }
    }
}

// Vie's pinned core creates the shared environment but does not expose a
// telemetry setting. Opt out before creating any model session. ORT's C API
// documents this call as disabling platform telemetry on supported builds.
pub(crate) fn local_runtime() -> Result<OrtEnv> {
    use ort::AsPointer as _;
    static LOCAL: std::sync::OnceLock<Result<OrtEnv, String>> = std::sync::OnceLock::new();
    LOCAL
        .get_or_init(|| {
            let runtime = OrtEnv::from_env()?;
            // SAFETY: env is the live ORT handle from the same pinned crate and
            // dynamic library as the function table. The status conversion owns
            // and releases a non-null error status; it never owns the env.
            unsafe {
                ort::Error::result_from_status((ort::api().DisableTelemetryEvents)(
                    runtime.environment().ptr(),
                ))
            }
            .map_err(|error| format!("Disable ONNX Runtime telemetry: {error}"))?;
            Ok(runtime)
        })
        .clone()
        .map_err(anyhow::Error::msg)
}

pub fn using_cuda() -> bool {
    OrtEnv::gpu_enabled()
}

pub fn select_cuda(enabled: bool) -> Result<bool> {
    if enabled {
        let runtime = local_runtime().context("Could not load the ONNX Runtime library")?;
        anyhow::ensure!(
            OrtEnv::gpu_available(),
            "The loaded ONNX Runtime library has no CUDA provider. Point ORT_DYLIB_PATH at a CUDA-enabled ONNX Runtime and restart Vie Voices."
        );
        ort::session::builder::SessionBuilder::new(runtime.environment())?
            .with_execution_providers([ort::ep::CUDA::default().build().error_on_failure()])
            .map_err(|error| anyhow!("Could not initialize the CUDA provider: {error}"))?;
    }
    let changed = OrtEnv::gpu_enabled() != enabled;
    OrtEnv::set_gpu(enabled);
    Ok(changed)
}

pub struct Backend {
    roots: crate::models::Roots,
    data_root: PathBuf,
    loaded_root: Option<PathBuf>,
    loaded_revisions: Option<([u8; 32], [u8; 32])>,
    // Cache only the currently selected model to cap process memory usage.
    loaded: Option<LoadedEngine>,
}

impl Backend {
    pub fn from_env() -> Result<Self> {
        let data = crate::studio::TakeStore::open()?;
        Ok(Self {
            roots: crate::models::Roots::from_env(data.root().to_owned())?,
            data_root: data.root().to_owned(),
            loaded_root: None,
            loaded_revisions: None,
            loaded: None,
        })
    }

    pub fn enroll_turbo(
        &mut self,
        reference: &std::path::Path,
        name: &str,
        denoise: bool,
        control: &crate::generation::Control,
    ) -> Result<crate::custom_voices::Voice> {
        anyhow::ensure!(!control.stopped(), "Stopped");
        let (source, models) = self.roots.resolve(Engine::Turbo);
        if source == crate::models::Source::Missing {
            bail!("Install VieNeu Turbo in Setup before creating a custom voice.");
        }
        let (audio, sample_rate) = crate::custom_voices::read_reference(reference)?;
        let revisions = Self::installed_revisions(source, &models);
        let pack = if self.loaded_root.as_ref() == Some(&models)
            && self.loaded_revisions == revisions
            && let Some(LoadedEngine::Turbo(engine)) = &self.loaded
        {
            engine.enroll(&audio, sample_rate, denoise)
        } else {
            self.loaded = None;
            self.loaded_root = None;
            let ort = local_runtime()?;
            let inventory = vieneu::Inventory::from_models_dir(&models.join("vieneu_turbo"))
                .map_err(anyhow::Error::msg)?;
            let mut assets = vieneu::enroll::load_assets(&inventory, &ort)
                .map_err(anyhow::Error::msg)
                .context("Load Turbo enrollment models")?;
            vieneu::enroll::enroll_clip(&inventory, &mut assets, &audio, sample_rate, denoise)
        }
        .map_err(anyhow::Error::msg)?;
        control.begin_save()?;
        crate::custom_voices::save(&self.data_root, name, pack)
    }

    fn installed_revisions(
        source: crate::models::Source,
        root: &std::path::Path,
    ) -> Option<([u8; 32], [u8; 32])> {
        if source != crate::models::Source::Installed {
            return None;
        }
        crate::models::replay_revisions(root)
    }

    pub(crate) fn replay_revisions(&self, request: &Request) -> Option<([u8; 32], [u8; 32])> {
        let (source, root) = self.roots.resolve(request.engine);
        let (model, presets) = Self::installed_revisions(source, &root)?;
        let voice =
            if request.engine == Engine::Turbo && crate::custom_voices::is_id(&request.voice) {
                crate::custom_voices::revision(&self.data_root, &request.voice).ok()?
            } else {
                presets
            };
        Some((model, voice))
    }

    pub fn synthesize(&mut self, request: Request) -> Result<Artifact> {
        Ok(self.synthesize_live(request, None)?.0)
    }

    /// Like `synthesize`, also sending audio to `live` as it is generated. The
    /// flag is false when this request cannot stream, and nothing was sent.
    pub fn synthesize_live(
        &mut self,
        request: Request,
        live: Option<&std::sync::mpsc::Sender<Vec<f32>>>,
    ) -> Result<(Artifact, bool)> {
        request.validate()?;
        let (source, models_root) = self.roots.resolve(request.engine);
        if source == crate::models::Source::Missing {
            bail!(
                "{} model not found at {}. Use Setup to install it or point VIE_MODELS_DIR at a model directory.",
                request.engine.label(),
                models_root.display()
            );
        }
        let revisions = Self::installed_revisions(source, &models_root);
        if self.loaded_revisions != revisions
            || self.loaded.as_ref().map(LoadedEngine::kind) != Some(request.engine)
            || self.loaded_root.as_ref() != Some(&models_root)
        {
            self.loaded = None;
            self.loaded_root = None;
            let ort = local_runtime().context(
                "Initialize ONNX Runtime (set ORT_DYLIB_PATH to a compatible shared library before launching Vie)",
            )?;
            let loaded = match request.engine {
                Engine::Turbo => vieneu::engine::Engine::load_with_ort(
                    &models_root,
                    ort.with_cpu_threads(TURBO_THREADS),
                )
                .map(|engine| LoadedEngine::Turbo(Box::new(engine))),
                Engine::Kokoro => kokoro::KokoroEngine::load(&models_root.join("kokoro"), &ort)
                    .map(|engine| LoadedEngine::Kokoro(Box::new(engine))),
                Engine::Supertonic => {
                    supertonic::SupertonicEngine::load(&models_root.join("supertonic"), &ort)
                        .map(|engine| LoadedEngine::Supertonic(Box::new(engine)))
                }
            }
            .map_err(anyhow::Error::msg)
            .with_context(|| {
                format!(
                    "Load {} from {}",
                    request.engine.label(),
                    models_root.display()
                )
            })?;
            self.loaded = Some(loaded);
            self.loaded_root = Some(models_root.clone());
            self.loaded_revisions = revisions;
        }

        let language = request.language.as_deref().filter(|code| *code != "auto");
        let text = request.text.trim();
        let voice = request.voice.as_str();
        // Streaming needs a preset Turbo voice and the streaming decoder.
        let live = live.filter(|_| {
            request.engine == Engine::Turbo
                && !crate::custom_voices::is_id(voice)
                && models_root
                    .join("moss_onnx/moss_audio_tokenizer_decode_step.onnx")
                    .exists()
        });
        let mut parts = 0;
        let (pcm, sample_rate) = match self.loaded.as_mut() {
            Some(LoadedEngine::Turbo(engine)) => {
                let rate = vieneu::engine::EngineKind::Turbo.sample_rate();
                let pcm = with_pauses(text, rate, |part| {
                    if let Some(live) = live {
                        // A closed receiver means playback stopped; keep
                        // generating so the take is still saved.
                        if parts > 0 {
                            let _ = live.send(vec![0.0; rate as usize]);
                        }
                        parts += 1;
                        let mut pcm = Vec::new();
                        engine
                            .stream(part, voice, &models_root, |chunk| {
                                pcm.extend_from_slice(chunk);
                                let _ = live.send(chunk.to_vec());
                                Ok(())
                            })
                            .map_err(anyhow::Error::msg)?;
                        return Ok(pcm);
                    }
                    let (pcm, _) = if crate::custom_voices::is_id(voice) {
                        let pack = crate::custom_voices::load(&self.data_root, voice)?;
                        engine.synthesize_pack(part, pack)
                    } else {
                        engine.synthesize(part, voice, &models_root)
                    }
                    .map_err(anyhow::Error::msg)?;
                    Ok(pcm)
                })?;
                (pcm, rate)
            }
            Some(LoadedEngine::Kokoro(engine)) => (
                engine
                    .synthesize(text, Some(voice), language, request.speed)
                    .map_err(anyhow::Error::msg)?,
                engine.sample_rate(),
            ),
            Some(LoadedEngine::Supertonic(engine)) => (
                engine
                    .synthesize(text, Some(voice), language, request.speed, 20_251_021)
                    .map_err(anyhow::Error::msg)?,
                engine.sample_rate(),
            ),
            None => return Err(anyhow!("No synthesis engine loaded.")),
        };
        Ok((encode_wav(&pcm, sample_rate)?, live.is_some()))
    }
}

fn with_pauses(
    text: &str,
    rate: u32,
    mut synthesize: impl FnMut(&str) -> Result<Vec<f32>>,
) -> Result<Vec<f32>> {
    let mut audio = Vec::new();
    if text.matches("[nghỉ 1s]").count() > 120 {
        bail!("Too many pauses in one recording.");
    }
    for (i, part) in text.split("[nghỉ 1s]").enumerate() {
        if i > 0 {
            audio.resize(audio.len() + rate as usize, 0.);
        }
        if !part.trim().is_empty() {
            audio.extend(synthesize(part.trim())?);
        }
    }
    Ok(audio)
}

#[test]
fn explicit_pause_is_silence_not_spoken() {
    let audio = with_pauses("A [nghỉ 1s] B", 3, |s| {
        Ok(vec![if s == "A" { 1. } else { 2. }])
    })
    .unwrap();
    assert_eq!(audio, [1., 0., 0., 0., 2.]);
}

pub(super) fn encode_wav(samples: &[f32], sample_rate: u32) -> Result<Artifact> {
    if samples.is_empty() || sample_rate == 0 {
        bail!("The engine returned no usable audio.");
    }
    let mut bytes = Cursor::new(Vec::new());
    {
        let mut writer = WavWriter::new(
            &mut bytes,
            WavSpec {
                channels: 1,
                sample_rate,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
        )?;
        for sample in samples {
            let sample = if sample.is_finite() { *sample } else { 0.0 };
            let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round();
            writer.write_sample(value as i16)?;
        }
        writer.finalize()?;
    }
    Ok(Artifact {
        wav: bytes.into_inner(),
        duration_seconds: samples.len() as f64 / f64::from(sample_rate),
        sample_rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::WavReader;

    #[test]
    fn smoke_requests_use_supported_preset_voices_and_languages() {
        for engine in Engine::ALL {
            let request = engine.smoke_request();
            assert!(request.validate().is_ok(), "{engine:?}");
            assert_eq!(request.engine, engine);
        }
    }

    #[test]
    fn exported_audio_is_mono_pcm_with_the_model_rate() {
        let artifact = encode_wav(&[-2.0, 0.5, f32::NAN, 2.0], 4).unwrap();
        assert_eq!(artifact.duration_seconds, 1.0);
        assert_eq!(artifact.sample_rate, 4);
        let mut reader = WavReader::new(Cursor::new(artifact.wav)).unwrap();
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().bits_per_sample, 16);
        assert_eq!(reader.spec().sample_rate, 4);
        assert_eq!(
            reader
                .samples::<i16>()
                .map(|sample| sample.unwrap())
                .collect::<Vec<_>>(),
            [-32767, 16384, 0, 32767]
        );
    }

    #[test]
    fn validates_engine_capabilities_and_rejects_non_preset_voice_paths() {
        let mut request = Request {
            engine: Engine::Turbo,
            voice: Engine::Turbo.default_voice().to_owned(),
            language: Some("vi".to_owned()),
            speed: 1.0,
            text: "Xin chào".to_owned(),
        };
        assert!(request.validate().is_ok());
        request.voice = "../custom-voice".to_owned();
        assert!(request.validate().is_err());
        request.voice = Engine::Turbo.default_voice().to_owned();
        request.speed = 1.5;
        assert!(request.validate().is_err());
        request.speed = 1.0;
        request.language = Some("en".to_owned());
        assert!(request.validate().is_err());
    }
}
