//! A player source fed while speech is still being generated.

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    time::Duration,
};

/// VieNeu Turbo streams mono audio at this rate.
pub const RATE: u32 = 48_000;
/// Held before speech starts, and again after running dry.
// shortcut: fixed sizes; a machine slower than playback still pauses.
const START: usize = RATE as usize * 9 / 10;
const REFILL: usize = RATE as usize * 2;

pub struct LiveAudio {
    chunks: Receiver<Vec<f32>>,
    queue: VecDeque<f32>,
    target: usize,
    ready: bool,
    finished: bool,
    /// Generated samples handed to the device, not counting waiting silence.
    pub played: Arc<AtomicU64>,
}

/// Send generated chunks to the sender; dropping it ends the audio.
pub fn channel() -> (Sender<Vec<f32>>, LiveAudio) {
    let (sender, chunks) = mpsc::channel();
    let audio = LiveAudio {
        chunks,
        queue: VecDeque::new(),
        target: START,
        ready: false,
        finished: false,
        played: Arc::default(),
    };
    (sender, audio)
}

impl Iterator for LiveAudio {
    type Item = f32;

    /// Never blocks the audio thread: silence while waiting for audio.
    fn next(&mut self) -> Option<f32> {
        while !self.finished {
            match self.chunks.try_recv() {
                Ok(chunk) => self.queue.extend(chunk),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.finished = true,
            }
        }
        if !self.ready && (self.finished || self.queue.len() >= self.target) {
            self.ready = true;
        }
        if self.ready {
            if let Some(sample) = self.queue.pop_front() {
                self.played.fetch_add(1, Ordering::Relaxed);
                return Some(sample);
            }
            self.ready = false;
            self.target = REFILL;
        }
        (!self.finished).then_some(0.0)
    }
}

impl rodio::Source for LiveAudio {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        1
    }
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(audio: &mut LiveAudio, count: usize) -> Vec<f32> {
        (0..count).map_while(|_| audio.next()).collect()
    }

    #[test]
    fn waits_for_a_buffer_refills_after_running_dry_and_ends() {
        let (sender, mut audio) = channel();
        sender.send(vec![0.5; START - 1]).unwrap();
        assert_eq!(take(&mut audio, 3), [0.0; 3]); // below the start buffer
        sender.send(vec![0.5; 1]).unwrap();
        assert!(take(&mut audio, START).iter().all(|&s| s == 0.5));
        assert_eq!(audio.next(), Some(0.0)); // ran dry
        sender.send(vec![0.5; START]).unwrap();
        assert_eq!(audio.next(), Some(0.0)); // now needs the larger refill
        sender.send(vec![0.5; REFILL - START]).unwrap();
        assert!(take(&mut audio, REFILL).iter().all(|&s| s == 0.5));
        drop(sender);
        assert_eq!(audio.next(), None);
    }

    #[test]
    fn plays_a_short_clip_once_generation_ends() {
        let (sender, mut audio) = channel();
        sender.send(vec![0.5; 10]).unwrap();
        drop(sender);
        assert_eq!(take(&mut audio, 20), [0.5; 10]);
    }
}
