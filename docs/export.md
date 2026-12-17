# Milestone 6 — MP4 export

Open a recorded project, close source preview, choose **Edit timeline** and select **Export MP4**. Export uses a snapshot of the current sequence, including unsaved edits. Use **Ctrl+S** to save those edits and the selected preset in project.json. Preview mute does not silence the final recording. The [Voice selection](voice.md) controls which audio is exported. Clean uses the same prepared WAV as playback.

| Preset | Canvas at 30 fps | Media Foundation target | CPU fallback |
| --- | --- | --- | --- |
| Standard | 1920 × 1080 | 8 Mbit/s | libx264 veryfast, CRF 19 |
| Compact | 1280 × 720 | 4 Mbit/s | libx264 veryfast, CRF 19 |

Both use H.264 4:2:0 and mono AAC at 48 kHz, targeting 128 kbit/s. Compact reduces resolution. Actual file size depends on the footage. The MP4 index is placed before media data for progressive playback.

## Rendering

- Each clip uses the original recordings at the selected source offsets. A screen decoder and an optional camera decoder feed one continuous encoder. The screen fits the canvas with black padding where needed. An even-aligned mask copies a centered square camera crop into a circle or rounded square. Camera size and center are relative to the fitted screen. When [background blur](blur.md) is enabled, segmentation runs before the camera mask is applied. Marker pins and waveform decorations are editor-only.
- Video boundaries round on the cumulative 30 fps grid. Cuts shorter than a frame may have no output picture. A camera frame spans two screen frames. Audio boundaries round independently on the cumulative 48 kHz grid. Takes without a microphone contribute silence. Missing required media aborts the export.
- For Original audio the worker writes a temporary 16-bit mono WAV under exports and streams composed video through a pipe. The WAV needs 96,000 bytes per second and limits edits to roughly 12 hours. OneTake checks free space before audio and periodically during rendering, with a 256 MiB reserve. Leave additional space for the output and MP4 finalization.
- Hardware encoder failures trigger one CPU retry from the beginning. **Force CPU encoding** bypasses hardware. The progress display identifies the active stage. **Cancel export** requests cleanup at the next processing step. A blocked driver or disk operation can delay it.
- A successful encode moves into the first available numbered file, such as exports/OneTake-001.mp4. The Windows move operation refuses to replace an existing file. Normal completion, cancellation and errors release the temporary files. After forced termination, inspect leftover .render- directories with OneTake closed. Temporary media is unencrypted.

## Verification

Build the updated media tools with scripts/setup-media.ps1, then package the app. Follow [the timeline test guide](timeline.md) to create the synthetic tour and [the session tests](sessions.md) for a 21-take project. Set ONETAKE_PAUSE_FIXTURE to the absolute path of that project's project.json. Keep a development FFmpeg and ffprobe available for independent verification.

    cargo test --release --workspace --locked --offline
    $oldPath = $env:PATH
    $env:PATH = "$PWD\artifacts\OneTake;$env:PATH"
    cargo test --release --locked --offline -p onetake edit::export::tests -- --ignored --nocapture
    $env:PATH = $oldPath
    python scripts/verify-export.py

The tour test renders a forced CPU 720p file, an automatic 1080p file and a silent edit with a fractional cut. The verifier decodes every frame and checks both camera masks, the hidden interval, tone order and onset, video and audio durations, stream formats, fast start and preservation of an existing output. Other tests exercise a hardware error with CPU retry, a missing source, cancellation during encoding and 21 consecutive takes. Direct playback in third-party presentation and conferencing software is outside these checks.
