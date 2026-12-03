# CIT Studio layout in native GPUI

Reference: the React `cit-ui` bundled by the legacy Tauri build at `vieneu-rs@8bb5181da54bcf1aa1253ad453c5ddbdec7c72dd`. This is a native interpretation of the layout and workflows, not a webview, a pixel-identical copy, or full backend parity.

| CIT surface | Native layout |
| --- | --- |
| Shared shell | Create, Library, and System groups; compact icon rail; engine, theme, and locale controls; shared playback status and export bar. |
| Text to speech | Script and TXT actions on the left, preset search and filters, language, speed, and generation in the voice inspector. |
| Lecture | Source, Voice, Export, and Outline stages, slide editing, a preview, local drafts, and supported local exports. |
| Video dubbing | Source video first, subtitle editor, then voice, generation progress, and export. Local MP4/MOV and SRT/WebVTT only. |
| Dialogue | Side-by-side script and speaker assignments with controls for turn spacing and generation; stacks at compact widths. |
| Document reader | Local file and section navigation beside extracted text, copy, voice settings, generation, and edit-in-Studio. |
| Batch | Script and voice controls beside the ordered file queue and ZIP exports. |
| Custom voices | VieNeu Turbo WAV enrollment with explicit rights confirmation, a saved-voice list, Studio selection and confirmed deletion. |
| Compose | Scene editing and ordering beside a local still preview, voice controls, and MP4 export. |
| Pronunciation | Editable rule rows with match-case, CSV import/export and editing, validation, and explicit Save. |
| History | Searchable take list beside a detail panel with restore and confirmed deletion. |
| Settings and About | Grouped preferences and engine cards, plus a separate app information view. |

The shared picker uses only existing preset IDs and compatible text languages. Browsing does not use the network or synthesize speech. Explicit audition speaks a short localized 1× sample through the local worker without creating a take, changing the script, or switching the selected voice. Cancel discards a pending result; an already-running model call can finish silently.

Deliberately not copied: remote providers, a remote-access server, the old updater, unsupported synthesis controls, legacy visual templates, and unported transcription/translation. See [acceptance](acceptance.md) for test coverage and remaining platform work.
