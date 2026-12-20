# Clone a voice with VieNeu Turbo

1. Install **VieNeu Turbo** under **Settings**. Open **Voice cloning** and confirm that the voice belongs to you or that the speaker has given you permission to clone it.
2. Choose **Microphone** and press **Record**, or select **Import audio**. Recording stops after eight seconds. Choose a quiet passage with just one speaker. Use the two handles to select 1–8 seconds, ideally 3–8 seconds. Press **Play sample** to check it.
3. Enter a voice name and choose whether to reduce noise. Edit the preview sentence and select **Create and preview**. The app saves the voice locally, then synthesizes a temporary preview. Preview speed affects only this playback.
4. Use **Preview** to try another sentence. Choose **Use in Studio** to generate a saved take. Disclose AI-generated speech when sharing.

Vie reads up to the first ten minutes of audio. WAV input supports mono or stereo PCM and IEEE float at 8–96 kHz up to 64 MiB. MP3, M4A, FLAC, OGG and AAC decoding and preview speed changes need FFmpeg. Audio processing is local. The app uses temporary files during conversion and enrollment. The saved voice contains derived codes and an embedding. Removing it leaves earlier recordings and source files intact.

## Text to speech

The editor counts characters, words and sentences and estimates duration. Templates and expression buttons insert text at the cursor. VieNeu Turbo supports laughs, throat clearing, sighs and a one-second pause. **Stop generation** discards the unfinished recording when the current segment finishes. Stopping a preview after voice creation leaves the saved voice available.

The ordinary UI checks use test audio. The opt-in `user_journey::offline_custom_voice_journey` test requires the installed Turbo pack, the pinned runtime and G2P, a synthetic reference at `VIE_CLONE_TEST_WAV`, and an empty scratch `VIE_DESKTOP_DATA_DIR`. Run it only in an independently verified no-egress environment with `ORT_DISABLE_TELEMETRY=1` set before process startup. See the [offline runtime verification](offline-runtime.md) for how to distinguish guarded real inference from fixture tests.
