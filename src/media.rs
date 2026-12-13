use anyhow::{Context as _, Result, bail, ensure};
use std::{
    ffi::OsStr,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const LOCAL: &[&str] = &["-protocol_whitelist", "file,pipe"];

pub(crate) fn command(name: &str) -> Command {
    let executable = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
        .filter(|exe| exe.is_file());
    match executable {
        Some(exe) => Command::new(exe),
        None => Command::new(name),
    }
}

pub fn check(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Media export cancelled.");
    Ok(())
}

pub fn ffmpeg(
    dir: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut command = command("ffmpeg");
    command
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args);
    run(
        command,
        "FFmpeg",
        dir,
        Stdio::null(),
        cancel,
        Duration::from_secs(600),
    )
}

pub fn ffprobe(
    dir: &Path,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    let mut capture = tempfile::tempfile_in(dir)?;
    let mut command = command("ffprobe");
    command.args(["-v", "error"]).args(args);
    run(
        command,
        "ffprobe",
        dir,
        Stdio::from(capture.try_clone()?),
        cancel,
        Duration::from_secs(20),
    )?;
    capture.seek(SeekFrom::Start(0))?;
    let mut output = Vec::new();
    capture.take(16_385).read_to_end(&mut output)?;
    ensure!(
        output.len() <= 16_384,
        "Unexpectedly large media probe response."
    );
    Ok(output)
}

pub(crate) fn run(
    command: Command,
    name: &str,
    dir: &Path,
    stdout: Stdio,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<()> {
    run_with_poll(command, name, dir, stdout, cancel, timeout, || {})
}

pub(crate) fn run_with_poll(
    command: Command,
    name: &str,
    dir: &Path,
    stdout: Stdio,
    cancel: &AtomicBool,
    timeout: Duration,
    poll: impl FnMut(),
) -> Result<()> {
    run_logged(
        command,
        name,
        dir,
        stdout,
        cancel,
        timeout,
        tempfile::tempfile_in(dir)?,
        poll,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_logged(
    mut command: Command,
    name: &str,
    dir: &Path,
    stdout: Stdio,
    cancel: &AtomicBool,
    timeout: Duration,
    mut log: File,
    mut poll: impl FnMut(),
) -> Result<()> {
    check(cancel)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::from(log.try_clone()?))
        .spawn()
        .with_context(|| format!("Could not start {name}. Install it and add it to PATH."))?;
    let start = Instant::now();
    let status = loop {
        if let Err(error) = check(cancel).and_then(|()| {
            ensure!(start.elapsed() < timeout, "{name} timed out.");
            Ok(())
        }) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                poll();
                break status;
            }
            Ok(None) => {
                poll();
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).with_context(|| format!("Waiting for {name}"));
            }
        }
    };
    if !status.success() {
        log.seek(SeekFrom::Start(0))?;
        let mut bytes = Vec::new();
        log.take(2_048).read_to_end(&mut bytes)?;
        bail!(
            "{name} failed ({status}): {}",
            String::from_utf8_lossy(&bytes).trim()
        );
    }
    Ok(())
}

/// Leave the destination intact if rendering or cancellation fails. With
/// replace=false, even a file created after the chooser was closed is protected.
pub fn publish_file(
    source: &Path,
    destination: &Path,
    cancel: &AtomicBool,
    replace: bool,
) -> Result<()> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let mut source = File::open(source)?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        check(cancel)?;
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        staged.write_all(&buffer[..n])?;
    }
    check(cancel)?;
    if replace {
        staged.persist(destination)?;
    } else {
        staged
            .persist_noclobber(destination)
            .context("Could not save the new media file without replacing an existing file.")?;
    }
    Ok(())
}
