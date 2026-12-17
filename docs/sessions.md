# Milestone 3 — Recording sessions

## Using the recorder

Select sources, then start preview. The global shortcuts are registered only during preview and released when preview closes. Windows rejects shortcuts owned by other applications. Preferences lets you change each letter. If Ctrl+Alt+M is unavailable, OneTake tries Ctrl+Alt+K unless already assigned. The recording view lists the effective shortcuts and any conflicts.

| Default | Action |
| --- | --- |
| Ctrl+Alt+R | Start recording or stop the current session, including from pause |
| Ctrl+Alt+P | Pause and finalize the take, or resume into a new take |
| Ctrl+Alt+M | Add a mistake marker during recording |

Wait for finalization before resuming. The camera, microphone and screen preview remain active during pause. Finalizing rounds the take up to the common 1/15-second boundary, holding the last video frame and padding the end of the audio with silence. Each resume starts a new clock. Source timestamps in project.json are integer microseconds relative to each take. Expand Recorded files to inspect marker positions. Each completed take adds a clip in sequence, excluding the paused interval.

## Failure handling

- Free space is checked on the actual media volume before opening a take and every second while recording. A warning appears below 1 GiB. OneTake requests finalization below 256 MiB or if monitoring fails. A sudden write failure can still interrupt a take.
- A disconnected camera is replaced with black in the negotiated pixel format. A lost microphone produces silence. Subsequent takes omit missing devices. Stop, close preview and refresh to select devices again. Closing or minimizing the captured window stops recording.
- Each fresh media directory contains a locked pending.jsonl journal. The recorder syncs its start entry, each marker and periodic elapsed-time checkpoints. Successful project saves rename it to session.jsonl. Committed takes are excluded from recovery even if this rename fails.
- The recent-project list and project view detect unlocked pending takes. Recovery is opt-in. The worker remuxes video packets without re-encoding, repairs 16-bit mono WAV lengths from complete sample pairs and clips marker times to the readable screen duration. Each attempt writes a new sibling directory. The old media is preserved. After a successful save, reopening the project does not import the same source twice.
- An unreadable screen stream cannot be reconstructed. Optional streams can be shorter or missing after a crash. Check recovered files before use. Skip for now does not erase the journal. Make room for a second copy first. Concurrent edits from multiple instances are unsupported.

## Verification

Run the following from the repository root with the media tools built, a development FFmpeg and ffprobe on PATH and Python 3 available.

    cargo test --workspace --release --locked --offline
    $oldPath = $env:PATH
    $env:PATH = "$PWD\.tools\media\ffmpeg-7.1.1;$env:PATH"
    cargo test --release -p onetake -- --ignored --nocapture twenty_pauses device_loss low_disk_stop recover_crash three_streams
    $env:PATH = $oldPath
    python scripts/verify-session.py
    cargo test --release -p onetake register_release -- --ignored --nocapture

Use scripts/verify-sync.py on the printed six-second three_streams fixture. The shortcut test briefly registers keys without sending keystrokes.

The synthetic pause test created 21 three-stream takes and 21 markers across 20 pauses. The recovery test exited a dedicated child recorder without running destructors, truncated the final screen file by 120 bytes and recovered all three tracks plus a marker. The disk test injected a low-space reading. The device test simulated camera and microphone loss during recording. Independent decoding and duration checks passed for 72 media files across the four projects. These tests do not establish hardware driver latency or power-loss durability.
