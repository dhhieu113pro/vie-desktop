use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::backend::Engine;

#[derive(Clone, Copy)]
pub enum Phase {
    Preparing,
    Loading,
    Generating { since: Instant, gpu: bool },
    Saving { synthesis: Duration, gpu: bool },
    Cancelling,
}

pub struct Progress {
    pub started: Instant,
    pub document: bool,
    engine: Engine,
    work: f64,
    phase: Mutex<Phase>,
}

impl Progress {
    pub fn new(engine: Engine, characters: usize, speed: f32, document: bool) -> Self {
        Self {
            started: Instant::now(),
            document,
            engine,
            work: characters as f64 / f64::from(speed),
            phase: Mutex::new(Phase::Preparing),
        }
    }

    pub fn phase(&self) -> Phase {
        *self.phase.lock().expect("generation progress")
    }

    pub fn loading(&self) {
        self.advance(Phase::Loading);
    }

    pub fn generating(&self, gpu: bool) {
        self.advance(Phase::Generating {
            since: Instant::now(),
            gpu,
        });
    }

    fn advance(&self, next: Phase) {
        let mut phase = self.phase.lock().expect("generation progress");
        if !matches!(*phase, Phase::Cancelling) {
            *phase = next;
        }
    }

    pub fn cancel(&self) {
        let mut phase = self.phase.lock().expect("generation progress");
        if !matches!(*phase, Phase::Saving { .. }) {
            *phase = Phase::Cancelling;
        }
    }

    pub fn check_cancelled(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !matches!(self.phase(), Phase::Cancelling),
            "Generation cancelled"
        );
        Ok(())
    }

    pub fn saving(&self) -> anyhow::Result<()> {
        let mut phase = self.phase.lock().expect("generation progress");
        anyhow::ensure!(!matches!(*phase, Phase::Cancelling), "Generation cancelled");
        if let Phase::Generating { since, gpu } = *phase {
            *phase = Phase::Saving {
                synthesis: since.elapsed(),
                gpu,
            };
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Timings(HashMap<(Engine, bool), f64>);

impl Timings {
    pub fn record(&mut self, progress: &Progress) {
        let Phase::Saving { synthesis, gpu } = progress.phase() else {
            return;
        };
        let observed = synthesis.as_secs_f64() / progress.work;
        self.0
            .entry((progress.engine, gpu))
            .and_modify(|seconds_per_unit| {
                *seconds_per_unit = 0.5 * *seconds_per_unit + 0.5 * observed;
            })
            .or_insert(observed);
    }

    pub fn estimate(&self, progress: &Progress, gpu: bool) -> Option<Duration> {
        self.0
            .get(&(progress.engine, gpu))
            .and_then(|rate| Duration::try_from_secs_f64(rate * progress.work).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_prevents_saving_but_does_not_interrupt_a_save() {
        let progress = Progress::new(Engine::Turbo, 100, 1.0, false);
        progress.cancel();
        progress.generating(false);
        assert!(progress.saving().is_err());
        assert!(matches!(progress.phase(), Phase::Cancelling));

        let progress = Progress::new(Engine::Turbo, 100, 1.0, false);
        progress.generating(false);
        progress.saving().unwrap();
        progress.cancel();
        assert!(matches!(progress.phase(), Phase::Saving { .. }));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    #[ignore = "requires a verified CUDA runtime, an installed Turbo pack, and a scratch data directory"]
    fn worker_switches_devices_between_generations() -> anyhow::Result<()> {
        use std::{sync::Arc, thread};

        let store = crate::studio::TakeStore::open()?;
        assert!(std::env::var_os("VIE_DESKTOP_DATA_DIR").is_some());
        crate::runtime_privacy::before_runtime()?;
        let worker = crate::studio::StudioWorker::start()?;
        for gpu in [false, true, false] {
            let _switch = worker.set_inference_device(gpu)?;
            let request = Engine::Turbo.smoke_request();
            let progress = Arc::new(Progress::new(
                request.engine,
                request.text.chars().count(),
                request.speed,
                false,
            ));
            let mut reply = worker.render_with_progress(request, progress.clone())?;
            let take = loop {
                if let Some(take) = reply.try_recv()? {
                    break take?;
                }
                assert!(progress.started.elapsed() < Duration::from_secs(120));
                thread::sleep(Duration::from_millis(25));
            };
            assert!(matches!(progress.phase(), Phase::Saving { gpu: actual, .. } if actual == gpu));
            assert!(store.wav(&take).is_file());
        }
        Ok(())
    }

    #[test]
    fn estimate_requires_a_comparable_completed_synthesis() {
        let mut timings = Timings::default();
        let mut progress = Progress::new(Engine::Turbo, 100, 1.0, false);
        timings.record(&progress);
        assert_eq!(timings.estimate(&progress, true), None);
        *progress.phase.get_mut().unwrap() = Phase::Saving {
            synthesis: Duration::from_secs(4),
            gpu: true,
        };
        timings.record(&progress);
        let next = Progress::new(Engine::Turbo, 200, 1.0, false);
        assert_eq!(timings.estimate(&next, true), Some(Duration::from_secs(8)));
        assert_eq!(timings.estimate(&next, false), None);
        let other = Progress::new(Engine::Kokoro, 200, 1.0, false);
        assert_eq!(timings.estimate(&other, true), None);
    }

    #[test]
    #[ignore = "requires an installed Turbo pack and an isolated VIE_DESKTOP_DATA_DIR"]
    fn real_synthesis_reports_generation_and_saves_audio() -> anyhow::Result<()> {
        use std::{sync::Arc, thread};

        let directory = std::env::var_os("VIE_DESKTOP_DATA_DIR").expect("isolated data directory");
        assert!(std::fs::read_dir(directory)?.next().is_none());
        let worker = crate::studio::StudioWorker::start()?;
        let request = Engine::Turbo.smoke_request();
        let progress = Arc::new(Progress::new(
            request.engine,
            request.text.chars().count(),
            request.speed,
            false,
        ));
        let mut reply = worker.render_with_progress(request, progress.clone())?;
        let mut generating = false;
        let take = loop {
            generating |= matches!(progress.phase(), Phase::Generating { .. });
            if let Some(take) = reply.try_recv()? {
                break take?;
            }
            assert!(
                progress.started.elapsed() < Duration::from_secs(120),
                "synthesis timed out"
            );
            thread::sleep(Duration::from_millis(25));
        };
        assert!(generating);
        assert!(matches!(progress.phase(), Phase::Saving { .. }));
        let store = crate::studio::TakeStore::open()?;
        let mut wav = hound::WavReader::open(store.wav(&take))?;
        assert!(
            wav.samples::<i16>()
                .any(|sample| sample.is_ok_and(|pcm| pcm != 0))
        );
        Ok(())
    }
}
