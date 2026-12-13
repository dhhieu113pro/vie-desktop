# Port acceptance

The native GPUI client is available on the private repository's `main`. It is not a drop-in replacement for the Tauri app yet. Build from the pinned source dependencies in the [README](../README.md); the legacy app and its data are unchanged.

## Verified on Linux

System, Light and Dark appearance are selectable. The GPUI window was checked in both monochrome themes, including Dark after an app restart.

| Workflow | Evidence |
| --- | --- |
| Studio, Batch, Dialogue and History | GPUI produced and retained audio takes, including ordered dialogue, bare and bracketed legacy speaker markers, Batch stop/resume and same-base WAV/SRT, and history search, restore and scoped deletion. |
| Documents and Lecture | The GPUI reader opened a multipage PDF and rendered a selected page. Lecture restored a local draft and generated a single ordered narration WAV. |
| Compose and MP4 | GPUI saved reordered scenes and opened an original Compose script. Portable JSON retains scene text and aspect ratio without including image paths or provider settings. FFmpeg tests checked codecs, scene order, visible lecture bullets, captions, and audio alignment. Video dubbing preserved the source file. |
| Audio export | The FFmpeg integration test encoded saved WAVs to MP3 without modifying them, paired correctly numbered MP3 and SRT files in a ZIP, and left no output on failure. |
| Model Setup | The app installed the official checksummed packs. Kokoro, VieNeu Turbo and Supertonic 3 produced non-silent mono PCM at 24, 48 and 44.1 kHz respectively. The Windows and macOS builds do not yet have equivalent coverage. |

Normal Rust tests do not execute ONNX. With FFmpeg and ffprobe installed, `cargo test -- --ignored` exercises exported files using synthetic PCM by default. Keep the real-voice test overrides unset until offline runtime verification is cleared.

## CIT layout and native Linux smoke

Run `bash scripts/smoke-ui.sh` on Linux with a Vulkan driver (Mesa lavapipe works) and the normal build dependencies. The suite renders all 12 views at wide English/Light and compact Vietnamese/Dark sizes, uses native pointer events, and checks generated WAV/SRT fixtures, navigation, draft saves, dictionary editing and settings. The geometry and workflow checks are separate from real inference, and the fixture worker cannot call ONNX. Set `VIE_UI_SMOKE_SCREENSHOTS` to save optional native captures.

The FFmpeg suite separately verifies archive and media output with synthetic PCM. The platform chooser, physical speaker output and installed Windows/macOS apps are still outside this run. See [CIT layout mapping](cit-layout.md).

The [user-journey test matrix](user-journey.md) lists actions and gaps per screen and provides a repeatable first-run workflow test.

## Custom Voices

On Linux, the native workflow passed with the pinned Turbo engine under a verified no-egress process guard, using a model-generated reference WAV. The test exercised simulated file-picker cancellation and selection, rights gating, derivation to a single app-owned file, persistence of the selected voice across reopening, 48 kHz speech from new text, and scoped deletion. The reference WAV and previously generated audio were unchanged.

See [Turbo voice cloning](voice-cloning.md) for the workflow, limits and test separation.

## macOS media export smoke

Pending a native Mac run. Use the [README’s FFmpeg setup](../README.md#macos-media-exports), then record the Mac architecture, OS version, and paths and versions of the FFmpeg pair resolved by the launch environment. After verifying the local speech runtime for that Mac:

1. In **Lecture**, render a short narrated slide with the title `Học Rust: quyền sở hữu` and an accented bullet. Open the exported MP4, inspect the glyphs, and listen for narration.
2. In **Compose**, export a titled silent scene followed by a titled narrated scene. Check title legibility, scene order and that the narration plays to the end.
3. Open the resulting files with `ffprobe` and verify H.264 video and AAC audio. Check a separate MP3 export if that workflow is in scope.
4. Repeat using the normal app launch entry point if testing a package. Passing a Dubbing export alone does not validate text rendering: Dubbing can write selectable captions without using `drawtext`.

## Before replacing the Tauri build

- Verify the runtime offline for each supported platform. Vie sets `ORT_DISABLE_TELEMETRY=1` before initialization and disables telemetry again before opening model sessions. With networking blocked, the pinned Linux library passed synthetic inference and the linked desktop executable passed all three real engine smokes. This does not certify other platforms or a shipped package. See [offline runtime verification](offline-runtime.md).
- Test a clean authenticated checkout and lockfile on each intended OS. Verify native open and save dialogs, audible playback, model install/removal, permissions, cancel and restart, and full-disk failure. Linux testing used a virtual display, not a physical sound device. macOS and Windows builds have not been verified.
- Keep packaging and signing separate from the source port. Audit model, voice, runtime and codec redistribution terms before bundling dependencies.
- Decide which legacy features are release requirements. Legacy visual templates and project management still need release decisions. Dubbing supports local Whisper transcription, translation, and review with OpenAI-compatible providers. The desktop app intentionally does not expose the old remote-access listener or updater.

