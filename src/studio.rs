use std::{
    collections::HashMap,
    fs::{self, File},
    io::Write as _,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, anyhow};
use futures_channel::oneshot;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vie_shared::{ReplayInput, replay_key};

use crate::{
    backend::{Artifact, Backend, Request},
    batch, compose, dialogue, dictionary, subtitles,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Text,
    Dialogue,
    Subtitles,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Take {
    pub id: String,
    pub excerpt: String,
    pub engine: String,
    pub voice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_name: Option<String>,
    pub duration: f64,
    #[serde(default)]
    pub has_subtitles: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<subtitles::Fit>,
    #[serde(default)]
    pub source: Option<SourceKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replay: Option<ReplayEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct ReplayEntry {
    key: String,
    wav_bytes: u64,
}

/// Start and end of each sentence in samples; the end is 0 until generated.
pub type SentenceTimes = std::sync::Arc<std::sync::Mutex<Vec<(u64, u64)>>>;

/// Where live audio goes, and when each sentence is in it.
pub struct Live {
    pub audio: mpsc::Sender<Vec<f32>>,
    pub times: SentenceTimes,
    /// Set by Stop: give up before the next sentence.
    pub stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

pub struct ReaderTake {
    pub take: Take,
    pub fresh: bool,
    /// The audio was already sent to the live player.
    pub streamed: bool,
}

fn section_key(
    request: &Request,
    effective_text: &str,
    revisions: ([u8; 32], [u8; 32]),
    fixture: bool,
) -> Option<String> {
    // Bump this when the pinned engine, preprocessing or saved audio recipe changes.
    let recipe = if fixture {
        "vie-desktop-fixture-reader-pcm-v1"
    } else {
        "vie-desktop-reader-pcm-v1:vie-core-bbf703220a45a8e71b1c41dd9d42351371b18640"
    };
    let key = replay_key(ReplayInput {
        effective_text,
        engine_id: request.engine.model_id(),
        model_revision: revisions.0,
        voice_id: &request.voice,
        voice_revision: revisions.1,
        recipe_revision: Sha256::digest(recipe).into(),
        language: request
            .language
            .as_deref()
            .filter(|language| *language != "auto"),
        synthesis_speed: request.speed,
    })?;
    // Keep History restoration exact even if the dictionary maps different
    // original scripts to the same effective speech.
    let script = Sha256::digest(request.text.as_bytes());
    Some(format!("{key}-{script:x}"))
}

#[derive(Clone)]
pub struct TakeStore {
    root: PathBuf,
}

impl TakeStore {
    pub fn open() -> Result<Self> {
        let root = if let Some(dir) = std::env::var_os("VIE_DESKTOP_DATA_DIR") {
            PathBuf::from(dir)
        } else {
            dirs::data_local_dir()
                .ok_or_else(|| anyhow!("No local app data directory"))?
                .join("Vie Studio")
        };
        fs::create_dir_all(&root).context("Cannot create Vie's output folder")?;
        Ok(Self { root })
    }

    fn path(&self, id: &str, extension: &str) -> PathBuf {
        debug_assert!(valid_id(id));
        self.root.join(format!("{id}.{extension}"))
    }

    pub fn wav(&self, take: &Take) -> PathBuf {
        self.path(&take.id, "wav")
    }

    pub fn subtitle_file(&self, take: &Take) -> PathBuf {
        self.path(&take.id, "srt")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn load(&self) -> Result<Vec<Take>> {
        let mut takes: Vec<Take> = fs::read_dir(&self.root)?
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
            .filter_map(|entry| {
                let path = entry.path();
                let take: Take = serde_json::from_reader(File::open(&path).ok()?).ok()?;
                (valid_id(&take.id)
                    && path
                        .file_stem()
                        .is_some_and(|stem| stem == take.id.as_str())
                    && self.wav(&take).is_file())
                .then_some(take)
            })
            .collect();
        takes.sort_unstable_by(|a, b| b.id.cmp(&a.id));
        Ok(takes)
    }

    fn replay_index(&self) -> HashMap<String, Take> {
        let mut index = HashMap::new();
        for take in self.load().unwrap_or_default() {
            if let Some(key) = take.replay.as_ref().map(|entry| entry.key.clone()) {
                index.entry(key).or_insert(take);
            }
        }
        index
    }

    fn can_replay(&self, take: &Take) -> bool {
        let Some(entry) = take.replay.as_ref() else {
            return false;
        };
        let wav = self.wav(take);
        let good = |path: &Path| {
            fs::symlink_metadata(path)
                .ok()
                .filter(|meta| meta.is_file())
        };
        good(&self.path(&take.id, "json")).is_some()
            && good(&self.original_path(take)).is_some()
            && good(&wav).is_some_and(|meta| meta.len() == entry.wav_bytes)
            && hound::WavReader::open(wav).is_ok_and(|reader| reader.duration() > 0)
    }

    pub fn original_path(&self, take: &Take) -> PathBuf {
        self.path(&take.id, "script")
    }

    pub fn remove(&self, take: &Take) -> Result<()> {
        if !valid_id(&take.id) {
            anyhow::bail!("Invalid take ID");
        }
        for suffix in ["script", "srt", "wav", "json"] {
            match fs::remove_file(self.path(&take.id, suffix)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error).context("Could not remove the selected take"),
            }
        }
        Ok(())
    }

    pub fn save(
        &self,
        request: &Request,
        artifact: Artifact,
        source: SourceKind,
        original: &str,
        srt: Option<&str>,
    ) -> Result<Take> {
        self.save_with_replay(request, artifact, source, original, srt, None, None)
    }

    fn save_with_replay(
        &self,
        request: &Request,
        artifact: Artifact,
        source: SourceKind,
        original: &str,
        srt: Option<&str>,
        replay_key: Option<String>,
        fit: Option<subtitles::Fit>,
    ) -> Result<Take> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let take = Take {
            id: format!("{timestamp:020}-{}", std::process::id()),
            excerpt: request
                .text
                .split_whitespace()
                .flat_map(|word| std::iter::once(' ').chain(word.chars()))
                .skip(1)
                .take(90)
                .collect(),
            engine: request.engine.label().into(),
            voice: request.voice.clone(),
            voice_name: (request.engine == crate::backend::Engine::Turbo)
                .then(|| crate::custom_voices::display_name(&self.root, &request.voice).ok())
                .flatten(),
            duration: artifact.duration_seconds,
            has_subtitles: srt.is_some(),
            fit,
            source: Some(source),
            replay: replay_key.map(|key| ReplayEntry {
                key,
                wav_bytes: artifact.wav.len() as u64,
            }),
        };
        self.persist_take(take, artifact, original, srt)
    }

    pub fn refit(
        &self,
        mut take: Take,
        script: &str,
        progress: &dialogue::Progress,
    ) -> Result<Take> {
        let rendered = subtitles::parse(&fs::read_to_string(self.subtitle_file(&take))?)?;
        let target = subtitles::parse(script)?;
        let (audio, srt, report) =
            subtitles::refit(&self.wav(&take), &rendered, &target, progress)?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        take.id = format!("{stamp:020}-{}", std::process::id());
        take.duration = audio.duration_seconds;
        take.fit = Some(report);
        take.replay = None;
        self.persist_take(take, audio, script, Some(&srt))
    }

    fn persist_take(
        &self,
        take: Take,
        artifact: Artifact,
        original: &str,
        srt: Option<&str>,
    ) -> Result<Take> {
        let audio = self.wav(&take);
        let mut created = Vec::new();
        let save = (|| -> Result<()> {
            self.write_new(&audio, &artifact.wav)?;
            created.push(audio);
            let path = self.original_path(&take);
            self.write_new(&path, original.as_bytes())?;
            created.push(path);
            if let Some(srt) = srt {
                let path = self.subtitle_file(&take);
                self.write_new(&path, srt.as_bytes())?;
                created.push(path);
            }
            self.write_new(&self.path(&take.id, "json"), &serde_json::to_vec(&take)?)?;
            Ok(())
        })();
        if let Err(error) = save {
            for path in created {
                let _ = fs::remove_file(path);
            }
            return Err(error).context("Could not save the generated take");
        }
        Ok(take)
    }

    fn write_new(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        file.write_all(bytes)?;
        file.persist_noclobber(path)?;
        Ok(())
    }
}

fn valid_id(id: &str) -> bool {
    let Some((timestamp, pid)) = id.split_once('-') else {
        return false;
    };
    timestamp.len() == 20
        && timestamp.bytes().all(|c| c.is_ascii_digit())
        && !pid.is_empty()
        && pid.bytes().all(|c| c.is_ascii_digit())
}

enum Operation {
    Single(std::sync::Arc<crate::generation::Control>),
    Captioned,
    Dialogue(dialogue::Job, SourceKind),
    Subtitles(subtitles::Job, String, bool),
}

struct Job {
    request: Request,
    operation: Operation,
    result: oneshot::Sender<Result<Take>>,
}

struct SlideVideoJob {
    video: compose::Video,
    request: Request,
    path: PathBuf,
    progress: std::sync::Arc<compose::Progress>,
    result: oneshot::Sender<Result<()>>,
}

struct AuditionJob {
    request: Request,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    result: oneshot::Sender<Result<Vec<u8>>>,
}

fn render_audition(
    request: Request,
    cancel: &std::sync::atomic::AtomicBool,
    synthesize: impl FnOnce(Request) -> Result<Artifact>,
) -> Result<Vec<u8>> {
    use std::sync::atomic::Ordering::Acquire;
    anyhow::ensure!(!cancel.load(Acquire), "Voice preview cancelled");
    let audio = synthesize(request)?;
    anyhow::ensure!(!cancel.load(Acquire), "Voice preview cancelled");
    Ok(audio.wav)
}

enum WorkerMessage {
    ComputeDevice(bool, oneshot::Sender<Result<()>>),
    SlideVideo(Box<SlideVideoJob>),
    Generate(Job),
    ReadSection(Request, Option<Live>, oneshot::Sender<Result<ReaderTake>>),
    Preload(Request),
    Audition(AuditionJob),
    Enroll {
        path: PathBuf,
        name: String,
        denoise: bool,
        control: std::sync::Arc<crate::generation::Control>,
        response: oneshot::Sender<Result<crate::custom_voices::Voice>>,
    },
    Evict(oneshot::Sender<()>),
}

type Synthesizer = fn(Request) -> Result<Artifact>;

fn synthesize(
    backend: &mut Option<Backend>,
    fixture: Option<Synthesizer>,
    request: Request,
) -> Result<Artifact> {
    if let Some(fixture) = fixture {
        return fixture(request);
    }
    if backend.is_none() {
        *backend = Some(Backend::from_env()?);
    }
    let engine = backend.as_mut().expect("backend initialized");
    request.validate()?;
    if !crate::backend::using_cuda() {
        return engine.synthesize(request);
    }
    match engine.synthesize(request.clone()) {
        Ok(audio) => Ok(audio),
        Err(gpu_error) => {
            // Sessions retain their original provider. Rebuild before retrying,
            // and keep the CPU session for the remaining cues of the job.
            crate::backend::select_cuda(false)?;
            *backend = None;
            let retry: Result<Artifact> = (|| {
                let mut cpu = Backend::from_env()?;
                let audio = cpu.synthesize(request)?;
                *backend = Some(cpu);
                Ok(audio)
            })();
            if retry.is_err() {
                // A bad input or missing model should not disable a working GPU.
                let _ = crate::backend::select_cuda(true);
            }
            retry.with_context(|| {
                format!("CUDA synthesis failed ({gpu_error:#}) and the CPU retry failed")
            })
        }
    }
}
/// Silence between sentences.
const SENTENCE_GAP_MS: usize = 300;

/// Synthesize a page one sentence at a time. Returns the joined audio, its
/// captions and whether it was already sent to the live player.
fn speak_sentences(
    request: &Request,
    dict: &dictionary::Dictionary,
    fixture: Option<Synthesizer>,
    backend: &mut Option<Backend>,
    live: Option<&Live>,
) -> Result<(Artifact, Option<String>, bool)> {
    let (mut pcm, mut rate, mut streamed) = (Vec::<f32>::new(), 0, false);
    let mut cues = Vec::new();
    for range in crate::documents::sentences(&request.text) {
        let original = &request.text[range];
        if live.is_some_and(|live| live.stop.load(std::sync::atomic::Ordering::Relaxed)) {
            anyhow::bail!("Reading stopped");
        }
        if rate > 0 {
            let gap = vec![0.0; rate as usize * SENTENCE_GAP_MS / 1000];
            if streamed && let Some(live) = live {
                let _ = live.audio.send(gap.clone());
            }
            pcm.extend(gap);
        }
        let start = pcm.len();
        if let Some(live) = live
            && let Ok(mut times) = live.times.lock()
        {
            times.push((start as u64, 0));
        }
        let mut sentence = request.clone();
        sentence.text = dict.apply(original).trim().to_owned();
        if sentence.text.chars().any(char::is_alphanumeric) {
            // Streaming is CPU only: the CUDA retry would play the start twice.
            let (artifact, sent) = match backend.as_mut() {
                Some(engine)
                    if live.is_some() && fixture.is_none() && !crate::backend::using_cuda() =>
                {
                    engine.synthesize_live(sentence, live.map(|live| &live.audio))?
                }
                _ => (synthesize(backend, fixture, sentence)?, false),
            };
            streamed |= sent;
            rate = artifact.sample_rate;
            for sample in
                hound::WavReader::new(std::io::Cursor::new(artifact.wav))?.into_samples::<i16>()
            {
                pcm.push(f32::from(sample?) / f32::from(i16::MAX));
            }
        }
        if let Some(live) = live
            && let Ok(mut times) = live.times.lock()
            && let Some(last) = times.last_mut()
        {
            last.1 = pcm.len() as u64;
        }
        let ms = |samples: usize| samples as u64 * 1000 / u64::from(rate.max(1));
        cues.push(crate::subtitles::Cue {
            start_ms: ms(start),
            // A caption needs a length, even for a line with nothing to say.
            end_ms: ms(pcm.len()).max(ms(start) + 1),
            text: original.to_owned(),
        });
    }
    // A page with too many sentences for a caption file still plays.
    let srt = (cues.len() <= crate::subtitles::MAX_CUES).then(|| crate::subtitles::srt(&cues));
    Ok((crate::backend::encode_wav(&pcm, rate)?, srt, streamed))
}

fn read_section(
    store: &TakeStore,
    request: Request,
    fixture: Option<Synthesizer>,
    backend: &mut Option<Backend>,
    index: &mut Option<HashMap<String, Take>>,
    live: Option<&Live>,
) -> Result<ReaderTake> {
    let dict = dictionary::Dictionary::load(store.root())?;
    if fixture.is_none() && backend.is_none() {
        *backend = Some(Backend::from_env()?);
    }
    let resolve = |backend: &Option<Backend>| {
        if fixture.is_some() {
            Some(([1; 32], [2; 32]))
        } else {
            backend.as_ref()?.replay_revisions(&request)
        }
    };
    let revisions = resolve(backend);
    let mut effective = request.clone();
    effective.text = dict.apply(&request.text).trim().to_owned();
    effective.validate()?;
    let key = revisions
        .and_then(|revision| section_key(&request, &effective.text, revision, fixture.is_some()));
    if let Some(key) = &key
        && let Some(take) = index.get_or_insert_with(|| store.replay_index()).get(key)
        && store.can_replay(take)
    {
        return Ok(ReaderTake {
            take: take.clone(),
            fresh: false,
            streamed: false,
        });
    }

    // Preset Turbo voices go sentence by sentence, so the reader can follow.
    let preset_turbo = request.engine == crate::backend::Engine::Turbo
        && !crate::custom_voices::is_id(&request.voice);
    let (artifact, srt, streamed) = if preset_turbo {
        speak_sentences(&request, &dict, fixture, backend, live)?
    } else {
        (synthesize(backend, fixture, effective)?, None, false)
    };
    // If assets were changed during generation, do not index that result.
    let key = key.filter(|_| revisions == resolve(backend));
    let take = store.save_with_replay(
        &request,
        artifact,
        SourceKind::Text,
        &request.text,
        srt.as_deref(),
        key.clone(),
        None,
    )?;
    if let Some(key) = key {
        index
            .get_or_insert_with(|| store.replay_index())
            .insert(key, take.clone());
    }
    Ok(ReaderTake {
        take,
        fresh: true,
        streamed,
    })
}

#[derive(Clone)]
pub struct StudioWorker(mpsc::Sender<WorkerMessage>);

impl StudioWorker {
    pub fn start() -> Result<Self> {
        Self::spawn(None)
    }

    #[cfg(all(test, target_os = "linux", feature = "ui-smoke"))]
    pub(super) fn start_fixture(fixture: Synthesizer) -> Result<Self> {
        Self::spawn(Some(fixture))
    }

    fn spawn(fixture: Option<Synthesizer>) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<WorkerMessage>();
        std::thread::Builder::new()
            .name("vie-synthesis".into())
            .spawn(move || {
                let mut backend = None;
                let mut replay_index = None;
                while let Ok(message) = rx.recv() {
                    let job = match message {
                        WorkerMessage::Generate(job) => job,
                        WorkerMessage::ComputeDevice(cuda, response) => {
                            let outcome = crate::backend::select_cuda(cuda)
                                .or_else(|_| crate::backend::select_cuda(false))
                                .map(|changed| {
                                    if changed {
                                        backend = None;
                                    }
                                });
                            let _ = response.send(outcome);
                            continue;
                        }
                        WorkerMessage::Preload(request) => {
                            // A failure shows up again, with its message, on Play.
                            let _ = synthesize(&mut backend, fixture, request);
                            continue;
                        }
                        WorkerMessage::ReadSection(request, live, response) => {
                            let result = TakeStore::open().and_then(|store| {
                                read_section(
                                    &store,
                                    request,
                                    fixture,
                                    &mut backend,
                                    &mut replay_index,
                                    live.as_ref(),
                                )
                            });
                            let _ = response.send(result);
                            continue;
                        }
                        WorkerMessage::Audition(job) => {
                            let outcome = render_audition(job.request, &job.cancel, |request| {
                                synthesize(&mut backend, fixture, request)
                            });
                            let _ = job.result.send(outcome);
                            continue;
                        }
                        WorkerMessage::SlideVideo(job) => {
                            let job = *job;
                            let outcome = (|| -> Result<()> {
                                let dict = if job.video.narrated() {
                                    Some(dictionary::Dictionary::load(TakeStore::open()?.root())?)
                                } else {
                                    None
                                };
                                compose::render(
                                    job.video,
                                    &job.request,
                                    &job.path,
                                    &job.progress,
                                    |mut request| {
                                        if let Some(dict) = &dict
                                            && let std::borrow::Cow::Owned(text) =
                                                dict.apply(&request.text)
                                        {
                                            request.text = text;
                                        }
                                        synthesize(&mut backend, fixture, request)
                                    },
                                )
                            })();
                            let _ = job.result.send(outcome);
                            continue;
                        }
                        WorkerMessage::Enroll {
                            path,
                            name,
                            denoise,
                            control,
                            response,
                        } => {
                            let result = (|| -> Result<_> {
                                if backend.is_none() {
                                    backend = Some(Backend::from_env()?);
                                }
                                backend
                                    .as_mut()
                                    .expect("backend initialized")
                                    .enroll_turbo(&path, &name, denoise, &control)
                            })();
                            let _ = response.send(result);
                            continue;
                        }
                        WorkerMessage::Evict(done) => {
                            backend = None;
                            let _ = done.send(());
                            continue;
                        }
                    };
                    let outcome = (|| -> Result<Take> {
                        let store = TakeStore::open()?;
                        let dict = dictionary::Dictionary::load(store.root())?;
                        let mut say = |mut request: Request| -> Result<Artifact> {
                            if let std::borrow::Cow::Owned(text) = dict.apply(&request.text) {
                                request.text = text;
                            }
                            synthesize(&mut backend, fixture, request)
                        };
                        match job.operation {
                            Operation::Single(control) => {
                                let audio = control.render(job.request.clone(), say)?;
                                control.begin_save()?;
                                store.save(
                                    &job.request,
                                    audio,
                                    SourceKind::Text,
                                    &job.request.text,
                                    None,
                                )
                            }
                            Operation::Captioned => {
                                let cues = batch::caption_cues(&job.request.text)?;
                                let (audio, srt) = subtitles::render(
                                    subtitles::Job {
                                        voices: vec![],
                                        cues,
                                        progress: Default::default(),
                                    },
                                    &job.request,
                                    &mut say,
                                )?;
                                store.save(
                                    &job.request,
                                    audio,
                                    SourceKind::Text,
                                    &job.request.text,
                                    Some(&srt),
                                )
                            }
                            Operation::Dialogue(dialogue, source) => {
                                let audio = dialogue::render(dialogue, &mut say)?;
                                store.save(&job.request, audio, source, &job.request.text, None)
                            }
                            Operation::Subtitles(subtitles, original, fit) => {
                                let (audio, srt, report) = subtitles::render_timed(
                                    subtitles,
                                    &job.request,
                                    &mut say,
                                    fit,
                                )?;
                                store.save_with_replay(
                                    &job.request,
                                    audio,
                                    SourceKind::Subtitles,
                                    &original,
                                    Some(&srt),
                                    None,
                                    fit.then_some(report),
                                )
                            }
                        }
                    })();
                    let _ = job.result.send(outcome);
                }
            })?;
        Ok(Self(tx))
    }

    pub fn enroll(
        &self,
        path: PathBuf,
        name: String,
        denoise: bool,
        control: std::sync::Arc<crate::generation::Control>,
    ) -> Result<oneshot::Receiver<Result<crate::custom_voices::Voice>>> {
        let (response, result) = oneshot::channel();
        self.0
            .send(WorkerMessage::Enroll {
                path,
                name,
                denoise,
                control,
                response,
            })
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(result)
    }

    pub fn audition(
        &self,
        request: Request,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<oneshot::Receiver<Result<Vec<u8>>>> {
        let (result, receiver) = oneshot::channel();
        self.0
            .send(WorkerMessage::Audition(AuditionJob {
                request,
                cancel,
                result,
            }))
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(receiver)
    }

    pub fn read_section(
        &self,
        request: Request,
        live: Option<Live>,
    ) -> Result<oneshot::Receiver<Result<ReaderTake>>> {
        let (result, receiver) = oneshot::channel();
        self.0
            .send(WorkerMessage::ReadSection(request, live, result))
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(receiver)
    }

    /// Load the model and warm it up, so the first Play does not wait for it.
    pub fn preload(&self, request: Request) {
        let _ = self.0.send(WorkerMessage::Preload(request));
    }

    pub fn compute_device(&self, cuda: bool) -> Result<oneshot::Receiver<Result<()>>> {
        let (response, receiver) = oneshot::channel();
        self.0
            .send(WorkerMessage::ComputeDevice(cuda, response))
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(receiver)
    }

    pub fn render(&self, request: Request) -> Result<oneshot::Receiver<Result<Take>>> {
        self.render_tracked(request, Default::default())
    }
    pub fn render_tracked(
        &self,
        request: Request,
        control: std::sync::Arc<crate::generation::Control>,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Single(control))
    }

    pub fn captioned(&self, request: Request) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Captioned)
    }

    pub fn dialogue(
        &self,
        request: Request,
        job: dialogue::Job,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Dialogue(job, SourceKind::Dialogue))
    }

    pub fn lecture(
        &self,
        request: Request,
        job: dialogue::Job,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Dialogue(job, SourceKind::Text))
    }

    pub fn subtitles(
        &self,
        request: Request,
        job: subtitles::Job,
        original: String,
        fit: bool,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Subtitles(job, original, fit))
    }

    pub fn slide_video(
        &self,
        video: compose::Video,
        request: Request,
        path: PathBuf,
        progress: std::sync::Arc<compose::Progress>,
    ) -> Result<oneshot::Receiver<Result<()>>> {
        let (result, receiver) = oneshot::channel();
        self.0
            .send(WorkerMessage::SlideVideo(Box::new(SlideVideoJob {
                video,
                request,
                path,
                progress,
                result,
            })))
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(receiver)
    }

    pub fn evict(&self) -> Result<oneshot::Receiver<()>> {
        let (done, receiver) = oneshot::channel();
        self.0
            .send(WorkerMessage::Evict(done))
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(receiver)
    }

    fn submit(
        &self,
        request: Request,
        operation: Operation,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        let (result, receiver) = oneshot::channel();
        self.0
            .send(WorkerMessage::Generate(Job {
                request,
                operation,
                result,
            }))
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(receiver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Engine;

    #[test]
    #[ignore = "Requires Turbo, a disposable VIE_DESKTOP_DATA_DIR and VIE_EXPECT_DEVICE"]
    fn automatic_device_renders_turbo() -> Result<()> {
        let expected = std::env::var("VIE_EXPECT_DEVICE")?;
        let _data = std::env::var("VIE_DESKTOP_DATA_DIR")?;
        let worker = StudioWorker::start()?;
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        runtime.block_on(worker.compute_device(true)?)??;
        let take = runtime.block_on(worker.render(Engine::Turbo.smoke_request())?)??;
        assert!(take.duration > 0.);
        let actual = if crate::backend::using_cuda() {
            "CUDA"
        } else {
            "CPU"
        };
        println!("Turbo rendered {:.2} seconds on {actual}", take.duration);
        assert_eq!(actual, expected);
        Ok(())
    }

    #[test]
    fn audition_with_sample_pcm_is_memory_only_and_cancellable() {
        use rodio::Source as _;
        use std::sync::atomic::{AtomicBool, Ordering};

        let cancelled = AtomicBool::new(false);
        let request = Engine::Kokoro.smoke_request();
        let mut wav = std::io::Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(
                &mut wav,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 24_000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            for sample in [250i16, -250, 900, -900] {
                writer.write_sample(sample).unwrap();
            }
            writer.finalize().unwrap();
        }
        let fixture = Artifact {
            wav: wav.into_inner(),
            duration_seconds: 4.0 / 24_000.0,
            sample_rate: 24_000,
        };
        let result = render_audition(request.clone(), &cancelled, |actual| {
            assert_eq!(actual.voice, request.voice);
            assert_eq!(actual.text, request.text);
            Ok(fixture.clone())
        })
        .unwrap();
        let mut decoded = crate::Playback::decode_wav(result).unwrap();
        assert_eq!(decoded.channels(), 1);
        assert_eq!(decoded.sample_rate(), 24_000);
        assert!(decoded.next().unwrap() > 0.);
        assert!(decoded.next().unwrap() < 0.);
        assert_eq!(decoded.count(), 2);

        assert!(
            render_audition(request.clone(), &cancelled, |_| {
                cancelled.store(true, Ordering::Release);
                Ok(fixture)
            })
            .is_err()
        );
        assert!(
            render_audition(request, &cancelled, |_| panic!(
                "a cancelled job must not synthesize"
            ))
            .is_err()
        );
    }

    #[test]
    fn writes_reloads_and_ignores_incomplete_takes() {
        let temp = tempfile::tempdir().unwrap();
        let store = TakeStore {
            root: temp.path().to_owned(),
        };
        let req = Request {
            engine: Engine::Kokoro,
            voice: "af_heart".into(),
            language: Some("en-us".into()),
            speed: 1.0,
            text: "  Xin   chào  ".into(),
        };
        let take = store
            .save(
                &req,
                Artifact {
                    wav: vec![1, 2, 3],
                    duration_seconds: 1.25,
                    sample_rate: 24000,
                },
                SourceKind::Text,
                &req.text,
                None,
            )
            .unwrap();
        fs::write(temp.path().join("invalid.json"), b"not json").unwrap();
        assert_eq!(store.load().unwrap(), vec![take.clone()]);
        assert_eq!(take.excerpt, "Xin chào");
        assert!(take.voice_name.is_none());
        let metadata = fs::read_to_string(store.path(&take.id, "json")).unwrap();
        assert!(
            !metadata.contains("\"voice_name\""),
            "presets keep the old schema"
        );
        let reloaded: Take = serde_json::from_str(&metadata).unwrap();
        assert_eq!(reloaded.voice, "af_heart");
        assert_eq!(fs::read(store.wav(&take)).unwrap(), [1, 2, 3]);
        assert_eq!(
            fs::read_to_string(store.original_path(&take)).unwrap(),
            req.text
        );
        let unrelated = temp.path().join("unrelated.wav");
        fs::write(&unrelated, b"keep").unwrap();
        store.remove(&take).unwrap();
        assert_eq!(fs::read(unrelated).unwrap(), b"keep");
        assert!(!store.original_path(&take).exists());
        assert!(store.load().unwrap().is_empty());
        assert!(!valid_id("../outside"));
    }
}

#[cfg(test)]
mod reader_replay_tests {
    use super::*;
    use crate::backend::Engine;

    fn fixture(_: Request) -> Result<Artifact> {
        let mut wav = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut wav, spec)?;
        writer.write_sample(123i16)?;
        writer.finalize()?;
        Ok(Artifact {
            wav: wav.into_inner(),
            duration_seconds: 1.0 / 24_000.0,
            sample_rate: 24_000,
        })
    }

    #[test]
    fn turbo_sections_save_one_caption_per_sentence() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = TakeStore {
            root: dir.path().to_owned(),
        };
        let request = Request {
            text: "Câu một. Câu hai.".into(),
            ..Engine::Turbo.smoke_request()
        };
        let (audio, _sent) = mpsc::channel();
        let live = Live {
            audio,
            times: Default::default(),
            stop: Default::default(),
        };
        let read = read_section(
            &store,
            request,
            Some(fixture),
            &mut None,
            &mut None,
            Some(&live),
        )?;
        let cues = crate::subtitles::parse(&fs::read_to_string(store.subtitle_file(&read.take))?)?;
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[1].text, "Câu hai.");
        assert_eq!(cues[1].start_ms, SENTENCE_GAP_MS as u64);
        assert_eq!(live.times.lock().unwrap().len(), 2);

        live.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let request = Request {
            text: "Câu khác.".into(),
            ..Engine::Turbo.smoke_request()
        };
        let stopped = read_section(
            &store,
            request,
            Some(fixture),
            &mut None,
            &mut None,
            Some(&live),
        );
        assert!(stopped.is_err());
        Ok(())
    }

    #[test]
    fn replay_reuses_unchanged_sections_and_regenerates_changed_or_deleted_audio() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = TakeStore {
            root: dir.path().to_owned(),
        };
        let mut backend = None;
        let base = Engine::Supertonic.smoke_request();
        let first = Request {
            text: "Tiếng Việt 🎧".into(),
            ..base.clone()
        };
        let second = Request {
            text: "Chương hai".into(),
            ..base.clone()
        };
        let mut read = |request, index: &mut Option<HashMap<String, Take>>| {
            read_section(&store, request, Some(fixture), &mut backend, index, None)
        };
        let mut index = None;
        let a = read(first.clone(), &mut index)?;
        let b = read(second.clone(), &mut index)?;
        assert!(a.fresh && b.fresh);
        assert_eq!(store.load()?.len(), 2);

        // A new worker/index can discover previous playback takes.
        index = None;
        let again = read(first.clone(), &mut index)?;
        assert!(!again.fresh);
        assert_eq!(again.take.id, a.take.id);
        let edited = Request {
            text: "Tiếng Việt đã sửa 🎧".into(),
            ..first.clone()
        };
        assert!(read(edited, &mut index)?.fresh);
        assert_eq!(read(second.clone(), &mut index)?.take.id, b.take.id);
        let voice = Engine::Supertonic
            .voices()
            .iter()
            .find(|voice| voice.id != first.voice)
            .unwrap();
        assert!(
            read(
                Request {
                    voice: voice.id.into(),
                    ..first.clone()
                },
                &mut index
            )?
            .fresh
        );
        assert!(
            read(
                Request {
                    speed: 1.25,
                    ..first.clone()
                },
                &mut index
            )?
            .fresh
        );

        store.remove(&a.take)?;
        let new = read(first, &mut index)?;
        assert!(new.fresh);
        assert_ne!(new.take.id, a.take.id);
        let path = store.wav(&b.take);
        fs::write(&path, vec![0; fs::metadata(&path)?.len() as usize])?;
        assert!(read(second, &mut index)?.fresh);
        Ok(())
    }
}
