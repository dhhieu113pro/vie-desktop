const DISABLE_TELEMETRY: &str = "ORT_DISABLE_TELEMETRY";

/// Apply Microsoft's startup switch before any ONNX Runtime library is loaded.
/// The session-level opt-out remains in place as defense in depth.
pub fn before_runtime() -> std::io::Result<()> {
    #[cfg(windows)]
    set_bundled_windows_runtime()?;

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

#[cfg(windows)]
fn set_bundled_windows_runtime() -> std::io::Result<()> {
    // Resolve the installed MSIX payload without depending on Start's working
    // directory or on a user configuring DLL paths. Preserve explicit overrides.
    let exe = std::env::current_exe()?;
    if let Some(root) = exe.parent() {
        let runtime = root.join("runtime");
        let cuda = runtime.join("cuda");
        let ort = if cuda.join("onnxruntime.dll").is_file()
            && cuda.join("onnxruntime_providers_cuda.dll").is_file()
        {
            cuda.join("onnxruntime.dll")
        } else {
            runtime.join("onnxruntime.dll")
        };
        for (key, path) in [
            ("ORT_DYLIB_PATH", ort),
            ("SEA_G2P_LIB", runtime.join("sea_g2p_rs.dll")),
        ] {
            if std::env::var_os(key).is_none() && path.is_file() {
                // SAFETY: Windows environment mutation is thread-safe, and
                // this runs before either runtime is initialized.
                unsafe { std::env::set_var(key, path) };
            }
        }
        if let Some(directory) = std::env::var_os("ORT_DYLIB_PATH")
            .map(std::path::PathBuf::from)
            .and_then(|path| path.parent().map(std::path::Path::to_owned))
            .filter(|directory| {
                directory.is_absolute()
                    && directory.join("onnxruntime_providers_cuda.dll").is_file()
            })
        {
            let path = std::env::var_os("PATH").unwrap_or_default();
            let paths = std::iter::once(directory).chain(std::env::split_paths(&path));
            let updated = std::env::join_paths(paths).map_err(std::io::Error::other)?;
            // SAFETY: Windows environment mutation is thread-safe, and CUDA
            // dependent DLLs are resolved only after this startup configuration.
            unsafe { std::env::set_var("PATH", updated) };
        }
    }
    Ok(())
}
