use std::{
    fs::{self, File, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, anyhow};
use futures_channel::oneshot;
use serde::{Deserialize, Serialize};

use crate::{
    backend::{Artifact, Backend, Request},
    dialogue, dictionary, subtitles,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Take {
    pub id: String,
    pub excerpt: String,
    pub engine: String,
    pub voice: String,
    pub duration: f64,
    #[serde(default)]
    pub has_subtitles: bool,
}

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

    pub fn save(&self, request: &Request, artifact: Artifact) -> Result<Take> {
        self.save_with_subtitles(request, artifact, None)
    }

    fn save_with_subtitles(
        &self,
        request: &Request,
        artifact: Artifact,
        srt: Option<&str>,
    ) -> Result<Take> {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let take = Take {
            id: format!("{timestamp:020}-{}", std::process::id()),
            excerpt: request
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(90)
                .collect(),
            engine: request.engine.label().into(),
            voice: request.voice.clone(),
            duration: artifact.duration_seconds,
            has_subtitles: srt.is_some(),
        };
        let audio = self.wav(&take);
        let metadata = self.path(&take.id, "json");
        let mut wav = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&audio)?;
        let save = (|| -> Result<()> {
            wav.write_all(&artifact.wav)?;
            drop(wav);
            if let Some(srt) = srt {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(self.subtitle_file(&take))?
                    .write_all(srt.as_bytes())?;
            }
            let pending = self.path(&take.id, "pending");
            let mut json = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&pending)?;
            serde_json::to_writer(&mut json, &take)?;
            drop(json);
            fs::rename(pending, metadata)?;
            Ok(())
        })();
        if let Err(error) = save {
            let _ = fs::remove_file(audio);
            if srt.is_some() {
                let _ = fs::remove_file(self.subtitle_file(&take));
            }
            let _ = fs::remove_file(self.path(&take.id, "pending"));
            return Err(error).context("Could not save the generated take");
        }
        Ok(take)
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
    Single,
    Dialogue(dialogue::Job),
    Subtitles(subtitles::Job),
}

struct Job {
    request: Request,
    operation: Operation,
    result: oneshot::Sender<Result<Take>>,
}

#[derive(Clone)]
pub struct StudioWorker(mpsc::Sender<Job>);

impl StudioWorker {
    pub fn start() -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("vie-synthesis".into())
            .spawn(move || {
                let mut backend = None;
                while let Ok(job) = rx.recv() {
                    let outcome = (|| -> Result<Take> {
                        if backend.is_none() {
                            backend = Some(Backend::from_env()?);
                        }
                        let store = TakeStore::open()?;
                        let backend = backend.as_mut().expect("backend initialized");
                        let dict = dictionary::Dictionary::load(store.root())?;
                        let mut say = |mut request: Request| -> Result<Artifact> {
                            if let std::borrow::Cow::Owned(text) = dict.apply(&request.text) {
                                request.text = text;
                            }
                            backend.synthesize(request)
                        };
                        let audio = match job.operation {
                            Operation::Single => say(job.request.clone())?,
                            Operation::Dialogue(dialogue) => dialogue::render(dialogue, &mut say)?,
                            Operation::Subtitles(subtitles) => {
                                let (audio, srt) =
                                    subtitles::render(subtitles, &job.request, &mut say)?;
                                return store.save_with_subtitles(&job.request, audio, Some(&srt));
                            }
                        };
                        store.save(&job.request, audio)
                    })();
                    let _ = job.result.send(outcome);
                }
            })?;
        Ok(Self(tx))
    }

    pub fn render(&self, request: Request) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Single)
    }

    pub fn dialogue(
        &self,
        request: Request,
        job: dialogue::Job,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Dialogue(job))
    }

    pub fn subtitles(
        &self,
        request: Request,
        job: subtitles::Job,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        self.submit(request, Operation::Subtitles(job))
    }

    fn submit(
        &self,
        request: Request,
        operation: Operation,
    ) -> Result<oneshot::Receiver<Result<Take>>> {
        let (result, receiver) = oneshot::channel();
        self.0
            .send(Job {
                request,
                operation,
                result,
            })
            .map_err(|_| anyhow!("The synthesis worker stopped"))?;
        Ok(receiver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Engine;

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
            )
            .unwrap();
        fs::write(temp.path().join("invalid.json"), b"not json").unwrap();
        assert_eq!(store.load().unwrap(), vec![take.clone()]);
        assert_eq!(take.excerpt, "Xin chào");
        assert_eq!(fs::read(store.wav(&take)).unwrap(), [1, 2, 3]);
        fs::remove_file(store.wav(&take)).unwrap();
        assert!(store.load().unwrap().is_empty());
        assert!(!valid_id("../outside"));
    }
}
