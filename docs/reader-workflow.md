# Documents in Vie Voices

1. Open a text PDF, DOCX, or UTF-8 TXT in **Documents**. Use the arrows to move between pages or sections. Scanned PDFs still need OCR.
2. Select **Edit text**, make the changes, then **Save text**. Vie saves the edited section in its local reading copy. It keeps the original file unchanged. Reopen the same unmodified file at the same location to recover the local edits. Moving or modifying the source creates a separate reading copy.
3. Pick a voice and choose **Play this section** or **Play from here**. The second option plays the remaining nonempty sections in order. The engine, language, voice and speech speed are captured when playback starts. Playback waits between sections if the next section still needs to be generated.
4. Pause and resume from Documents or the bottom player. **Stop reading** cancels pending sections. If synthesis is already running, it may finish saving that take but does not start playing it. Use **Generate page/section audio** to save without playing. Section audio is a normal History take and can be played or exported there.

For engines installed by the updated Setup, playback reuses an unchanged section’s saved audio without creating another History entry. Changing spoken text, engine, voice, language or synthesis speed produces a new take. Missing or unreadable audio is regenerated. Manual and older engine installs still work, but skip replay reuse because they do not have a verified pack receipt. Nothing is removed or reinstalled during an upgrade.

This does not yet replicate the mobile library, editable document title, prebuffering, playback speed adjustment, or resume across application restarts. Data is stored locally; it does not sync with the phone.

## Shared code boundary

Desktop and mobile both use the `vie-shared` replay key, directly in Rust on desktop and through `vieffi` on mobile. The desktop adapter keeps the original script and WAV together in History. Mobile uses its existing local cache and retains clips for its previously installed engine packs. This is shared code, not a shared storage format. Flutter and GPUI keep their own players and document stores.

## Linux checks

The synthetic user journey tests saving, discarding and reopening edits, preservation of the input file, and use of the saved text in narration. The separate `user_journey::offline_document_playback_journey` test requires a working Linux audio sink or disposable ALSA null configuration; it exercises generation, ordered playback, replay without duplicate takes, and Stop after an edit, without model inference. Windows packaging and physical audio output require their own checks.
