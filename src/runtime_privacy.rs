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
    let exe = std::env::current_exe()?;
    let packaged = exe.parent().map(|root| root.join("runtime"));
    #[cfg(target_arch = "x86_64")]
    activate_installed_cuda()?;

    // Resolve the installed MSIX payload without depending on Start's working
    // directory or on a user configuring DLL paths. Preserve explicit overrides.
    if let Some(runtime) = packaged {
        for (key, file) in [
            ("ORT_DYLIB_PATH", "onnxruntime.dll"),
            ("SEA_G2P_LIB", "sea_g2p_rs.dll"),
        ] {
            let path = runtime.join(file);
            if std::env::var_os(key).is_none() && path.is_file() {
                // SAFETY: Windows environment mutation is thread-safe, and
                // this runs before either runtime is initialized.
                unsafe { std::env::set_var(key, path) };
                #[cfg(target_arch = "x86_64")]
                if key == "ORT_DYLIB_PATH" {
                    let _ = BUNDLED_CPU_ORT.set(runtime.join(file));
                }
            }
        }
    }
    Ok(())
}

#[cfg(all(windows, target_arch = "x86_64"))]
static BUNDLED_CPU_ORT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

#[cfg(all(windows, target_arch = "x86_64"))]
pub fn can_select_managed_cuda() -> bool {
    std::env::var_os("ORT_DYLIB_PATH").is_none_or(|current| {
        BUNDLED_CPU_ORT
            .get()
            .is_some_and(|bundled| bundled.as_os_str() == current)
    })
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub fn activate_installed_cuda() -> std::io::Result<()> {
    if can_select_managed_cuda()
        && let Ok(store) = crate::studio::TakeStore::open()
        && let Some(runtime) = crate::cuda_runtime::installed(store.root())
    {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(runtime.clone()).chain(std::env::split_paths(&existing)),
        )
        .map_err(std::io::Error::other)?;
        // SAFETY: Windows environment mutation is thread-safe. Select the DLL
        // before ORT initializes, so both device modes use the same library.
        unsafe {
            std::env::set_var("PATH", path);
            std::env::set_var("ORT_DYLIB_PATH", runtime.join("onnxruntime.dll"));
        }
    }
    Ok(())
}
