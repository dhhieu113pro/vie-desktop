use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use reqwest::{Url, blocking::Client, redirect};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::backend::{Engine, EngineNotReady};

const CATALOG: &str = "https://termux.io.vn/tts-engine/v1.json";
const RELEASE_PREFIX: &str = "/dhhieu113pro/dhhieu113pro.github.io/releases/download/";
const MAX_CATALOG: u64 = 64 * 1024;
const MAX_ARCHIVE: u64 = 1_000_000_000;
const MAX_EXPANDED: u64 = 2_400_000_000;
const MAX_ENTRIES: usize = 5_000;
const MARKER: &str = ".vie-pack-v1";
// The existing ownership marker remains unchanged. Only verified new installs get
// a replay receipt. Old/manual packs continue working without persistent reuse.
const REPLAY_RECEIPT: &str = ".vie-replay-v1";
const PARTS: [&str; 2] = ["engine", "voices"];

pub const CONTACTING: u8 = 0;
pub const TRANSFERRING: u8 = 1;
pub const EXTRACTING: u8 = 2;
pub const FINISHING: u8 = 3;

#[derive(Default)]
pub struct Progress {
    pub cancelled: AtomicBool,
    pub received: AtomicU64,
    pub total: AtomicU64,
    pub phase: AtomicU8,
}

impl Progress {
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(
            !self.cancelled.load(Ordering::Relaxed),
            "Download cancelled."
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Configured,
    Installed,
    Developer,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagedPack {
    Vacant,
    Ready,
    Damaged,
    Blocked,
}

impl ManagedPack {
    pub fn can_remove(self) -> bool {
        matches!(self, Self::Ready | Self::Damaged)
    }
}

#[derive(Clone)]
pub struct Roots {
    app_data: PathBuf,
    configured: Option<PathBuf>,
    developer: PathBuf,
}

impl Roots {
    pub fn from_env(app_data: PathBuf) -> Result<Self> {
        let configured = std::env::var_os("VIE_MODELS_DIR")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        let developer = std::env::current_dir()?.join("models");
        Ok(Self {
            app_data,
            configured,
            developer,
        })
    }

    pub fn managed(&self, engine: Engine) -> PathBuf {
        self.app_data.join("Models").join(engine.model_id())
    }

    pub fn managed_pack(&self, engine: Engine) -> ManagedPack {
        use std::io::ErrorKind::NotFound;

        // Never descend through a symlink or a non-directory Models entry.
        match fs::symlink_metadata(self.app_data.join("Models")) {
            Ok(meta) if meta.is_dir() => {}
            Err(error) if error.kind() == NotFound => return ManagedPack::Vacant,
            _ => return ManagedPack::Blocked,
        }
        let target = self.managed(engine);
        match fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_dir() => {}
            Err(error) if error.kind() == NotFound => return ManagedPack::Vacant,
            _ => return ManagedPack::Blocked,
        }
        let marker = target.join(MARKER);
        let id = engine.model_id().as_bytes();
        let owned = fs::symlink_metadata(&marker)
            .is_ok_and(|meta| meta.is_file() && meta.len() == id.len() as u64)
            && File::open(marker).is_ok_and(|file| {
                let mut contents = Vec::new();
                file.take(id.len() as u64 + 1)
                    .read_to_end(&mut contents)
                    .is_ok()
                    && contents == id
            });
        if !owned {
            ManagedPack::Blocked
        } else if target.join(engine.required_model_file()).is_file() {
            ManagedPack::Ready
        } else {
            ManagedPack::Damaged
        }
    }

    pub fn resolve(&self, engine: Engine) -> (Source, PathBuf) {
        let present = |p: &Path| p.join(engine.required_model_file()).is_file();
        if let Some(root) = &self.configured
            && present(root)
        {
            return (Source::Configured, root.clone());
        }
        let managed = self.managed(engine);
        if self.managed_pack(engine) == ManagedPack::Ready {
            (Source::Installed, managed)
        } else if present(&self.developer) {
            (Source::Developer, self.developer.clone())
        } else {
            (Source::Missing, managed)
        }
    }

    pub fn has_override(&self) -> bool {
        self.configured.is_some()
    }

    pub fn readiness_issue(&self, engine: Engine) -> Option<EngineNotReady> {
        if self.resolve(engine).0 == Source::Missing {
            Some(EngineNotReady::Model)
        } else if runtime_missing(engine).is_some() {
            Some(EngineNotReady::Runtime)
        } else {
            None
        }
    }
}

pub fn runtime_missing(engine: Engine) -> Option<&'static str> {
    let valid = |name| std::env::var_os(name).is_some_and(|p| Path::new(&p).is_file());
    if !valid("ORT_DYLIB_PATH") {
        return Some("ORT_DYLIB_PATH");
    }
    if engine == Engine::Turbo && !valid("SEA_G2P_LIB") {
        return Some("SEA_G2P_LIB");
    }
    None
}

#[derive(Debug, Deserialize)]
pub(crate) struct ArchiveSpec {
    #[serde(deserialize_with = "parse_url")]
    pub(crate) url: Url,
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
}

#[derive(Deserialize)]
struct Pack {
    engine: ArchiveSpec,
    voices: ArchiveSpec,
}

fn allowed_origin(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn archive_origin(spec: &ArchiveSpec, engine: Engine, part: &str) -> Result<()> {
    let url = &spec.url;
    ensure!(
        allowed_origin(url)
            && url.host_str() == Some("github.com")
            && url.query().is_none()
            && url.fragment().is_none()
            && url.path().strip_prefix(RELEASE_PREFIX).is_some_and(|rest| {
                let Some((tag, file)) = rest.split_once('/') else {
                    return false;
                };
                !tag.is_empty()
                    && tag
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && file == format!("{}-{part}.zip", engine.model_id())
            }),
        "Unknown engine archive origin."
    );
    ensure!(
        spec.bytes > 0
            && spec.bytes <= MAX_ARCHIVE
            && spec.sha256.len() == 64
            && spec.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid archive size or checksum."
    );
    Ok(())
}

pub(crate) fn client() -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(30 * 60))
        .redirect(redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            let original = attempt.previous().first().and_then(|u| u.host_str());
            let redirect_allowed = match original {
                Some("github.com") => matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                ),
                Some("termux.io.vn") => url.host_str() == Some("termux.io.vn"),
                Some("files.pythonhosted.org") => url.host_str() == Some("files.pythonhosted.org"),
                _ => false,
            };
            if attempt.previous().len() >= 5 || !allowed_origin(url) || !redirect_allowed {
                attempt.error("Rejected download redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()?)
}

fn get_catalog(client: &Client, engine: Engine) -> Result<Pack> {
    let response = client
        .get(CATALOG)
        .timeout(Duration::from_secs(30))
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .context("Read Vie's engine catalog")?;
    let mut bytes = Vec::new();
    response.take(MAX_CATALOG + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_CATALOG,
        "Engine catalog is too large."
    );
    let mut packs: HashMap<String, Pack> =
        serde_json::from_slice(&bytes).context("Invalid engine catalog")?;
    let pack = packs
        .remove(engine.model_id())
        .context("Engine is missing from the catalog")?;
    for (part, spec) in PARTS.into_iter().zip([&pack.engine, &pack.voices]) {
        archive_origin(spec, engine, part)?;
    }
    Ok(pack)
}

pub(crate) fn stream_verified(
    mut input: impl Read,
    mut file: impl Write,
    spec: &ArchiveSpec,
    progress: &Progress,
) -> Result<()> {
    let mut digest = Sha256::new();
    let mut total = 0_u64;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        progress.check()?;
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        ensure!(total <= spec.bytes, "Archive exceeded its advertised size.");
        let bytes = &buffer[..count];
        digest.update(bytes);
        file.write_all(bytes)?;
        progress.received.fetch_add(count as u64, Ordering::Relaxed);
    }
    ensure!(total == spec.bytes, "Archive was shorter than advertised.");
    ensure!(
        format!("{:x}", digest.finalize()).eq_ignore_ascii_case(&spec.sha256),
        "Archive checksum mismatch."
    );
    Ok(())
}

pub(crate) fn safe_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.starts_with(' ')
        && !part.ends_with([' ', '.'])
        && !part
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        && !matches!(
            part.split('.')
                .next()
                .unwrap_or("")
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

fn extract(
    input: impl Read + Seek,
    root: &Path,
    part: &str,
    engine: Engine,
    progress: &Progress,
    written: &mut u64,
    names: &mut HashSet<String>,
) -> Result<()> {
    let mut zip = ZipArchive::new(input).context("Open verified model ZIP")?;
    ensure!(zip.len() <= MAX_ENTRIES, "Too many files in model ZIP.");
    let mut buffer = vec![0; 256 * 1024];
    for index in 0..zip.len() {
        progress.check()?;
        let mut member = zip.by_index(index)?;
        ensure!(!member.is_symlink(), "Model ZIP contains a symbolic link.");
        let kind = member.unix_mode().unwrap_or(0) & 0o170000;
        ensure!(
            kind == 0
                || (member.is_dir() && kind == 0o040000)
                || (member.is_file() && kind == 0o100000),
            "Model ZIP contains an unsupported file type."
        );
        let name = member.name().strip_suffix('/').unwrap_or(member.name());
        let components: Vec<_> = name.split('/').collect();
        ensure!(
            name.len() <= 380
                && components.len() <= 10
                && components.iter().all(|s| safe_component(s)),
            "Model ZIP contains an unsafe path."
        );
        if member.is_dir() {
            continue;
        }
        let prefix = components[0];
        let mut output = root.to_owned();
        if prefix == "licenses" {
            output.push("licenses");
            output.push(part);
            for component in &components[1..] {
                output.push(component);
            }
        } else {
            let allowed = match engine {
                Engine::Kokoro => prefix == "kokoro",
                Engine::Supertonic => prefix == "supertonic",
                Engine::Turbo => matches!(
                    prefix,
                    "vieneu_turbo" | "moss_onnx" | "sea_g2p.bin" | "voices"
                ),
            };
            ensure!(allowed, "Unexpected file in model ZIP.");
            for component in &components {
                output.push(component);
            }
        }
        let relative = output.strip_prefix(root)?.to_string_lossy().to_lowercase();
        ensure!(names.insert(relative), "Duplicate file in model ZIP.");
        let size = member.size();
        *written = written.checked_add(size).context("Model size overflow")?;
        ensure!(
            *written <= MAX_EXPANDED,
            "Expanded model exceeds the installation limit."
        );
        fs::create_dir_all(output.parent().context("Unexpected path")?)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output)?;
        let mut remaining = size;
        loop {
            progress.check()?;
            let n = member.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            remaining = remaining
                .checked_sub(n as u64)
                .context("Model file exceeded its declared size")?;
            file.write_all(&buffer[..n])?;
        }
        ensure!(remaining == 0, "Truncated model file.");
    }
    Ok(())
}

pub(crate) fn replay_revisions(root: &Path) -> Option<([u8; 32], [u8; 32])> {
    fn decode(value: &str) -> Option<[u8; 32]> {
        if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let mut bytes = [0; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&value[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(bytes)
    }
    let path = root.join(REPLAY_RECEIPT);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() != 130 {
        return None;
    }
    let receipt = fs::read_to_string(path).ok()?;
    let (model, voices) = receipt.strip_suffix('\n')?.split_once('\n')?;
    Some((decode(model)?, decode(voices)?))
}

pub fn install(roots: &Roots, engine: Engine, progress: &Progress) -> Result<PathBuf> {
    let output = roots.managed(engine);
    ensure!(
        roots.managed_pack(engine) == ManagedPack::Vacant,
        "The managed path is not available. No files were replaced."
    );
    progress.phase.store(CONTACTING, Ordering::Relaxed);
    let client = client()?;
    let pack = get_catalog(&client, engine)?;
    let replay_receipt = format!("{}\n{}\n", pack.engine.sha256, pack.voices.sha256);
    progress
        .total
        .store(pack.engine.bytes + pack.voices.bytes, Ordering::Relaxed);
    let parent = output.parent().context("Invalid model destination")?;
    fs::create_dir_all(parent)?;
    let scratch = tempfile::Builder::new()
        .prefix(".vie-model-")
        .tempdir_in(parent)?;
    let staged = scratch.path().join("model");
    fs::create_dir(&staged)?;
    let mut written = 0;
    let mut names = HashSet::new();
    for (part, spec) in PARTS.into_iter().zip([pack.engine, pack.voices]) {
        progress.check()?;
        let archive = scratch.path().join("download.zip");
        progress.phase.store(TRANSFERRING, Ordering::Relaxed);
        let response = client
            .get(spec.url.clone())
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .with_context(|| format!("Download {part} archive"))?;
        if let Some(length) = response.content_length() {
            ensure!(
                length == spec.bytes,
                "Incorrect Content-Length for model ZIP."
            );
        }
        stream_verified(response, File::create(&archive)?, &spec, progress)?;
        progress.phase.store(EXTRACTING, Ordering::Relaxed);
        extract(
            File::open(&archive)?,
            &staged,
            part,
            engine,
            progress,
            &mut written,
            &mut names,
        )?;
        fs::remove_file(archive)?;
    }
    ensure!(
        staged.join(engine.required_model_file()).is_file(),
        "Download does not contain the main model file."
    );
    progress.check()?;
    progress.phase.store(FINISHING, Ordering::Relaxed);
    fs::write(staged.join(REPLAY_RECEIPT), replay_receipt)?;
    fs::write(staged.join(MARKER), engine.model_id())?;
    fs::rename(staged, &output).context("Promote verified model into app storage")?;
    Ok(output)
}

pub fn remove_managed(roots: &Roots, engine: Engine) -> Result<()> {
    ensure!(
        roots.managed_pack(engine).can_remove(),
        "Refusing to delete a model not installed by Vie."
    );
    fs::remove_dir_all(roots.managed(engine)).context("Remove app-managed model")
}

fn parse_url<'de, D: serde::Deserializer<'de>>(value: D) -> Result<Url, D::Error> {
    let raw = String::deserialize(value)?;
    Url::parse(&raw).map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    fn fixture(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn spec(bytes: &[u8]) -> ArchiveSpec {
        ArchiveSpec {
            url: Url::parse("https://github.com/dhhieu113pro/dhhieu113pro.github.io/releases/download/tts-engines-v1/kokoro-engine.zip").unwrap(),
            bytes: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(bytes)),
        }
    }

    #[test]
    fn requires_the_expected_release_asset_origin_size_and_hash() {
        let mut asset = spec(b"verified");
        assert!(archive_origin(&asset, Engine::Kokoro, "engine").is_ok());
        assert!(archive_origin(&asset, Engine::Supertonic, "engine").is_err());
        assert!(archive_origin(&asset, Engine::Kokoro, "voices").is_err());
        let progress = Progress::default();
        let mut received = Vec::new();
        stream_verified(&b"verified"[..], &mut received, &asset, &progress).unwrap();
        assert_eq!(received, b"verified");
        assert_eq!(progress.received.load(Ordering::Relaxed), asset.bytes);
        assert!(
            stream_verified(&b"too long!"[..], Vec::new(), &asset, &Progress::default()).is_err()
        );
        assert!(stream_verified(&b"short"[..], Vec::new(), &asset, &Progress::default()).is_err());
        assert!(
            stream_verified(&b"modified"[..], Vec::new(), &asset, &Progress::default()).is_err()
        );
        asset.url.set_host(Some("evil.example")).unwrap();
        assert!(archive_origin(&asset, Engine::Kokoro, "engine").is_err());
        progress.cancelled.store(true, Ordering::Relaxed);
        assert!(stream_verified(&b"verified"[..], Vec::new(), &asset, &progress).is_err());
    }

    #[test]
    fn extracts_only_scoped_files_and_separates_license_notices() {
        let tmp = tempfile::tempdir().unwrap();
        let progress = Progress::default();
        let model = fixture(&[
            ("kokoro/onnx/model.onnx", b"model"),
            ("licenses/LICENSE.txt", b"notice"),
        ]);
        let voices = fixture(&[
            ("kokoro/voices/af_heart.bin", b"voice"),
            ("licenses/LICENSE.txt", b"notice2"),
        ]);
        let mut written = 0;
        let mut names = HashSet::new();
        let engine = Engine::Kokoro;
        for (part, data) in PARTS.into_iter().zip([&model, &voices]) {
            extract(
                Cursor::new(data),
                tmp.path(),
                part,
                engine,
                &progress,
                &mut written,
                &mut names,
            )
            .unwrap();
        }
        assert_eq!(
            fs::read(tmp.path().join("kokoro/onnx/model.onnx")).unwrap(),
            b"model"
        );
        assert_eq!(
            fs::read(tmp.path().join("licenses/engine/LICENSE.txt")).unwrap(),
            b"notice"
        );
        assert_eq!(
            fs::read(tmp.path().join("licenses/voices/LICENSE.txt")).unwrap(),
            b"notice2"
        );
        assert!(
            extract(
                Cursor::new(&model),
                tmp.path(),
                "engine",
                engine,
                &progress,
                &mut written,
                &mut names
            )
            .is_err()
        );
        for path in [
            "../../escape",
            "/absolute",
            "kokoro/../escape",
            "kokoro/COM1.zip",
            "kokoro/model.",
            "foreign/file",
        ] {
            let malicious = fixture(&[(path, b"no")]);
            assert!(
                extract(
                    Cursor::new(malicious),
                    tmp.path(),
                    "engine",
                    engine,
                    &progress,
                    &mut written,
                    &mut names
                )
                .is_err(),
                "{path}"
            );
        }
    }

    #[test]
    fn only_uses_managed_pack_when_marker_and_model_exist() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = Roots {
            app_data: tmp.path().to_owned(),
            configured: None,
            developer: tmp.path().join("dev"),
        };
        let engine = Engine::Kokoro;
        let managed = roots.managed(engine);
        let model = managed.join(engine.required_model_file());
        fs::create_dir_all(model.parent().unwrap()).unwrap();
        fs::write(&model, b"model").unwrap();
        assert_eq!(roots.resolve(engine).0, Source::Missing);
        fs::write(managed.join(MARKER), engine.model_id()).unwrap();
        assert_eq!(roots.resolve(engine), (Source::Installed, managed.clone()));
        fs::remove_file(model).unwrap();
        assert_eq!(roots.managed_pack(engine), ManagedPack::Damaged);
        assert_eq!(roots.resolve(engine).0, Source::Missing);
        // A fallback can synthesize, but it does not own the damaged managed path.
        let developer_model = roots.developer.join(engine.required_model_file());
        fs::create_dir_all(developer_model.parent().unwrap()).unwrap();
        fs::write(developer_model, b"external").unwrap();
        assert_eq!(roots.resolve(engine).0, Source::Developer);
        let external = Roots {
            configured: Some(tmp.path().join("external")),
            ..roots
        };
        let configured_root = external.configured.as_ref().unwrap();
        let configured_turbo = configured_root.join(Engine::Turbo.required_model_file());
        fs::create_dir_all(configured_turbo.parent().unwrap()).unwrap();
        fs::write(&configured_turbo, b"configured Turbo").unwrap();
        assert_eq!(
            external.resolve(Engine::Turbo),
            (Source::Configured, configured_root.clone())
        );
        assert_eq!(
            external.resolve(Engine::Supertonic),
            (Source::Missing, external.managed(Engine::Supertonic))
        );
        fs::write(managed.join(engine.required_model_file()), b"model").unwrap();
        assert_eq!(
            external.resolve(engine),
            (Source::Installed, managed.clone())
        );
        let foreign = external.managed(Engine::Turbo);
        fs::create_dir_all(&foreign).unwrap();
        fs::write(foreign.join(MARKER), engine.model_id()).unwrap();
        assert_eq!(external.managed_pack(Engine::Turbo), ManagedPack::Blocked);
        assert!(remove_managed(&external, Engine::Turbo).is_err());
        remove_managed(&external, engine).unwrap();
        assert!(foreign.is_dir());
        assert!(!external.managed(engine).exists());
        assert_eq!(external.managed_pack(engine), ManagedPack::Vacant);
        assert_eq!(external.resolve(engine).0, Source::Developer);
        assert!(configured_turbo.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_linked_models_parent_even_with_an_ownership_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let external = tmp.path().join("external-models");
        let engine = Engine::Turbo;
        let pack = external.join(engine.model_id());
        fs::create_dir_all(&pack).unwrap();
        fs::write(pack.join(MARKER), engine.model_id()).unwrap();
        std::os::unix::fs::symlink(&external, tmp.path().join("Models")).unwrap();
        let roots = Roots {
            app_data: tmp.path().to_owned(),
            configured: None,
            developer: tmp.path().join("dev"),
        };
        assert_eq!(roots.managed_pack(engine), ManagedPack::Blocked);
        assert!(remove_managed(&roots, engine).is_err());
        assert!(install(&roots, engine, &Progress::default()).is_err());
        assert!(pack.join(MARKER).is_file());
    }
}
