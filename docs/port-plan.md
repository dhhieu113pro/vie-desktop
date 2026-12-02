# Voice Studio migration plan

## Baseline and decisions

The Tauri binary in [vieneu-rs](https://github.com/dhhieu113pro/vieneu-rs/tree/8bb5181da54bcf1aa1253ad453c5ddbdec7c72dd) serves `cit-ui/dist` over loopback. Its live Studio starts in `cit-ui/src/features/tts/TtsStudio.tsx`. The older Vue screen is not the source of truth for this port.

- Use [GPUI Kit](https://github.com/longbridge/gpui-kit/tree/57db94a3eaa74709237dfb37c61e764759b1906e) for the actual desktop widgets and window. Preserve the Studio's editor, engine/voice controls, history, and shared transport layout rather than embedding the React app.
- Use the [Vie Rust core](https://github.com/dhhieu113pro/vie/tree/0a884ae8a577d15b433591735f07c38c6052491c) as a Cargo dependency. It provides local inference, not the old Studio's web, job, or project APIs.
- Run synthesis on one dedicated worker. Pass a request snapshot with text, model, voice, language and speed; do not share GPUI state with inference. Retain one loaded model at a time.
- Keep the existing Tauri Studio and its data untouched. Write only to the new app's data directory. No automatic legacy migration or reuse of authentication/remote-access settings.
- Keep bundled dependencies and model files out of Git. Validate upstream model/runtime licenses before packaging them for distribution.

## Scope and order

| Existing workflow | GPUI migration |
| --- | --- |
| Main text-to-speech, engine switch, voice selection, language, speed | First slice: native multiline editor and engine-aware controls, backed by VieNeu Turbo, Kokoro and Supertonic |
| Shared transport, WAV export, saved takes | First slice: play/pause, native Save dialog, local JSON/WAV history. Selected takes can export a new MP3 through local FFmpeg |
| Settings, runtime and model manager | Setup installs app-managed packs using the official HTTPS catalog, byte lengths and SHA-256; supports cancellation and isolated staged installation. Includes confirmed deletion of app-managed packs only. Next: checks for modifications and bundled runtime setup. Engine, voice, language, speed, interface language and System/Light/Dark appearance are saved locally |
| Import/editing aids, pronunciation dictionary, history actions | UTF-8 TXT import is implemented. Local pronunciation dictionary accepts legacy CSV and applies saved replacements to synthesis. History now supports search, restoring new takes’ scripts and confirmed deletion. Next: keyboard shortcuts and full history filters |
| Batch, dialogue, and SRT | Batch supports the original TXT and markers, sequential synthesis, optional sentence-timed SRT alongside WAV or MP3, and matching ZIP names. Audio and captions keep their original item index; the ZIP can be cancelled. Stop and retry preserve completed items within the same session and settings. Dialogue supports both original speaker-marker styles, Add speaker, per-speaker presets, progress, cancellation between turns, and joined WAV. Subtitle dubbing imports SRT/WebVTT, preserves original starts when possible, shifts overlaps rather than cutting speech, and exports WAV and adjusted SRT. Batch seed controls and persistent project editing remain |
| PDF, lecture, Compose, and video dubbing | Documents supports local text PDF, DOCX, and TXT import, page/section navigation and synthesis. OCR and legacy .doc remain separate. Lecture now has native editing, local drafts, text-only legacy JSON import, a document outline, offline slide HTML, narration WAV, and narrated landscape MP4 retaining visible slide titles and bullets. Compose supports a saved local scene draft, scene reordering, still images/title cards, portrait/landscape layouts, native text-only JSON import/export and original script JSON import, and cancellable offline H.264/AAC MP4 export with FFmpeg and optional Vie narration. Video dubbing replaces audio on a selected local MP4/MOV using a subtitle take, adds selectable adjusted captions, and holds the last frame if narration outlasts picture. Lecture visual layouts, legacy Compose templates/AI sources, and dubbing transcription/translation and project management still need workflow ports. These depend on document/media/transcription/project services not supplied by Vie core |
| Voice cloning, providers, remote access, updater | Separate product decisions. Reuse Vie enrollment only with clear consent and local file boundaries; do not bring over a network listener by default |

## Release gates

1. Confirm first-launch layout and keyboard behavior in a real GPUI window on Linux, macOS, and Windows.
2. Generate English and Vietnamese samples from installed local packs, compare sample rate/output against the pinned core examples, and verify clean offline playback and export.
3. Test missing runtime/models, switching engines, malformed/corrupt history, rejected export, and full disk. Keep successful takes accessible after restart.
4. Add signed installers only after native dependency, model license and platform packaging review. This repo is not a replacement for the Tauri app until the required parity workflows are accepted.
