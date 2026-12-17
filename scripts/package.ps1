# Run from the repository root with PowerShell 7.
$ErrorActionPreference = 'Stop'
if (Test-Path .tools/cargo/bin/cargo.exe) {
    $env:CARGO_HOME = "$PWD\.tools\cargo"
    $env:RUSTUP_HOME = "$PWD\.tools\rustup"
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
cargo build --locked --release -p onetake
if ($LASTEXITCODE) { throw 'Build failed' }
$metadata = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Could not list dependencies' }
# Only include explicit files. Never package user settings, projects or logs.
$dest = 'artifacts/OneTake'
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item target/release/onetake.exe "$dest/OneTake.exe"
Copy-Item LICENSE,docs/portable.txt $dest
if ((Get-FileHash assets/selfie.onnx).Hash -ne '1FFADCD5FD94AB06E8CF64337BFA0F52A7AD5076BE76B131A6296F93FA681C4E') {throw 'Unexpected segmentation model'}
Copy-Item assets/selfie.onnx $dest
$media = ".tools/media/ffmpeg-7.1.1/ffmpeg.exe"
if (!(Test-Path $media)) { throw "Run scripts/setup-media.ps1 first." }
Copy-Item $media "$dest/ffmpeg.exe"
$notices = foreach ($pkg in $metadata.packages | Sort-Object name) {
    if (!$pkg.source) { continue }
    "$($pkg.name) $($pkg.version)    $($pkg.license)"
    "https://crates.io/crates/$($pkg.name)/$($pkg.version)"
    $root = Split-Path $pkg.manifest_path
    $files = Get-ChildItem -LiteralPath $root -File | Where-Object Name -Match '^(license|licence|notice|copyright|copying)'
    if ($pkg.name -eq 'epaint_default_fonts') { $files = @($files) + @(Get-ChildItem "$root/fonts/*.txt") }
    foreach ($file in $files) { Get-Content -Raw -LiteralPath $file.FullName }
    ''
}
$notices += @(
    "MediaPipe Selfie Segmentation, Google and ONNX Community. Apache-2.0."
    "https://huggingface.co/onnx-community/mediapipe_selfie_segmentation/tree/be49485c8e027524be38591817fc5cd31bd9d00e"
    "OneTake converted the graph to ONNX opset 11. No changes to the trained weights."
    (Get-Content -Raw assets/LICENSE-APACHE)
    "FFmpeg 7.1.1, GPL-3.0-or-later build, with x264 snapshot 20191217-2245-stable."
    "FFmpeg modification: include aom_film_grain.o for H.264 SEI without HEVC."
    "See the companion media source archive for sources, build scripts and configuration."
    (Get-Content -Raw .tools/media/ffmpeg-7.1.1/LICENSE.md)
    (Get-Content -Raw .tools/media/x264-snapshot-20191217-2245-stable/COPYING)
)
$notices | Set-Content "$dest/THIRD_PARTY_NOTICES.txt" -Encoding utf8
$zip = 'artifacts/OneTake-0.9.0-windows-x64.zip'
Compress-Archive -LiteralPath "$dest/OneTake.exe","$dest/ffmpeg.exe","$dest/selfie.onnx","$dest/LICENSE","$dest/portable.txt","$dest/THIRD_PARTY_NOTICES.txt" -DestinationPath $zip -Force
Get-Item $zip | Select-Object FullName,Length

Compress-Archive -LiteralPath ".tools/media/ffmpeg.tar.xz",".tools/media/x264.tar.bz2","scripts/setup-media.ps1","scripts/build-media.sh" -DestinationPath "artifacts/OneTake-0.9.0-media-source.zip" -Force
