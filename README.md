# OneTake

Portable Windows demo studio, licensed under GPL-3.0-or-later. See the [milestone 9 test results and resource limits](docs/stabilization.md). Apply [camera background blur](docs/blur.md) during playback and [MP4 export](docs/export.md). Record with the [teleprompter and floating controls](docs/teleprompter.md), then cut the recording in the [non-destructive timeline](docs/timeline.md). Use [offline voice cleanup](docs/voice.md) for narration.

## Project manager

Extract the Windows x64 archive into a writable folder and run OneTake.exe. See [portable use and recovery](docs/portable.txt). The application uses Rust, winit, egui and Direct3D 11 with WARP fallback. A sleeping event loop wakes for input or scheduled UI updates. Keep the bundled network-disabled FFmpeg executable and selfie.onnx beside OneTake.exe. See [capture design](docs/capture.md) and [session recovery and tests](docs/sessions.md).

## Development

Use Windows x64, stable Rust MSVC (tested with 1.100.1), Visual Studio C++ build tools, Windows SDK, PowerShell 7, Git for Windows and NASM. The media bootstrap downloads pinned build inputs under .tools/media using the project-local build directory. From the repository root, run

    ./scripts/setup-media.ps1
    cargo test --release --locked --workspace
    ./scripts/package.ps1
    ./artifacts/OneTake/OneTake.exe

The package script also recognizes a project-local Rust toolchain under .tools. It writes the portable folder and ZIP to artifacts/. Keep working data outside target/ as Cargo can remove that directory.

## Project format

The core crate owns the version 1 JSON document. The timebase is one million ticks per second. New projects start with a 1920 × 1080 canvas, an empty main sequence and disabled audio and blur effects. The editor validates the main sequence against recorded source durations and preserves extension fields on clips and camera layouts. Project notes are optional user content. The canvas is independent of the export preset.

The writer syncs a unique sibling temporary file and renames it into place. It rejects stale copies detected before saving. Concurrent writers are not supported. The monotonic session clock uses Rust Instant. The recording engine samples both video feeds on one monotonic timeline and aligns PCM using WASAPI timestamps.

## Milestone 0 capture probe

Use an interactive, unlocked Windows x64 desktop with a primary display of at least 1360 × 800. Install a stable Rust MSVC toolchain, Visual Studio C++ build tools and Windows SDK for development. Put FFmpeg and ffprobe on PATH with libx264, h264_mf and signalstats support. From the repository root in PowerShell, run

    ./scripts/probe.ps1

The script builds the locked workspace, stages a local copy of FFmpeg beside the executable and runs two five-second trials. It replaces the corresponding logs and videos in artifacts/. A hardware failure produces a warning and the software trial still runs. Check both logs before claiming hardware support.

Two temporary topmost test windows appear. Windows Graphics Capture briefly accesses the primary monitor twice to compare a single pixel under the overlay. Monitor images stay on the GPU except for that pixel. Only the animated test window and the egui header are encoded. The probe does not open the camera or microphone. No runtime network access is required.

To run the staged executable directly, use a writable working directory and pass h264_mf or libx264 (default). Keep ffmpeg.exe alongside it. The developer build is not a release package.

## Verify existing results

    ./scripts/verify.ps1 h264_mf
    ./scripts/verify.ps1 libx264

See [measurements and decisions](docs/milestone-0.md) before interpreting these numbers.


