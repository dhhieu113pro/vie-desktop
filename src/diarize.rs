use anyhow::{Context, Result, ensure};
use sherpa_onnx::*;
use std::{collections::HashMap, path::Path};
pub type Turn = (u64, u64, usize);
pub fn run(
    segmentation: &Path,
    embedding: &Path,
    samples: &[f32],
    requested: Option<u8>,
    provider: &str,
    callback: impl FnMut(i32, i32),
) -> Result<Vec<Turn>> {
    let config = OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                model: Some(segmentation.to_string_lossy().into_owned()),
                window_shift_ratio: 0.1,
            },
            provider: Some(provider.into()),
            num_threads: 4,
            ..Default::default()
        },
        embedding: SpeakerEmbeddingExtractorConfig {
            model: Some(embedding.to_string_lossy().into_owned()),
            provider: Some(provider.into()),
            num_threads: 4,
            ..Default::default()
        },
        clustering: FastClusteringConfig {
            num_clusters: requested.map_or(-1, i32::from),
            threshold: 0.65,
            ..Default::default()
        },
        min_duration_on: 0.3,
        min_duration_off: 0.25,
    };
    let detector =
        OfflineSpeakerDiarization::create(&config).context("Cannot load speaker models")?;
    ensure!(
        detector.sample_rate() == 16000,
        "Unexpected speaker sample rate"
    );
    #[cfg(windows)]
    if provider == "cuda" {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
        }
        let name: Vec<_> = "onnxruntime_providers_cuda.dll"
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: name is a live, null-terminated UTF-16 buffer.
        ensure!(
            !unsafe { GetModuleHandleW(name.as_ptr()) }.is_null(),
            "Sherpa did not load CUDA"
        );
    }
    let result = detector
        .process_with_callback(samples, callback)
        .context("Speaker detection failed")?;
    let mut turns = Vec::new();
    let mut ids = HashMap::new();
    for s in result.sort_by_start_time() {
        let next = ids.len();
        let id = *ids.entry(s.speaker).or_insert(next);
        turns.push((
            (s.start * 1000.).round() as u64,
            (s.end * 1000.).round() as u64,
            id,
        ));
    }
    ensure!(!turns.is_empty(), "No speakers detected");
    Ok(turns)
}
