# Vie Voices: Windows x64 MSIX

The Store display name is **Vie Voices**. This path builds an **unsigned x64 MSIX** with the native desktop app, the pinned ONNX Runtime and SEA G2P DLLs, and their notices. The Microsoft Store signs MSIX submissions. No signing key is needed for the build, and nothing is uploaded to Partner Center by the build. The package has no speech weights, preset audio, or FFmpeg binaries. Engine packs are installed from Setup; MP3 and video export need a compatible FFmpeg installation on the app's PATH.

## Build on GitHub Actions

1. Reserve **Vie Voices** in [Partner Center](https://partner.microsoft.com/dashboard/). Under **Product management → Product identity**, copy the three exact values into the private desktop repo's **Settings → Secrets and variables → Actions → Variables**.

   | Repository variable | Partner Center field |
   | --- | --- |
   | `VIE_MSIX_PACKAGE_NAME` | `Package/Identity/Name` |
   | `VIE_MSIX_PUBLISHER` | `Package/Identity/Publisher` |
   | `VIE_MSIX_PUBLISHER_DISPLAY_NAME` | `Package/Properties/PublisherDisplayName` |

   Do not substitute an example identity. These are not credentials.

2. Add the Actions secret `VIE_CORE_READ_TOKEN` with **Contents: Read** access to `dhhieu113pro/vie`, the private dependency. Scope it to that repo. Do not paste the token into a message or commit. This is not a Store credential. The workflow resolves dependencies before testing/building offline, and does not persist the token in checkouts.
3. Run **Actions → Vie Voices Windows MSIX → Run workflow** on the default branch. Pick a monotonically increasing package version, such as `1.0.0.0` for the first build; the fourth component is reserved for the Store. The artifact contains the `VieVoices-x64-<version>.msix` and the Cargo lockfile used for the build. The logs show the MSIX SHA-256. Keep that lockfile with the candidate; first-time dependency resolution is not pinned by a checked-in desktop lockfile yet.

## Package locally on Windows

Use the [source build prerequisites](../README.md#run-from-source), Python 3.11+ and the Windows SDK with `MakeAppx.exe`. Prepare the pinned Vie core's native tools using its `scripts/prepare-desktop.py win_amd64`. Run with `GITHUB_ENV` pointing to a local file, then set the reported `ORT_DYLIB_PATH` and `SEA_G2P_LIB` in PowerShell. Set `SOXR_INSTALL_DIR` to that checkout's `third_party/soxr-install` and `LIBCLANG_PATH` to the installed LLVM `bin` folder. Set the three identity variables above in the local PowerShell environment. Then, from the desktop repo:

```powershell
$env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
cargo build --release --target x86_64-pc-windows-msvc
if ($LASTEXITCODE) { throw 'Build failed' }
python scripts/msix-notices.py --core "../vie" --ort "$env:ORT_DYLIB_PATH" --output .msix-notices
if ($LASTEXITCODE) { throw 'Notice collection failed' }
python scripts/build-msix.py --name "$env:VIE_MSIX_PACKAGE_NAME" --publisher "$env:VIE_MSIX_PUBLISHER" --publisher-display-name "$env:VIE_MSIX_PUBLISHER_DISPLAY_NAME" --version 1.0.0.0 --exe target/x86_64-pc-windows-msvc/release/vie-desktop.exe --ort "$env:ORT_DYLIB_PATH" --sea "$env:SEA_G2P_LIB" --licenses .msix-notices --output dist/VieVoices-x64-1.0.0.0.msix
```

Change `../vie` to the path of the pinned core checkout. Use fresh output paths on subsequent runs. `python scripts/test-msix.py` exercises manifest and payload staging without a Windows SDK.

## Clean Windows install and certification smoke

Sideloading on a clean x64 VM may not resolve dependencies the way Store delivery does. Use the [Microsoft retail Desktop Bridge framework](https://learn.microsoft.com/troubleshoot/developer/visualstudio/cpp/libraries/c-runtime-packages-desktop-bridge). Check for the x64 `Microsoft.VCLibs.140.00.UWPDesktop` package at version `14.0.30704.0` or newer. If it is missing, supply the matching Microsoft framework when installing the trusted test-signed package. For example:

```powershell
Get-AppxPackage -Name 'Microsoft.VCLibs.140.00.UWPDesktop' |
    Select-Object Name, Version, Architecture
Add-AppxPackage -Path '.\VieVoices-test-signed.msix' -DependencyPath '.\Microsoft.VCLibs.x64.14.00.Desktop.appx'
```

Use the actual path to the retail framework on the VM. Skip `-DependencyPath` if a compatible framework is already available. Record the installed dependency and app versions with the smoke result.

## Before submission

- Verify that the package opens from Start on a clean disposable Windows x64 machine with neither source-build environment variables nor a dev checkout. For local install/certification testing, sign a **separate test copy** with a trusted test certificate whose subject matches the package publisher. Keep the original artifact unchanged. A Store build cannot be validated by launching the executable alone.
- Install a permitted engine in Setup, generate and play a WAV with networking disabled after setup, export a file, then relaunch and verify that History and settings persist. Check an update with a higher package version and the same identity. If advertising MP3 or video exports, test them from the installed app with FFmpeg available.
- Run [Windows App Certification Kit](https://learn.microsoft.com/windows/uwp/debug-test-perf/windows-app-certification-kit). Compare the package identity with Partner Center again and upload the validated `.msix` on the [Packages page](https://learn.microsoft.com/windows/apps/publish/publish-your-app/msix/upload-app-packages). A manually created MSIX is accepted there; the workflow does not produce a `.msixupload` file.
- Review the Store's [full-trust capability](https://learn.microsoft.com/windows/apps/package-and-deploy/app-capability-declarations) and explain that the native Win32 app uses normal user permissions for the editor, local documents, audio and export. Confirm a public privacy-policy link appropriate for Windows and review exact engine redistribution terms before submission.

### Store content and licensing review

- Review [Store policy §11.16](https://learn.microsoft.com/windows/apps/publish/store-policies#1116-live-generative-ai-content) for the shipped app. It has no stated offline exemption. Disclose user-input speech synthesis and, if enabled, local WAV-based voice enrollment in the listing and in Partner Center. Prepare English and Vietnamese descriptions for the languages declared in the manifest. Say which features require an engine download or optional FFmpeg.
- Verify a way to report inappropriate generated content to the developer and a process to review those reports. A monitored private route should be reachable by users without asking for their script, reference recording or generated audio by default. Do not claim the route is operational until an end-to-end test passes.
- Review [LGPL 2.1 §6](https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html#SEC1) for the exact SoXR build. The pinned Windows recipe builds a static archive and the pinned Rust binding prefers static linking. Confirm this in the actual linked build. The notices and Cargo lockfile are not a relinking kit. Before public distribution, document and verify a suitable distribution route for the specific executable, such as provision of corresponding library source and relinkable application materials. If evaluating a DLL instead, verify that recipients can use a compatible modified library with the chosen packaging; an MSIX's installed files are protected. Keep the private smoke separate from this release gate.
