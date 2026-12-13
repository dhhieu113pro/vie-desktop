# Local speaker detection

In Dubbing, import a video and open Speakers. Choose the number of distinct voices, including any narrator, or leave Speaker count on Auto for an estimate. Click Detect speakers to apply the setting. A fixed count can reduce false splits, but check the original clips for incorrect grouping. The first run downloads about 47 MB from the Sherpa-ONNX GitHub releases. Vie verifies both models with SHA-256 and caches them under Models/speakers in the application data directory. Audio is processed locally on the CPU. No Python installation is needed.

Groups are numbered in order of first appearance and displayed by total speaking time. Use Original to hear a sample. Solo and Mute filter playback by time, including any music or simultaneous voices in those intervals. They do not change the exported audio. These groups are estimates and do not identify names or gender.

Load subtitles or run Whisper. Vie adds up the overlap between each cue and each speaker. To correct a line, pause inside the cue and choose a speaker in the Speakers tab. Select a compatible voice for each group before rendering. Groups without a choice and cues without detected speech use the Dub tab voice. To combine groups, choose the same voice for both. Re-render after changing voices. Dubbed previews use the latest generated take and its actual rendered timings.

Assignments are held in memory for the current source. Re-running detection, clearing assignments, replacing the source or quitting resets them. One cue uses one voice. Split lines containing multiple speakers before assigning them. The existing renderer still delays overlapping lines.

## Windows builds

Keep sherpa-onnx-c-api.dll, onnxruntime.dll and onnxruntime_providers_shared.dll from the Sherpa shared build beside the executable. With a separate Cargo build directory, these DLLs are in the build profile directory and must also be copied into the distribution directory. Keep the synthesis runtime under runtime/ as before. An outdated system ONNX runtime can crash the detector if the matching DLL is missing.

For a local integration test set VIE_WHISPER_TEST_VIDEO to an MP4 and VIE_WHISPER_TEST_DATA to a disposable data directory. Put FFmpeg and ffprobe on PATH and ensure the matching DLLs are next to the test executable. Run `cargo test --release real_speakers -- --ignored --nocapture`. The test writes turns.json in the test directory with start and end milliseconds and zero-based speaker IDs.
