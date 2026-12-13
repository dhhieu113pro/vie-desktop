# Windows speech processing on CUDA

Select **Settings → Speech device → CUDA (NVIDIA GPU)**. Vie checks the CUDA provider for synthesis before saving the selection. After it succeeds, choose CUDA or CPU for Whisper and Speakers individually. Switching the main device to CPU forces all three tasks to CPU. Per-task choices are remembered for the next time CUDA is enabled.

The engine button shows the synthesis device. Transcription and detection display the device during processing. If a CUDA worker is missing or fails, Vie retries that task locally on CPU. Cancelling a worker stops it without a retry. The Windows CPU build continues to work without CUDA. For CPU-only packaging, the standard installer does not include the optional GPU workers.

Some steps always use CPU, including decoding, speaker clustering and the pitch estimate. GPU utilization varies during inference. Check the process names with NVIDIA tools. Synthesis runs in vie-desktop.exe, transcription runs in whisper-cli.exe, and speaker detection runs in vie-speakers.exe. Speaker detection can take longer on CUDA, especially for small windows of audio.

## Staging a portable Windows build

1. Build with Cargo from the Windows MSVC environment. Use cargo build --release --locked --target x86_64-pc-windows-msvc to produce both executables. Keep the CPU Sherpa DLLs alongside vie-desktop.exe and follow the normal VieNeu Turbo setup for FFmpeg, SEA G2P, and the CUDA-enabled ONNX Runtime. The runtime/cuda directory needs the CUDA provider, matching cuDNN and CUDA dependencies, and an ONNX Runtime compatible with Sherpa (tested with 1.31.1, CUDA 13 and cuDNN 9).
2. Download the [Windows x64 CUDA 11.8 build of whisper.cpp b5454](https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-win-cuda-11.8.0-x64.zip) and [NVIDIA cuBLAS 11.11.3.6 Windows x64 wheel](https://files.pythonhosted.org/packages/0b/1d/7a78cd36fd5e3da4021b3ac2c2c8b2651dd72345b7c3ecc0d3e051884f50/nvidia_cublas_cu11-11.11.3.6-py3-none-win_amd64.whl). Keep the archives intact. No Python package installation or system CUDA changes are needed.
3. With Python 3.11 or newer, run the following from the project root. Use the actual archive paths. Close this build before updating its runtime files.

    python scripts/stage-speech-cuda.py target/x86_64-pc-windows-msvc/release whisper-bin-win-cuda-11.8.0-x64.zip nvidia_cublas_cu11-11.11.3.6-py3-none-win_amd64.whl

The staging script verifies SHA-256 checksums and places the Whisper runtime in runtime/whisper-cuda. This keeps its CUDA 11 DLLs separate from the CUDA 13 libraries used by synthesis and speaker detection. It also stages vie-speakers.exe and the matching Sherpa C API in runtime/cuda. The desktop CPU runtime remains in the release directory.

## Testing

For an explicit Turbo CUDA check, run vie-desktop.exe --smoke-cuda vieneu-turbo output.wav with a new output path and the installed Turbo model. The ordinary --smoke command still uses CPU.

To run the ignored Rust integration tests on GPU, put the same runtime directory and CPU DLLs beside the test executable. Set VIE_TEST_CUDA=1, VIE_WHISPER_TEST_DATA to a scratch directory, VIE_WHISPER_TEST_VIDEO to a local video and optionally VIE_TEST_SPEAKERS to a known count. Run the transcribes_a_spoken_video and real_speakers tests with --ignored --nocapture. Both assert that CPU fallback was unused.
