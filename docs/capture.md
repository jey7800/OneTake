# Milestone 2 — Recording

For updates to the capture lifecycle, see [milestone 3](sessions.md).

## Pipeline

- The project view enumerates monitors and visible, non-minimized windows. A background thread discovers DirectShow cameras and WASAPI inputs. Camera and microphone are opt-in. Preview opens the selected inputs and runs an H.264 hardware preflight. Windows is asked to exclude OneTake from monitor capture while preview is active. Check the preview before sharing sensitive material.
- Windows.Graphics.Capture supplies D3D11 textures. The capture thread drains stale frames, rejects non-increasing system timestamps and keeps a fixed, even output geometry up to 1920 × 1080. The video processor scales and converts to NV12 where available. A BGRA staging path handles initial conversion incompatibility. Both paths still read pixels back to CPU memory.
- A bundled FFmpeg child opens the selected DirectShow camera. It first requests 640 × 480 at 15 fps, then retries the driver default. It scales and center-crops to 640 × 480. Camera frames use arrival time, so camera driver latency is not calibrated.
- CPAL reads WASAPI samples. Callback and capture timestamps estimate the first sample time relative to the monotonic recording epoch. Mono PCM is converted to 48 kHz, 16-bit. A bounded packet channel keeps disk access out of the callback. Larger gaps are padded and overlaps trimmed. The input meter shows the current peak.
- The recording clock schedules each video frame at the midpoint of its output interval. The screen runs at 30 fps and the camera at 15 fps. Each has one latest frame slot. A slow source repeats the last frame. An encoder falling over two seconds behind requests a stop. A common 1/15-second stop boundary corresponds to two screen frames, one camera frame and 3,200 samples. Container durations may differ by one millisecond due to timestamp rounding.
- Screen encoding uses Media Foundation after a successful hardware probe and libx264 otherwise. Force CPU bypasses the probe. The camera uses single-threaded libx264. Mid-take hardware failure is reported rather than silently restarting a take. The bundled media build enables only file and pipe protocols, with networking disabled. No model loads during capture.
- Successful recordings create media/take-NNN with screen.mkv, timing.json and optional camera.mkv and microphone.wav. Saving appends a source and main-track clip to project.json. Failed project updates keep the media on disk. A stopped preview releases devices. Closing during recording requests a stop first. Wait for finalization and close again.

## Verification on the development machine

Windows build 26300, RTX 4090, 24 logical CPUs. These are engineering measurements, not guarantees on an integrated GPU. No physical camera, desktop content or microphone was recorded.

| Trial | Result |
| --- | --- |
| 30-minute real-time synthetic fixture | 54,000 screen frames at 1280 × 720, 27,000 camera frames at 640 × 480, 86,400,000 PCM samples |
| Decoded timing | All 1,800 flashes in both streams matched the generated tones. No offset above 40 ms. The nominal onset difference was one PCM sample, about 0.021 ms. Two screen repeats and 480 padded audio samples were recorded. |
| Software-only fixture | Six seconds, both H.264 files and PCM decoded and matched all six onsets |
| Native capture trial | Five seconds of a moving test window resized from 1920 × 1080 to 640 × 400, simulated camera through FFmpeg and generated 44.1 kHz PCM. Confirmed movement before and after the resize and reopened the saved project. |
| Resource samples | The final short capture test measured approximately 3.1% CPU and 221 MiB peak summed working set, including test harness and media workers. The preliminary 200 MB target remains open. |

The long test exercises the clock, packet alignment and encoders with generated frames, independent of the later D3D11 and camera conversion changes. It deliberately places flashes on exact frame boundaries. It does not characterize arbitrary event phase, hardware latency, live WASAPI drift or device failure. The short test exercises the native capture path without the normal interactive GUI. Memory samples can count shared pages more than once and omit dedicated GPU memory. CPU is estimated from sampled process times and may miss work near process exit.

## Reproduce

From the repository root in PowerShell, after building the media tools, use a full development FFmpeg and ffprobe on PATH for decoding. The small runtime executable only supports recording. Run the interactive test on an unlocked desktop.

    ./scripts/measure-capture.ps1
    $env:ONETAKE_SECONDS = '1800'
    $originalPath = $env:PATH
    $env:PATH = "$PWD\.tools\media\ffmpeg-7.1.1;$env:PATH"
    cargo test --release -p onetake three_streams -- --ignored --nocapture
    $env:PATH = $originalPath
    python scripts/verify-sync.py artifacts/sync-1800-true/media/take-001 1800

Use the take directory printed by the test. Set ONETAKE_CPU to 1 to force software encoding in the fixture. The test only generates artificial signals.

## Packaging

The media source archive includes FFmpeg 7.1.1 and x264 sources plus build scripts. Inside a checkout, put the source tarballs under .tools/media and scripts under scripts/. The setup script verifies SHA-256 digests and downloads missing build inputs. The build script adds a missing H.264 SEI object dependency to FFmpeg's Makefile. Keep the corresponding sources available alongside any shared binaries. The milestone package is an unsigned local development build.
