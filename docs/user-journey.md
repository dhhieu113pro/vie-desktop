# Vie Desktop: user-journey test matrix

Run `bash scripts/test-user-journey.sh` from a Linux checkout with the normal Rust build dependencies, FFmpeg, FFprobe, and the necessary H.264/AAC/MP3 encoders. Each run starts with an empty local profile and scratch files. It drives the native GPUI controls, supplies test responses to file choosers and confirmations, and writes real output files using synthetic test audio. It does not measure speech quality or verify a platform's visible file-picker window.

| Screen | User steps exercised | Not established by this test |
| --- | --- | --- |
| Settings / Setup | Switch to English and Dark and verify persistence. Cancel then confirm removal of an incomplete pack installed by Vie; Download becomes available, and unrelated models, takes and custom voices remain. | Fresh download, pause, resume, pack setup/removal on a physical machine. |
| Text to Speech | Cancel file open without changing the editor; import TXT; select a preset; verify fixed Turbo speed and change/reset Kokoro speed; generate and export WAV and MP3. | Audible playback or preview quality through speakers. |
| Custom Voices | In a separate guarded Linux run, canceled file selection, opened a synthetic reference WAV, checked rights gating, enrolled and used the voice, reopened Vie, synthesized a new sentence, canceled then confirmed deletion, and found the retained take in History by voice name before deletion and after reopening. | Real platform chooser, audible quality on hardware, and macOS/Windows are unverified. |
| Batch | Import a two-item TXT script, enable captions, generate both items, and save a WAV/SRT ZIP with all four files. | Pause and resume of a long job under load. |
| Dialogue | Type one turn, add a speaker, type their turn, generate joined audio, and save WAV. | Listening quality and exact voice matching on hardware. |
| Subtitles & Dubbing | Choose a local MP4, import SRT, generate speech, export adjusted SRT and dubbed MP4. | Live video playback, longer clips, and OS-specific file choosers. |
| Documents | Open TXT, copy the extracted text, and generate a section. | Native chooser: PDF and DOCX parsing have separate tests, not this full click path. |
| Pronunciation | Enter a word and reading, add the rule, save it, and inspect the stored CSV. | Audibly evaluating the pronunciation from speakers. |
| Lecture | Open the outline, add a slide, save a two-slide draft, and export HTML. | Narrated MP4 has separate FFmpeg tests; not this full click path. |
| Compose | Confirm JSON import, open a two-scene project, reorder, save a draft, and render MP4. | Unsupported remote assets and legacy visual templates. |
| History | Search, select, restore to Studio, cancel deletion, then delete a scratch take and verify the exported copy survives. Check takes on restart. | No touch on existing user data; only the isolated profile is tested. |
| About | Open About and follow the engine shortcut to Setup. | No installer or updater is included in this workflow. |

For layout checks at wide English/light and compact Vietnamese/dark sizes, run `bash scripts/smoke-ui.sh`. For the separate guarded Linux engine result, see [offline runtime verification](offline-runtime.md). Test native OS choosers, physical playback, engine installation on a fresh device, and Windows/macOS builds before release.
