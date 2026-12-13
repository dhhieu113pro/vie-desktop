//! Isolate Sherpa and its CUDA DLLs from Whisper and the desktop CPU runtime.
#[path = "../diarize.rs"]
mod diarize;
use anyhow::{Context, Result, ensure};
use std::{fs, path::PathBuf};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let segmentation = PathBuf::from(args.next().context("Missing segmentation model")?);
    let embedding = PathBuf::from(args.next().context("Missing embedding model")?);
    let n = args
        .next()
        .context("Missing count")?
        .to_string_lossy()
        .parse::<u8>()?;
    let model = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("camplus") => diarize::Model::CamPlus,
        Some("eres2net") | None => diarize::Model::ERes2Net,
        _ => anyhow::bail!("Unknown speaker model"),
    };
    let mut reader = hound::WavReader::open("speech.wav")?;
    let spec = reader.spec();
    ensure!(
        spec.sample_rate == 16000
            && spec.channels == 1
            && spec.bits_per_sample == 16
            && reader.duration() <= 16000 * 1801,
        "Invalid speaker audio"
    );
    let samples = reader
        .samples::<i16>()
        .map(|v| v.map(|s| s as f32 / 32768.))
        .collect::<hound::Result<Vec<_>>>()?;
    let turns = diarize::run(
        &segmentation,
        &embedding,
        &samples,
        (n != 0).then_some(n),
        model,
        "cuda",
        |done, total| {
            eprintln!(
                "progress = {}%",
                (done as i64 * 100 / total.max(1) as i64).clamp(0, 99)
            );
        },
    )?;
    fs::write("speakers.json", serde_json::to_vec(&turns)?)?;
    Ok(())
}
