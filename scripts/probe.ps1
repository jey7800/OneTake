# Run from the repository root in an interactive Windows desktop session.
param([switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
if (!$SkipBuild) {
    if (Test-Path .tools/cargo/bin/cargo.exe) {
        $env:CARGO_HOME = "$PWD\.tools\cargo"
        $env:RUSTUP_HOME = "$PWD\.tools\rustup"
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
    }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Build failed' }
}
New-Item -ItemType Directory -Force artifacts/probe | Out-Null
Copy-Item target/release/onetake-probe.exe artifacts/probe/
Copy-Item (Get-Command ffmpeg.exe).Source artifacts/probe/
foreach ($codec in 'h264_mf','libx264') {
    $log = & .\artifacts\probe\onetake-probe.exe $codec
    $log | Tee-Object -FilePath "artifacts/$codec.log"
    if ($LASTEXITCODE) {
        if ($codec -eq 'h264_mf') { Write-Warning 'Hardware probe failed'; continue }
        throw 'Software probe failed'
    }
    & "$PSScriptRoot/verify.ps1" $codec
}
