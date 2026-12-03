# CIT Studio layout parity

The reference is the React `cit-ui` bundled by the old Tauri app at `vieneu-rs@8bb5181da54bcf1aa1253ad453c5ddbdec7c72dd`, especially `src/features/tts/TtsStudio.tsx` and `VoiceSelector.tsx`. The native app follows that UI organization without embedding a web view or exposing a local HTTP service.

| CIT surface | Current native layout and next visual step |
| --- | --- |
| Shared shell | Grouped Create/Library/System navigation, top engine control, shared playback/export footer with cancellable voice audition and neutral light/dark themes. Remaining: header commands, space-efficient navigation on narrower windows, seek and waveform controls, and About. |
| Text to speech | Script editor with TXT import and character count, right-side language/voice/speed/action controls, stacked controls on narrower windows, and per-preset local voice preview. Remaining: playback timeline or waveform and advanced synthesis controls that the native backend actually supports. |
| Lecture | Local title, slides, bullets and narration with exports. Align with CIT’s slide navigation, slide workspace, and inspector. |
| Video dubbing | Local video and subtitles/audio controls. Align with CIT’s media-first workspace and ordered source, cue, voice and export steps. |
| Dialogue | Native marked script and per-speaker preset choices. Align speaker controls, script and per-turn progress with CIT; use the same preset catalog UI where practical. |
| Document reader | Native local file, page/chapter navigation and generation. Align reader and document navigation with CIT and share inspector controls. |
| Batch | Native text import, generation queue, captions, resume and export. Align queue status and actions with CIT and reuse voice inspector controls. |
| Voice cloning | No active route or clone tab yet. Do not display an enabled action for an unavailable capability. |
| Compose video | Native text-based project and exports. Align the scene list, editor, preview and inspector; remote visual assets are outside this UI slice. |
| Pronunciation | Native local dictionary. Align editing rows, validation and save feedback with CIT. |
| History | Native search and playback/export. Align list/detail and restore actions with CIT while preserving delete confirmation. |
| Settings and About | Native engine Setup and header theme/language controls. Align settings groups, model cards and status; add informational About content separately. |

The picker uses only the engine's existing preset IDs and compatible text languages, adds accent-insensitive search and gender filters, and preserves a valid voice on language changes. Browsing does not download or synthesize anything. Explicit preview generates a short localized sample at 1× in memory on the regular offline worker, without writing History or changing the script or current preset. Stop suppresses playback immediately; an already-running local inference call cannot be interrupted. Physical speaker output still needs device verification. These steps are UI work, not evidence of inference or platform parity.
