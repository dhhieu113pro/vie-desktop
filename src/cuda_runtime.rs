use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result, ensure};
use vie_core::OrtEnv;
use zip::ZipArchive;

use crate::{
    models::{self, ArchiveSpec, Progress},
    preferences::Preferences,
    studio::TakeStore,
};

const DIRECTORY: &str = "cuda-ort-1.31.1";
const READY: &str = ".vie-cuda";
const ORT_DLLS: [&str; 3] = [
    "onnxruntime.dll",
    "onnxruntime_providers_shared.dll",
    "onnxruntime_providers_cuda.dll",
];
const MAX_DLL_BYTES: u64 = 3_000_000_000;
static PREFERENCE: OnceLock<AtomicBool> = OnceLock::new();
static CUDA_AVAILABLE: OnceLock<bool> = OnceLock::new();

fn directory(root: &Path) -> PathBuf {
    root.join("Runtime").join(DIRECTORY)
}

pub fn installed(root: &Path) -> Option<PathBuf> {
    let directory = directory(root);
    (directory.join(READY).is_file() && ORT_DLLS.iter().all(|dll| directory.join(dll).is_file()))
        .then_some(directory)
}

fn preference() -> &'static AtomicBool {
    PREFERENCE.get_or_init(|| {
        AtomicBool::new(
            TakeStore::open()
                .ok()
                .is_none_or(|store| Preferences::read(store.root()).prefer_gpu),
        )
    })
}

pub fn prefers_gpu() -> bool {
    preference().load(Ordering::Relaxed)
}

pub fn set_preference(prefer_gpu: bool) {
    preference().store(prefer_gpu, Ordering::Relaxed);
}

pub fn configure_provider(ort: &OrtEnv) {
    let cuda_ready = prefers_gpu()
        && *CUDA_AVAILABLE.get_or_init(|| {
            OrtEnv::gpu_available()
                && ort::session::builder::SessionBuilder::new(ort.environment()).is_ok_and(
                    |builder| {
                        builder
                            .with_execution_providers([ort::ep::CUDA::default()
                                .build()
                                .error_on_failure()])
                            .is_ok()
                    },
                )
        });
    OrtEnv::set_gpu(cuda_ready);
}

pub fn provider_checked() -> bool {
    CUDA_AVAILABLE.get().is_some()
}

pub fn cuda_available() -> bool {
    CUDA_AVAILABLE.get().copied().unwrap_or(false)
}

pub fn install(root: &Path, progress: &Progress) -> Result<()> {
    let client = models::client()?;
    install_from(root, progress, |wheel| {
        Ok(client
            .get(wheel.url.clone())
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)?)
    })
}

fn install_from<R: Read>(
    root: &Path,
    progress: &Progress,
    mut fetch: impl FnMut(&ArchiveSpec) -> Result<R>,
) -> Result<()> {
    let destination = directory(root);
    if installed(root).is_some() {
        return Ok(());
    }
    ensure!(
        !destination.try_exists()?,
        "The CUDA runtime directory is incomplete: {}.",
        destination.display()
    );
    let parent = destination
        .parent()
        .context("Invalid CUDA install directory")?;
    fs::create_dir_all(parent)?;
    let staging = tempfile::tempdir_in(parent)?;
    let runtime = staging.path().join("runtime");
    fs::create_dir(&runtime)?;
    let wheels: Vec<ArchiveSpec> = serde_json::from_str(include_str!("cuda_wheels.json"))?;
    progress.total.store(
        wheels.iter().map(|wheel| wheel.bytes).sum(),
        Ordering::Relaxed,
    );
    let mut written = 0;
    let archive = staging.path().join("download.whl");
    for (index, wheel) in wheels.iter().enumerate() {
        progress.check()?;
        ensure!(
            wheel.url.scheme() == "https" && wheel.url.host_str() == Some("files.pythonhosted.org"),
            "Invalid CUDA download origin."
        );
        progress
            .phase
            .store(models::TRANSFERRING, Ordering::Relaxed);
        let response =
            fetch(wheel).with_context(|| format!("Download CUDA package {}", index + 1))?;
        models::stream_verified(response, File::create(&archive)?, wheel, progress)?;
        progress.phase.store(models::EXTRACTING, Ordering::Relaxed);
        extract_dlls(
            File::open(&archive)?,
            &runtime,
            index == 0,
            &mut written,
            progress,
        )?;
        fs::remove_file(&archive)?;
    }
    ensure!(
        ORT_DLLS.iter().all(|dll| runtime.join(dll).is_file()),
        "The downloaded NVIDIA runtime is missing ONNX Runtime libraries."
    );
    progress.check()?;
    progress.phase.store(models::FINISHING, Ordering::Relaxed);
    File::create(runtime.join(READY))?;
    match fs::rename(&runtime, &destination) {
        Err(_) if installed(root).is_some() => Ok(()),
        result => result.context("Activate verified CUDA runtime"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn cuda_install_extracts_only_expected_dlls() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let runtime = scratch.path().join("runtime");
        fs::create_dir(&runtime)?;
        let mut written = 0;
        for (onnx, names) in [
            (
                true,
                &[
                    "onnxruntime/capi/onnxruntime.dll",
                    "onnxruntime/capi/onnxruntime_providers_cuda.dll",
                    "onnxruntime/capi/onnxruntime_providers_shared.dll",
                    "onnxruntime/capi/onnxruntime_providers_tensorrt.dll",
                    "../outside.dll",
                ][..],
            ),
            (
                false,
                &[
                    "nvidia/cublas/bin/cublas64_13.dll",
                    "nvidia/cublas/LICENSE.txt",
                    "other/bin/unexpected.dll",
                ][..],
            ),
        ] {
            let archive = tempfile::tempfile()?;
            let mut zip = ZipWriter::new(archive);
            for name in names {
                zip.start_file(*name, SimpleFileOptions::default())?;
                zip.write_all(b"fixture")?;
            }
            extract_dlls(
                zip.finish()?,
                &runtime,
                onnx,
                &mut written,
                &Progress::default(),
            )?;
        }
        assert_eq!(fs::read_dir(&runtime)?.count(), 4);
        assert!(ORT_DLLS.iter().all(|dll| runtime.join(dll).is_file()));
        assert!(runtime.join("cublas64_13.dll").is_file());
        assert!(!scratch.path().join("outside.dll").exists());
        Ok(())
    }

    #[test]
    #[ignore = "requires the pinned Windows CUDA wheels and several GB of disk space"]
    fn installs_pinned_cuda_runtime_from_cached_wheels() -> Result<()> {
        let wheels =
            std::env::var_os("VIE_TEST_CUDA_WHEELS").context("Set VIE_TEST_CUDA_WHEELS")?;
        let destination =
            std::env::var_os("VIE_TEST_CUDA_DATA").context("Set VIE_TEST_CUDA_DATA")?;
        let root = Path::new(&destination);
        ensure!(
            installed(root).is_none(),
            "Use a fresh test data directory."
        );
        install_from(root, &Progress::default(), |wheel| {
            let name = wheel
                .url
                .path_segments()
                .and_then(|segments| segments.last())
                .context("Invalid CUDA wheel name")?;
            Ok(File::open(Path::new(&wheels).join(name))?)
        })?;
        assert!(installed(root).is_some());
        Ok(())
    }
}

fn extract_dlls(
    archive: File,
    runtime: &Path,
    onnx: bool,
    written: &mut u64,
    progress: &Progress,
) -> Result<()> {
    let mut zip = ZipArchive::new(archive)?;
    let mut buffer = vec![0; 256 * 1024];
    for index in 0..zip.len() {
        progress.check()?;
        let mut entry = zip.by_index(index)?;
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !entry.is_file() || !models::safe_component(name) || !name.ends_with(".dll") {
            continue;
        }
        if onnx {
            if path.parent() != Some(Path::new("onnxruntime/capi")) || !ORT_DLLS.contains(&name) {
                continue;
            }
        } else if !path.starts_with("nvidia") {
            continue;
        }
        let mut dll = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(runtime.join(name))?;
        loop {
            progress.check()?;
            let count = entry.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            *written += count as u64;
            ensure!(
                *written <= MAX_DLL_BYTES,
                "CUDA libraries exceed the install size limit."
            );
            dll.write_all(&buffer[..count])?;
        }
    }
    Ok(())
}
