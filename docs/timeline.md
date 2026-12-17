# Milestone 5 — Timeline

## Try a five-second edit

Extract the separate demo ZIP and open its project.json from OneTake. Choose **Edit timeline**. For a new recording, stop the take and wait for confirmation. Opening the timeline closes preview. No capture devices are required to edit.

1. Press **Space**. The first clip shows a circular camera. The second hides it and the third uses a rounded square on the left. The source clock jumps at the two cuts.
2. Select **Find silence**. Amber regions show possible pauses. Check the screen action, then choose **Remove this silence**. The demo drops from 5.000 to 4.200 seconds. Use **Ctrl+Z** to restore it.
3. Click a red pin or use **Previous** and **Next** to find mistakes. Click the waveform to select a clip. Zoom in with the multiplier. Use the arrow keys to step through frames.
4. Use **S** to split at the playhead. To remove an interior passage, split at both ends, select the middle clip and press **Delete**. Use **Move left** or **Move right** to reorder the selected clip. **Add take** appends an entire original source.
5. For each clip with a camera, set visibility, shape, size and center. Controls use fractions of the picture. The preview keeps the camera inside the image.
6. **Ctrl+Z** and **Ctrl+Y** undo and redo changes. History holds up to 50 actions for the current editor session. **Ctrl+S** saves the current sequence. Returning to Recorder closes the history. Saving another recording also commits any outstanding project edits.

## Media and timing

Edits affect only the ordered clips on the main sequence. The editor uses source-relative microseconds with an inclusive start and exclusive end. The incoming clip owns a cut boundary. Splits inherit camera settings and assign a new ID to the right side. Markers stay in source time and appear once for each retained occurrence. Deleting a clip leaves media and markers intact.

The background waveform scan reads 48 kHz mono PCM in 10 ms peak windows. Silence defaults to a peak at or below −40 dBFS for at least 700 ms. Change both controls in the inspector. Detection runs separately within each clip and never deletes anything automatically. Missing audio produces no candidates. Analysis settings and peak data are temporary.

The bundled FFmpeg decodes the screen at 30 fps into a 640 × 360 buffer displayed at the source aspect ratio. Visible camera clips use a center crop at 15 fps. The editor opens decoders at source offsets and uses bounded queues of five decoded packets and four presentation packets. It creates no proxy files. Scrubbing waits briefly for the pointer to settle. Clip transitions may stall on slow storage or very short cuts.

PCM sample counts round at cumulative edit boundaries. During audible playback the clock follows consumed samples. Mute or an unavailable output device uses a monotonic timer. Hardware output latency is not calibrated. Playback is a preview. See [camera background blur](blur.md), [voice cleanup](voice.md) and [MP4 export](export.md) for subsequent additions.

## Reproduce the checks

Use a development checkout with portable FFmpeg built. The playback test uses the six-second CPU fixture from the recording tests. Generate it once in a clean checkout. Each edited playback run creates a new numbered demo if the original already exists. Supply the printed project path to the Python script. It requires Pillow and Windows Segoe UI Bold and refuses to replace an existing tour directory.

    cargo test --release --workspace --locked --offline
    $env:PATH = "$PWD\artifacts\OneTake;$env:PATH"
    $env:ONETAKE_CPU = "1"
    $env:ONETAKE_SECONDS = "6"
    cargo test --release --locked --offline -p onetake three_streams -- --ignored --nocapture
    cargo test --release --locked --offline -p onetake edited_playback -- --ignored --nocapture
    python scripts/timeline-demo.py "artifacts/Timeline demo/project.json"
    cargo test --release --locked --offline -p onetake tour_preview -- --ignored --nocapture

The integration tests check every decoded screen frame, visible camera flash and PCM tone interval after cuts and reordering. They also cover fractional boundaries, seeking, muted playback, camera visibility, UI widths, a silence removal and undo. Sound timing is tested in memory without routing audio to physical devices.
