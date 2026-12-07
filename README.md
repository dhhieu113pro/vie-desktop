# Vie Voices

Native GPUI port of Voice Studio. The app calls the pinned Vie Rust core in-process, without Tauri, a webview, a loopback server, or a cloud synthesis service.

The first vertical slice is **Studio → Generate → Play / Export WAV**, with engine-aware controls, TXT import, saved preferences, and local take history. Batch Studio accepts pasted text or TXT with the old `[P1]` markers and exports ordered WAV or MP3 archives with optional matching sentence-timed SRT files. MP3 ZIP needs FFmpeg with `libmp3lame`; either archive can be cancelled and the original takes are kept. Within the session, Resume / retry skips completed items when the script and voice settings are unchanged. Dialogue Studio accepts legacy `Name:` or `[Name]:` scripts, can insert the next speaker marker, assigns voices per speaker, and joins turns into one WAV with adjustable pauses. Indent a line with a colon to keep it in the current turn. Subtitle dubbing accepts SRT and WebVTT, retains timing where possible, and saves the generated WAV and adjusted SRT. The selected subtitle take can also replace the audio of a local MP4 or MOV and export a new MP4 with selectable adjusted captions. The pronunciation dictionary accepts the old CSV format and applies saved rules to local synthesis. Documents imports text PDFs, DOCX, and UTF-8 TXT locally, with page or section navigation and speech. Scanned PDFs need OCR beforehand; convert legacy Word .doc to .docx first. Lecture Studio supports local slide drafts, simple document outlines, editable titles and narration, portable project JSON, HTML slides, narration WAV, and narrated 16:9 MP4 with visible titles and bullets. Lecture does not use AI outline providers or render legacy slide templates. Compose supports ordered scenes, title cards and optional local JPG/PNG/WebP stills, local narration, and landscape or portrait MP4 export. The interface supports Vietnamese and English. The monochrome theme control cycles System, Light, and Dark, and saves your choice. See [the migration plan](docs/port-plan.md) and [acceptance checklist](docs/acceptance.md) for remaining work and verification.

**[Custom Voices](docs/voice-cloning.md)** clones a voice from a local WAV with VieNeu Turbo. Vie stores only the derived voice, and it stays available in Studio after restart.

The [Documents workflow](docs/reader-workflow.md) supports local editing and playback from the selected page or section without changing the imported file.

## Screenshots

Captured from the native GPUI app on Linux using sample projects and text. Click any screenshot to see it full size.

### Voice Studio

[![Voice Studio in light mode with the script editor and Vietnamese voice picker](docs/screenshots/studio.webp)](docs/screenshots/studio.webp)

### Subtitles and video dubbing

[![Subtitle dubbing in light mode with editable cues and video export controls](docs/screenshots/subtitles.webp)](docs/screenshots/subtitles.webp)

### Dialogue and document reader

| Dialogue Studio | Document reader |
| --- | --- |
| [![Dialogue Studio in Vietnamese dark mode with a marked script and speaker voices](docs/screenshots/dialogue.webp)](docs/screenshots/dialogue.webp) | [![Document reader in Vietnamese dark mode showing the second section of a sample text file](docs/screenshots/documents.webp)](docs/screenshots/documents.webp) |

## Windows MSIX

See the [Microsoft Store build and validation guide](docs/windows-msix.md) to create a Windows x64 MSIX for Vie Voices.

## Run from source

Building requires Rust 1.100 or newer, Git access to the public `dhhieu113pro/vie` repo, and the [GPUI Kit platform prerequisites](https://github.com/longbridge/gpui-kit/tree/57db94a3eaa74709237dfb37c61e764759b1906e). The desktop client also needs SoXR and a working audio output device.

- **Linux:** install `build-essential`, `cmake`, `pkg-config`, `libclang-dev`, `libsoxr-dev`, `libasound2-dev`, `libfontconfig-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libx11-dev`, `libxcb1-dev`, and `libwayland-dev`. Run in a local desktop session with working graphics and audio.
- **macOS:** install Xcode command-line tools, CMake, pkg-config and SoXR (`brew install cmake pkg-config libsoxr`).
- **Windows:** use a Visual Studio Build Tools MSVC environment. Follow the core desktop setup for the matching Windows target and use its `SOXR_INSTALL_DIR`. The Cargo manifest applies the upstream Vie patch for MSVC SoXR discovery.

On Windows x64, **Setup → Inference device → Download CUDA support** downloads and verifies the optional NVIDIA runtime in the app’s data folder. Switching between **Prefer GPU** and **CPU** applies to the next generation. If the app already loaded the CPU-only runtime before the first CUDA installation, restart once to load the CUDA-capable runtime. Vie uses CPU inference when CUDA cannot initialize. An explicit `ORT_DYLIB_PATH` still selects the runtime for source builds.

Use the pinned [Vie integration guide](https://github.com/dhhieu113pro/vie/blob/bbf703220a45a8e71b1c41dd9d42351371b18640/docs/integrating.md#build-native-runtime-files) to prepare ONNX Runtime and G2P. **Setup → Download and install** installs official checksummed model and voice packs into Vie’s app data folder. If `VIE_MODELS_DIR` contains an engine’s model, Vie uses that copy. Other engines can still use app-managed packs. For manual installation, use the model setup scripts in that Vie checkout. For example, on Linux x64:

```sh
# In the pinned Vie core checkout
env_file="$(mktemp)"
GITHUB_ENV="$env_file" python3 scripts/prepare-desktop.py manylinux_2_28_x86_64
while IFS= read -r entry; do export "$entry"; done < "$env_file"
rm "$env_file"

# Pick a new, nonexistent directory. Choose Kokoro in the app for this pack.
export VIE_MODELS_DIR="$HOME/vie-kokoro-models"
python3 scripts/fetch-hosted-pack.py kokoro "$VIE_MODELS_DIR"

# Back in vie-desktop, in the same terminal
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo run
```

For Vietnamese Turbo, install `vieneu-turbo` and set `SEA_G2P_LIB` to the compatible library from `prepare-desktop.py`. The hosted Turbo pack includes the dictionary at its own `sea_g2p.bin`; leave `SEA_G2P_BIN` unset to use that file, or point it to a compatible custom dictionary for a manual installation. Supertonic uses the `supertonic-3` pack. For all engines in one directory, use Vie's `scripts/fetch-smoke-models.py` and set `VIE_MODELS_DIR` to that directory. Model and native library files are not bundled.

Completed takes are stored under the OS's local application data directory in `Vie Studio` (override with `VIE_DESKTOP_DATA_DIR`). Take history stores the original script for new takes so it can be restored, along with a short excerpt and playback metadata. Scripts and audio stay in your app-data folder. History can search takes and delete the selected app-owned files without removing exported copies. Speech is synthesized locally. Vie Desktop explicitly disables ONNX Runtime telemetry before opening any model session.

For **Compose → Export MP4** or **Lecture → Export lecture MP4**, install FFmpeg on PATH with libx264, AAC, and drawtext with a working default font (typically via fontconfig). No FFmpeg executable is bundled. Silent scenes last two seconds; narrated scenes extend to fit the speech. Saving a local Compose draft records image paths, not copies, so keep the source images available. Lecture video uses the notes or falls back to the slide’s text, and keeps each slide visible long enough for the narration. Split overly dense slides; video export will not silently drop bullets. Use **Compose → Open JSON project** to read exported Vie text projects or older Voice Studio Shorts/YouTube scripts; `--open-compose PROJECT.json` opens one at launch. **Export text project** saves scene titles, narration, order, and aspect ratio, but no image paths, stills, provider/voice settings, or templates. Reattach images locally after import. Legacy visual templates and AI providers are not ported.

Select any completed take and choose **Export MP3** to save a compressed copy using the installed FFmpeg `libmp3lame` encoder. The original WAV and its history entry are unchanged. Choose a new MP3 filename.

Open **Subtitles and dubbing → Add new** to start a project. Choose a local MP4/MOV, open or paste SRT/WebVTT, review the cues, and choose a voice. Generate the dubbed audio and export a new MP4, or attach an existing subtitle take selected in History. The gallery keeps each project's source, script, voice settings, and exports, with search and filters by status and video length. Install FFmpeg and ffprobe on PATH for MP4 export. Export replaces the original audio, adds selectable captions, and holds the last frame if the narration runs longer. The workflow supports local videos up to 4 GiB and 30 minutes.

For AI subtitle review, translation, or draft generation, add an ezRouter connection in **Setup → AI Router** with a client API key and a model ID configured in ezRouter. The default base URL is `http://127.0.0.1:20229/v1`.

In a dubbing project, under **Subtitle translation**, choose AI Router or Google Translate and a target language supported by the selected voice engine. Google Translate uses a public endpoint without an API key and sends the subtitle text to Google. Translation keeps the original cue timings. Preview the result, then choose **Apply subtitles** to use it for dubbing.

To dub from YouTube, paste a single video URL under **Source video → YouTube** and choose **Import from YouTube**. Vie uses [yt-dlp](https://github.com/yt-dlp/yt-dlp) from PATH to download a finished MP4 at up to 720p, 300 MB and 30 minutes. A supported JavaScript runtime such as Node.js can be needed for YouTube extraction. The thumbnail appears in the dubbing library when YouTube supplies one.

Vie fills empty subtitles with timed YouTube captions when available. Otherwise it automatically transcribes the source audio locally. For local transcription, put FFmpeg and [whisper-cli](https://github.com/ggml-org/whisper.cpp) on PATH and set `VIE_WHISPER_MODEL` to the absolute path of a multilingual model such as `ggml-base.bin` before launching Vie. If transcription cannot run, Vie keeps the imported video and reports the problem. With the dependencies available, you can import the same URL again to transcribe the cached video.

### macOS media exports

For **Lecture** and **Compose** MP4s with text, use an FFmpeg build that includes `drawtext` with fontconfig. Homebrew’s [standard build](https://github.com/Homebrew/homebrew-core/blob/HEAD/Formula/f/ffmpeg.rb) does not currently include it; [`ffmpeg-full`](https://formulae.brew.sh/formula/ffmpeg-full) does. It is keg-only, so installing it does not necessarily change which commands Vie finds.

```sh
brew install ffmpeg-full
export PATH="$(brew --prefix ffmpeg-full)/bin:$PATH"
command -v ffmpeg
command -v ffprobe
ffmpeg -hide_banner -filters | grep -w drawtext
ffmpeg -hide_banner -encoders | grep -E ' (libx264|aac|libmp3lame) '
# Confirm drawtext and all three encoder names are listed.
# Launch Vie from this same shell after setting up the native runtime above.
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo run
```

On Intel Macs, check Homebrew’s available builds or supply another build with the same capabilities. A terminal PATH check does not cover an app launched from Finder. See the [native export checklist](docs/acceptance.md#macos-media-export-smoke).

## Checks

```sh
cargo fmt --check
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo check --all-targets
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo test
# Optional MP4 end-to-end test with FFmpeg and ffprobe on PATH.
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo test makes_two_ordered_scenes_and_an_audio_stream -- --ignored
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo test exports_lecture_with_visible_bullets_and_ordered_voice -- --ignored
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo test replaces_audio_and_muxes_adjusted_captions_without_truncating_speech -- --ignored
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo test encodes_saved_pcm_as_mp3_without_changing_original -- --ignored
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo test archives_mp3_with_matching_captions_and_stable_original_indices -- --ignored
# With the matching packs and native runtime configured, write test WAVs at new paths.
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo run -- --smoke kokoro /tmp/vie-kokoro.wav
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo run -- --smoke vieneu-turbo /tmp/vie-turbo.wav
CARGO_NET_GIT_FETCH_WITH_CLI=true cargo run -- --smoke supertonic-3 /tmp/vie-supertonic.wav
```

Desktop acceptance: launch, switch interface languages, select an installed model, type or paste a short script, generate, play/pause, export to a new WAV, and reopen Studio to check that the take remains in History. Check missing-model errors and keyboard selection independently. Verify on macOS and Windows before distributing builds.
