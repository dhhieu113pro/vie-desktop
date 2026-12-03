# Clone a voice with VieNeu Turbo

1. Install **VieNeu Turbo** in **Settings**.
2. Open **Custom Voices**, choose a reference WAV, and give the voice a name. Use clear speech with minimal background sounds; Vie uses at most the first eight seconds.
3. Confirm that you own the voice or have permission to use it, then select **Create voice**. Noise reduction is optional.
4. Choose **Use in Studio**. The voice is also available in the Turbo picker under **All**. Enter a different Vietnamese sentence and generate audio as usual.

The app creates the voice offline. It saves the derived voice codes and embedding in a separate app-owned library, not a copy of the reference WAV. The selected voice persists between launches. Deleting a voice in **Custom Voices** requires confirmation and removes only the derived entry; the reference and generated takes remain. It does not affect installed presets. History keeps the voice name on new takes, so you can still search by that name after deleting the voice. Delete the individual take from History to remove its saved name and audio.

Supported input: PCM or IEEE float WAV, mono or stereo, 8–96 kHz, at least one second, up to 64 MiB. This first version is file-based, Turbo-only, and has no transcript, microphone capture or upload. Dialogue speaker assignments continue to use presets.

The ordinary UI checks use test audio. The opt-in `user_journey::offline_custom_voice_journey` test requires the installed Turbo pack, the pinned runtime and G2P, a synthetic reference at `VIE_CLONE_TEST_WAV`, and an empty scratch `VIE_DESKTOP_DATA_DIR`. Run it only in an independently verified no-egress environment with `ORT_DISABLE_TELEMETRY=1` set before process startup. See the [offline runtime verification](offline-runtime.md) for how to distinguish guarded real inference from fixture tests.
