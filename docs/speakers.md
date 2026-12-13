# Local speaker detection

In Dubbing, import a video and open Speakers. Choose the number of distinct voices, including any narrator, or leave Speaker count on Auto for an estimate. Click Detect speakers to apply the setting. A fixed count can reduce false splits, but check the original clips for incorrect grouping. CAM++ is the default. It groups similar voices more aggressively to reduce false splits. If distinct characters sound alike, try ERes2Net or set the count manually and run detection again. Initial downloads from the Sherpa-ONNX GitHub releases total about 35 MB for CAM++ or 47 MB for ERes2Net, including the shared segmentation model. Vie verifies both models with SHA-256 and caches them under Models/speakers in the application data directory. Audio is processed locally on the CPU or with [CUDA](speech-cuda.md). No Python installation is needed.

Groups are numbered in order of first appearance and displayed by total speaking time. Use Original to hear a sample. Solo and Mute filter playback by time, including any music or simultaneous voices in those intervals. They do not change the exported audio. These groups are estimates and do not identify names or gender.

With VieNeu Turbo, Auto picks different Vietnamese presets for the detected groups. Vie estimates the median pitch from short windows with only one detected speaker. It prefers male presets at 155 Hz or lower and female presets at 190 Hz or higher. These are adjustable casting choices based on a rough pitch estimate. If the estimate falls between those ranges or there is too little usable audio, Vie selects an available preset without a pitch preference. Hover over the automatic choice for details.

Use a speaker’s dropdown to pick a specific voice, choose Default voice to follow the Dub tab, or return to Auto. Manual choices are separate for each engine.

Load subtitles or run Whisper. Vie adds up the overlap between each cue and each speaker. To correct a line, pause inside the cue and choose a speaker in the Speakers tab. Review the suggested voices before rendering. Cues without detected speech use the Dub tab voice. To combine groups, choose the same voice for both. Re-render after changing voices. Dubbed previews use the latest generated take and its actual rendered timings.

Assignments are held in memory for the current source. Re-running detection, clearing assignments, replacing the source or quitting resets them. One cue uses one voice. Split lines containing multiple speakers before assigning them. The existing renderer still delays overlapping lines.

## Windows builds

Keep sherpa-onnx-c-api.dll, onnxruntime.dll and onnxruntime_providers_shared.dll from the Sherpa shared build beside the executable. With a separate Cargo build directory, these DLLs are in the build profile directory and must also be copied into the distribution directory. Keep the synthesis runtime under runtime/ as before. An outdated system ONNX runtime can crash the detector if the matching DLL is missing.

For a local integration test set VIE_WHISPER_TEST_VIDEO to an MP4 and VIE_WHISPER_TEST_DATA to a disposable data directory. Put FFmpeg and ffprobe on PATH and ensure the matching DLLs are next to the test executable. Run `cargo test --release real_speakers -- --ignored --nocapture`. The test writes turns.json in the test directory with start and end milliseconds and zero-based speaker IDs.
