# Offline runtime verification

Vie Desktop opts out of ONNX Runtime telemetry before initialization, using the [runtime maintainer's startup switch](https://github.com/microsoft/onnxruntime/blob/main/docs/Privacy.md). It also disables telemetry through the native API before opening model sessions. The switch does not disable intentional model downloads from Setup; install packs before going offline.

## Linux x86-64 evidence

The test used ONNX Runtime 1.31.1, API 31, from the SHA-256-verified manylinux wheel selected by the pinned Vie build. The shared library SHA-256 was `fc44112fbe06d7d689c57e11d3862031f64711007e4ee020f8eed5185fd2c1d3`. No user scripts, voices, or credentials were used.

- A fresh network namespace exposed only loopback and no routes. A fail-closed kernel filter killed separate IPv4, IPv6, and Unix socket probes; inherited file descriptors were closed before the runtime probe.
- The exact shared library created a CPU session, ran a synthetic Identity graph three times, returned the expected tensor each time, and shut down without tripping the socket guard.
- Turning off telemetry only after initialization emitted a device-ID initialization warning. Setting `ORT_DISABLE_TELEMETRY=1` before startup removed that warning. This is not evidence that the earlier process sent any data.
- The Unix startup bootstrap was checked with the flag unset, set to `0`, and set to `1`; it enforced the opt-out and preserved arguments before continuing.

## Speech-engine results

The headless acceptance build reused the exact desktop startup, model-root, and inference code and the same pinned Vie core. The linked Linux Vie Desktop executable then repeated the same checks through its `--smoke` entry point and produced the same frame counts. With the opt-out initially unset, the startup code applied it and retained it across re-execution. All runs used previously downloaded, verified models and a scratch data directory. The same no-route namespace and fatal socket filter applied for the full run.

| Engine | WAV rate | Mono PCM frames | Result |
| --- | ---: | ---: | --- |
| VieNeu Turbo | 48,000 Hz | 138,240 | Passed |
| Supertonic 3 | 44,100 Hz | 203,292 | Passed |
| Kokoro | 24,000 Hz | 30,450 | Passed |

Samples from both entry points contained non-silent 16-bit PCM, and none triggered the socket guard or the telemetry-device initialization warning. This covers Linux x86-64 CPU synthesis after model setup, not Windows/macOS or automatic model downloads.

