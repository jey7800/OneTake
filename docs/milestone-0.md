# Milestone 0 — Windows capture feasibility

## Trial on 2026-12-17

Windows build 26300, NVIDIA GeForce RTX 4090, 24 logical CPUs, Rust 1.100.1 MSVC x64 release, FFmpeg 7.1.1 full. One run per encoder on the final build. Both produced a decodable five-second 1280 × 720 H.264 Matroska file with 150 frames in 4:2:0. The moving bar passed the luminance range check in both videos.

| Encoder | Wall ms | First to last source timestamp ms | CPU seconds | CPU share | Peak sampled working set |
| --- | ---: | ---: | ---: | ---: | ---: |
| Media Foundation, hardware requested and forced | 5032 | 5046 | 1.297 | 1.07% | 162.6 MiB |
| libx264 ultrafast | 5001 | 4988 | 1.250 | 1.04% | 211.1 MiB |

CPU share sums kernel and user time for the recording loop plus the encoder process, divided by elapsed time and logical processor count. Working set sums both processes once per frame, may double-count shared pages and excludes dedicated GPU memory. The software run already exceeds the provisional 200 MB target. The low-motion pattern and short duration cannot establish relative encoder speed or performance on an integrated GPU.

## What passed

- A free-threaded Windows.Graphics.Capture pool acquired D3D11 textures. Source timestamps increased strictly. The test copies a texture on the GPU into a shader resource, registers it with egui-directx11 and renders an offscreen composition.
- The monitor pixel under a separate opaque overlay changed from 35 to 255 after WDA_EXCLUDEFROMCAPTURE in both runs. Test a translucent prompter, other DPI settings and multiple monitors before relying on this result.
- The static MSVC runtime removed the VCRUNTIME140.dll import. The 5,143,040-byte executable and adjacent 148,234,240-byte developer FFmpeg binary ran locally. A clean Windows machine remains untested.

## Decisions and limits

Keep Rust, egui and D3D11. The probe reads the finished texture back to CPU memory and pipes BGRA to FFmpeg at a fixed 30 fps. It records source timing statistics without preserving per-frame timestamps in the MKV. Do not reuse this synchronous loop as a production recorder. Next test a bounded queue and direct NV12 texture submission to a hardware MFT with explicit timestamps. Measure frame drops, latency and two concurrent encoders on the reference laptop. Test real screen recording separately with a controlled desktop. No multi-stream synchronization claim is possible yet.

The installed FFmpeg build alone exceeds the decompressed target. Build a minimal configuration and audit the enabled components, source distribution and notices against the [FFmpeg licensing guidance](https://ffmpeg.org/legal.html) before shipping. The ignored artifacts folder is for local testing only.

## Offline processing assessment

- [RNNoise](https://github.com/xiph/rnnoise) uses BSD-3-Clause and is the first audio candidate. Check the exact model and notices separately. Compare against DeepFilterNet using identical speech recordings in milestone 7.
- [tract](https://github.com/sonos/tract) offers MIT or Apache-2.0 licensing and Rust integration. Test operator support on the selected graph first. [ONNX Runtime](https://github.com/microsoft/onnxruntime) uses MIT and supports [operator reduction](https://onnxruntime.ai/docs/reference/operators/reduced-operator-config-file.html). It adds native packaging work and provides a useful compatibility baseline.
- Select an exact [segmentation model](https://ai.google.dev/edge/mediapipe/solutions/vision/image_segmenter) only after confirming redistribution terms for the weights and any conversion. Runtime licensing alone does not establish those rights. No models are bundled or benchmarked here. Before choosing a runtime, compare mask accuracy, cold start, binary size, peak memory and median/p95 frame time on the same CPU with one and two threads.
