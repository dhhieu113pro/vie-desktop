//! Match a source voice's pitch range to a Turbo preset. This is a casting
//! hint only. The male/female labels belong to the preset catalog.
use crate::{
    backend::Engine,
    voice_catalog::{self, VoiceFilter, VoiceRow},
};

#[derive(Clone, Copy)]
pub struct Suggestion {
    pub row: VoiceRow,
    pub pitch_hz: Option<u16>,
}

// One 50 ms frame of mono 16 kHz speech. Use the first strong periodic
// peak near the best normalized correlation to avoid octave errors.
fn pitch(frame: &[f32]) -> Option<u16> {
    let mut x = [0.0f32; 400];
    let mean = frame.iter().sum::<f32>() / 800.;
    for (dst, pair) in x.iter_mut().zip(frame.chunks_exact(2)) {
        *dst = (pair[0] + pair[1]) * 0.5 - mean;
    }
    let power = x.iter().map(|v| v * v).sum::<f32>();
    if power < 0.01 {
        return None;
    }
    let mut correlation = [0f32; 110];
    let mut best = 0f32;
    for lag in 19..110 {
        let (mut dot, mut energy) = (0., 0.);
        for (&a, &b) in x.iter().zip(&x[lag..]) {
            dot += a * b;
            energy += a * a + b * b;
        }
        correlation[lag] = 2. * dot / energy.max(1e-9);
        best = best.max(correlation[lag]);
    }
    (20..109)
        .find(|&i| {
            correlation[i] >= 0.65f32.max(best * 0.92)
                && correlation[i] > correlation[i - 1]
                && correlation[i] >= correlation[i + 1]
        })
        .map(|lag| (8000.0 / lag as f32).round() as u16)
}

pub fn suggest(samples: &[f32], turns: &[(u64, u64, usize)], count: usize) -> Vec<Suggestion> {
    let mut frames = vec![Vec::new(); count];
    // Use only windows with one active speaker. Bound work on long sources.
    let mut first = 0;
    for (i, frame) in samples.chunks_exact(800).enumerate() {
        let start = i as u64 * 50;
        while first < turns.len() && turns[first].1 <= start {
            first += 1
        }
        let mut active = turns[first..]
            .iter()
            .take_while(|t| t.0 < start + 50)
            .filter(|t| t.1 > start);
        if let Some(&(a, b, id)) = active.next()
            && active.next().is_none()
            && a <= start
            && b >= start + 50
        {
            frames[id].push(frame);
        }
    }
    let rows = voice_catalog::visible(Engine::Turbo, "vi", VoiceFilter::All, "");
    let mut used = std::collections::HashSet::new();
    frames
        .into_iter()
        .map(|group| {
            let mut values: Vec<_> = group
                .iter()
                .step_by(group.len().div_ceil(400).max(1))
                .filter_map(|f| pitch(f))
                .collect();
            values.sort_unstable();
            let pitch_hz = (values.len() >= 8).then(|| values[values.len() / 2]);
            // Leave a neutral band for ambiguous or sparse recordings.
            let preference = match pitch_hz {
                Some(0..=155) => Some(VoiceFilter::Male),
                Some(190..) => Some(VoiceFilter::Female),
                _ => None,
            };
            let row = *rows
                .iter()
                .min_by_key(|r| {
                    (
                        used.contains(r.voice.id),
                        preference.is_some() && r.gender != preference,
                        !r.featured,
                    )
                })
                .expect("Turbo includes Vietnamese presets");
            used.insert(row.voice.id);
            Suggestion { row, pitch_hz }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pitch_and_distinct_preset_selection() {
        let samples: Vec<_> = [120., 240., 120., 0.]
            .into_iter()
            .flat_map(|hz| {
                (0..16000)
                    .map(move |i| (std::f32::consts::TAU * hz * i as f32 / 16000.).sin() * 0.25)
            })
            .collect();
        let result = suggest(
            &samples,
            &[
                (0, 1000, 0),
                (1000, 2000, 1),
                (2000, 3000, 2),
                (3000, 4000, 3),
            ],
            4,
        );
        assert_eq!(result[0].row.gender, Some(VoiceFilter::Male));
        assert_eq!(result[1].row.gender, Some(VoiceFilter::Female));
        assert_ne!(result[0].row.voice.id, result[2].row.voice.id);
        assert_eq!(result[3].pitch_hz, None);
        assert!(
            suggest(&samples, &[(0, 1000, 0), (0, 1000, 1)], 2)
                .iter()
                .all(|s| s.pitch_hz.is_none())
        );
    }
}
