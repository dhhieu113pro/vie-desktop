const DISABLE_TELEMETRY: &str = "ORT_DISABLE_TELEMETRY";

/// Apply Microsoft's startup switch before any ONNX Runtime library is loaded.
/// The session-level opt-out remains in place as defense in depth.
pub fn before_runtime() -> std::io::Result<()> {
    if std::env::var_os(DISABLE_TELEMETRY).as_deref() == Some(std::ffi::OsStr::new("1")) {
        return Ok(());
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Replace this process with the same executable and arguments rather
        // than mutating the Unix environment after native libraries are linked.
        let exe = std::env::current_exe()?;
        let mut args = std::env::args_os();
        let arg0 = args.next().unwrap_or_else(|| exe.clone().into_os_string());
        Err(std::process::Command::new(exe)
            .arg0(arg0)
            .args(args)
            .env(DISABLE_TELEMETRY, "1")
            .exec())
    }

    #[cfg(windows)]
    {
        // SAFETY: std::env::set_var is always thread-safe on Windows. This
        // runs before application or model initialization.
        unsafe { std::env::set_var(DISABLE_TELEMETRY, "1") };
        Ok(())
    }

    #[cfg(not(any(unix, windows)))]
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Cannot configure ONNX Runtime privacy on this platform",
    ))
}
