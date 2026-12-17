# Milestone 8 — Camera background blur

Choose **Edit timeline** in a project with a camera recording. Select **Blur background** and adjust **Strength**. The setting affects all visible camera clips. Use **Show camera** to hide an individual clip's camera. Toggle blur to compare at the current playhead. **Ctrl+S** saves the setting in the existing project field `effects.backgroundBlur`. The default is off with a stored strength of 0.65.

The camera preview during recording and the original media remain unprocessed. Playback and MP4 export load a local CPU model only when decoding a retained, visible camera frame with blur enabled. The preview uses a smaller crop than the final video, so edges can differ. The app reports an error if Windows ML cannot load the model or evaluate a mask. Restore selfie.onnx from the portable archive or turn off blur.

Review the output before sharing. Hair, reflections, movement and people in the background can cause segmentation errors. Hide the camera if background information must be kept private. The original camera recording remains in the project.

## Implementation and model

OneTake uses the [ONNX Community conversion of MediaPipe Selfie Segmentation](https://huggingface.co/onnx-community/mediapipe_selfie_segmentation/tree/be49485c8e027524be38591817fc5cd31bd9d00e) with Windows Machine Learning on the CPU. The model's [Apache 2.0 license](../assets/LICENSE-APACHE) and conversion notice are bundled with the app. No runtime download is required.

The model receives a 256 × 256 RGB crop scaled to [0, 1]. Each camera frame is evaluated once per decode pass. A short temporal filter stabilizes small confidence changes and resets at cuts. A background-weighted separable blur limits foreground color bleeding. A soft mask blends the background with the original high-resolution crop, then the existing circle or rounded square defines the bubble.

The source model is pinned by SHA-256 in scripts/convert-segmenter.py. The script replaces HardSwish with HardSigmoid and multiplication and supplies empty Resize inputs for ONNX opset 11. Trained parameters are unchanged. The converted model is checked into assets, and scripts/package.ps1 checks its hash. To reproduce the conversion, use Python with NumPy and ONNX 1.18.0. The optional second argument runs a comparison with ONNX Runtime 1.22.1.

    Invoke-WebRequest https://huggingface.co/onnx-community/mediapipe_selfie_segmentation/resolve/be49485c8e027524be38591817fc5cd31bd9d00e/onnx/model.onnx -OutFile .tools/selfie.onnx
    python scripts/convert-segmenter.py .tools/selfie.onnx

## Synthetic verification

The demo uses a generated still portrait, synthetic tones and the [timeline tour](timeline.md). Do not use personal footage for these tests. To reproduce them using the demo archive, extract it, then copy its media/take-001/camera.mkv to artifacts/blur-camera.mkv. Generate the timeline tour first. Use a development FFmpeg for the input fixture and independent checks.

    ffmpeg -i artifacts/blur-camera.mkv -frames:v 1 -vf "crop=480:480,scale=256:256" -pix_fmt rgba -f rawvideo -y artifacts/blur.rgba
    python scripts/convert-segmenter.py .tools/selfie.onnx artifacts/blur.rgba
    cargo test --workspace --release --locked --offline
    $oldPath = $env:PATH
    $env:PATH = "$PWD\artifacts\OneTake;$env:PATH"
    cargo test --release --offline --locked -p onetake -- --ignored --nocapture blur_demo edit::blur
    $env:PATH = $oldPath
    python scripts/verify-blur.py

The portrait check compares face and background probabilities. The export test seeks twelve times, plays the five-second timeline and exports original 720p, blurred 720p and blurred 1080p. The independent script checks local image detail in bookshelf and eye regions, confirms the hidden interval and decodes each export. This checks one synthetic scene on the test PC. Fast movement, low light, old Windows builds and low-power processors still need separate testing.
