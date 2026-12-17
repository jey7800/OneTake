# Milestone 7 — Voice cleanup

Open **Edit timeline** and choose **Clean** under **Voice**. Processing starts only if at least one retained clip has microphone audio. Wait for the loudness reading and press Space. Compare **Original** and **Clean** from the same playhead position. Changing the selection restarts the decoder, so a short pause is normal. Use **Original** or **Cancel** to stop a pending job. If processing fails, retry or select Original before exporting.

The selected version feeds both playback and MP4 export. **Ctrl+S** stores the selection in the existing project setting `effects.voice.enabled`. New projects default to Original. Preview mute only affects playback. Silence candidates, waveforms and markers remain tied to the original recordings. Review the result by ear, especially with music, multiple speakers or very quiet voices.

## Audio path

- A background worker streams the retained sequence in order. It reads mono 48 kHz, 16-bit WAV and rounds sample counts at cumulative clip boundaries. Segments without a microphone stay silent.
- A 75 Hz high-pass filter precedes the bundled neural model from nnnoiseless 0.5.2, a Rust implementation derived from RNNoise. The code compensates for its one-block delay, flushes the final 10 ms block and discards padding. The mix retains 9% of the aligned high-pass signal.
- A compressor applies approximately 2.5:1 above −22 dBFS with a 1 ms attack and 100 ms release. The ebur128 meter measures integrated loudness and true peak. Default normalization aims for −16 LUFS. Gain is limited to +18 dB and the measured peak constrains output to about −1.7 dBTP before AAC encoding. Very quiet, silent or short material may stay below target.
- The second pass writes the exact-length preview WAV and measures its final loudness. Video edits that change clip order or source ranges invalidate the prepared track. Camera adjustments retain it. Reopening the timeline with Clean selected regenerates it.
- Model weights ship in the executable. No inference runs during recording. Processing uses local CPU and temporary unencrypted files under the project cache. Peak workspace is approximately 691 MB per hour plus a 256 MiB free-space reserve. The prepared track remains available for comparison until the editor closes or the sequence changes. After an abrupt shutdown, check for leftover .render- folders with OneTake closed.

## Verification

Run the following on Windows with a development FFmpeg, Windows PowerShell, an installed offline speech voice and Python 3. The fixture uses synthetic speech, seeded noise and a 50 Hz hum. It requires no capture devices. The fixture generator and development FFmpeg are test tools only.

    python scripts/voice-fixture.py
    cargo test --workspace --release --locked --offline
    $oldPath = $env:PATH
    $env:PATH = "$PWD\artifacts\OneTake;$env:PATH"
    cargo test --release --locked --offline -p onetake voice_export -- --ignored --nocapture
    $env:PATH = $oldPath
    python scripts/verify-voice.py

The test copies a synthetic source to a new project, saves and reloads the setting, compares preview samples following a seek, exports AAC, cancels and rebuilds after a fractional cut and verifies source bytes and cache cleanup. Independent FFmpeg measurements use the interval from 0.25 to 0.75 seconds for background RMS.

| Ten-second synthetic fixture | Integrated loudness | True peak | Background RMS |
| --- | ---: | ---: | ---: |
| Original | −20.6 LUFS | −3.1 dBTP | −32.7 dBFS |
| Clean WAV | −16.2 LUFS | −1.7 dBTP | −45.2 dBFS |
| Clean MP4 | −16.2 LUFS | −1.7 dBTP | −45.5 dBFS |

This fixture measures signal levels and timing. It does not establish intelligibility or perceptual quality for real microphones and rooms.
