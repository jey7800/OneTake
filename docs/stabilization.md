# Milestone 9 | Windows x64 portable preview

Drop a project folder or project.json onto the project list, or run OneTake.exe with either path. Drops while a project or dialog is open are ignored. Stop recording and wait for confirmation before editing. Opening the timeline releases the preview and shortcuts. Closing during a take, pause, recovery or export keeps the project open and displays instructions.

## Capture measurements

Single short runs on this Windows machine with scripts/measure-capture.ps1. The moving synthetic window starts at 1920 × 1080 and resizes during recording. The test uses a generated camera stream and synthetic PCM. Each take lasted 5.067 seconds.

| Build and encoder | Peak working set | Approximate CPU |
| --- | ---: | ---: |
| 0.8.0 hardware | 228.1 MiB | 3.11% |
| 0.9.0 hardware | 233.2 MiB | 3.60% |
| 0.9.0 Force CPU | 157.6 MiB | 3.46% |

These samples sum the working sets of the test process and the bundled FFmpeg workers, including the synthetic camera generator. Shared pages may be counted twice. CPU is normalized across logical processors. The main UI and GPU memory are outside this measurement. Run-to-run variation and startup costs are significant. No overall resource improvement has been established. The provisional 200 MB target remains open for hardware capture. Use Force CPU before preview to try the lower working set on this machine.

Capture keeps at most two retired buffers per input and reuses a buffer only after the last reader releases it. Preview skips duplicate uploads and releases the frame lock before resampling. Playback uploads only the newest due frame and schedules delayed seeks. Closing the timeline cancels waveform scanning. Camera-only edits skip silence and marker recalculation.

## Reproduce the combined check

Prepare the synthetic [timeline tour](timeline.md), [voice fixture](voice.md) and [camera fixture](blur.md). From the repository root in PowerShell, with development FFmpeg and ffprobe initially on PATH, run

    $previous = $env:PATH
    try {
        $env:PATH = "$PWD\.tools\media\ffmpeg-7.1.1;$previous"
        cargo test --release --locked --offline -p onetake release_flow -- --ignored --nocapture
        if ($LASTEXITCODE) { throw 'Recording or export failed' }
    } finally { $env:PATH = $previous }
    python scripts/verify-release.py

The test sends generated stills and synthetic narration to the recorder, pauses twice, marks three mistakes, trims the ends, saves, reopens and decodes the edited sequence with voice cleanup and blur enabled. Camera visibility changes twice. A separate FFmpeg decoded the exported 8.8-second H.264/AAC video at 1280 × 720, 30 fps, 264 frames and 48 kHz. This exercises the recorder and editor APIs. Windows window capture is exercised separately.

## Other checks

- The synchronized three-stream test detected all 12 flashes on each video track over 12 seconds. Maximum absolute difference from the corresponding tone was 0.021 ms on these synthetic inputs. Physical device latency remains unmeasured.
- The [session checks](sessions.md) decoded 72 media files including 20 pauses, simulated device loss, low space and interrupted recording recovery.
- Independent [export](export.md), [voice](voice.md) and [blur](blur.md) checks passed. The protected-panel and shortcut tests passed on this desktop with fallback bindings available.
- Run the benchmark in a fresh shell for hardware selection. Set ONETAKE_CPU=1 in that shell before rerunning for software encoding. This variable controls the test harness only.

Before publishing, check sustained recording on multiple GPUs, real device latency with consent, shortcut conflicts and mixed-DPI displays. The preview is unsigned.
