# Screen text and visual context in dubbing

Open a video in **Subtitles & dub**, then choose **Transcript → Extraction mode**.

| Mode | Source of captions | Additional AI context |
| --- | --- | --- |
| Whisper only | Speech | No screen text or frames |
| OCR only | Burned-in captions | Timed screen text |
| Whisper + OCR (default) | Speech | Timed screen text |
| Whisper + OCR + Vision AI | Speech | Timed text and selected frames |

Choose **Extract captions** to start. When captions already exist, **Scan screen text** preserves the script, timing and review edits. This also works with imported subtitles and YouTube captions. To replace existing captions with a different extraction, clear the subtitle text first.

## Local processing

The first OCR scan downloads a SHA-256 verified 15 MB [RapidOCR package](https://pypi.org/project/rapidocr-onnxruntime/1.4.4/) and reads the [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) PP-OCRv4 mobile detection and recognition graphs directly using ONNX Runtime. Python is unnecessary. OCR uses the Whisper device preference, with CPU retry if CUDA fails.

Vie samples two frames per second and merges identical consecutive detections. Centered text in the lower part of the frame is treated as a possible caption. Other text, such as phone messages, provides context. This heuristic works best with horizontal Chinese and English captions. Brief, stylized or off-center captions can be missed, and some signs can resemble dialogue. Check OCR-only scripts before generating audio.

Frames are temporary. Recognized text is stored locally under `Dubbing/ocr` in the application data folder. A scan can reuse the result when the source path, length, and modification time match.

## Translation and review

Choose **Translate → AI provider (ezRouter)** to use OCR evidence, or run **Review with AI** after a Google translation. Google receives only cue text. AI requests include overlapping screen text, recent notes, available speaker IDs, and short examples from previous batches. Run speaker detection first if you want speaker context. AI review compares the original with the translated draft. The model can make mistakes, especially when the transcript and screen disagree.

**Vision AI** is optional. Selecting this mode enables sending up to two JPEG frames per batch of 12 cues to the selected AI route during translation or review. A fallback route may try more than one provider. Use a provider that accepts OpenAI-compatible image input. Choose **Whisper + OCR** to keep images local. Reopening a project resets Vision AI to Whisper + OCR.

## Fitting dialogue to video

Choose **AI review & dub** to review the draft with the selected ezRouter route and synthesize the corrected script after review succeeds. For OpenRouter, enter the key under **AI Providers**. Windows encrypts saved keys for the current user and provider URL. On older builds, keys existed only in memory, so enter the key once after upgrading. Leave the field blank when editing to keep the key for the same URL. Other platforms still use session keys. When captions drift, Vie compares nearby OCR wording with the source transcript. The AI also receives each cue’s time budget and, when the selected take matches the draft, measured speech durations. This lets it shorten crowded lines before synthesis. Check the result for omitted details.

In **Dub**, automatic fitting speeds up long lines with FFmpeg while preserving pitch. Shorter lines keep their natural pace. **Fit take to timeline** creates a separate take from an existing recording without another model call. If a line sounds rushed, shorten its text or adjust its timing and dub again.

Original volume defaults to 75% of the source amplitude, a 25% reduction. This affects dubbed playback and MP4 export, including any original dialogue. Set it to 0% for the dub alone. Saved narration WAV files stay separate.
