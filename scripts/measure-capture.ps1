# Benchmark a private test window, a generated color source and synthesized PCM.
# No desktop, microphone or webcam input is opened by this test.
$ErrorActionPreference = 'Stop'
if (Test-Path .tools/cargo/bin/cargo.exe) {
    $env:CARGO_HOME = "$PWD\.tools\cargo"
    $env:RUSTUP_HOME = "$PWD\.tools\rustup"
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
$media = (Resolve-Path .tools/media/ffmpeg-7.1.1).Path
$env:PATH = "$media;$env:PATH"
$build = cargo test --offline --release -p onetake --no-run --message-format json --config 'profile.release.package.onetake.opt-level=2'
if ($LASTEXITCODE) { throw 'Test build failed.' }
$exe = ($build | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.executable -and $_.profile.test }).executable
New-Item -ItemType Directory -Force artifacts | Out-Null
$start = Get-Date
$proc = Start-Process -FilePath $exe -ArgumentList 'capture_test_window','--ignored','--nocapture' -WindowStyle Hidden -RedirectStandardOutput artifacts/perf-out.txt -RedirectStandardError artifacts/perf-err.txt -PassThru
$peak = 0
$cpu = @{}
$perProcess = @{}
while (!$proc.HasExited -and ((Get-Date)-$start).TotalSeconds -lt 30) {
    $total = 0
    $workers = Get-Process -Name ffmpeg -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq "$media\ffmpeg.exe" -and $_.StartTime -ge $start }
    $proc.Refresh()
    foreach ($p in @($proc) + @($workers)) {
        if (!$p) { continue }
        $total += $p.WorkingSet64
        $perProcess[[string]$p.Id] = [Math]::Max([double]$perProcess[[string]$p.Id], [double]$p.WorkingSet64 / 1MB)
        $cpu[$p.Id] = [Math]::Max([double]$cpu[$p.Id], [double]$p.CPU)
    }
    $peak = [Math]::Max([long]$peak, [long]$total)
    Start-Sleep -Milliseconds 80
}
$elapsed = ((Get-Date)-$start).TotalSeconds
Get-Content artifacts/perf-out.txt,artifacts/perf-err.txt
if (!$proc.HasExited -or $proc.ExitCode -ne 0) { throw 'Capture test failed' }
[pscustomobject]@{
    elapsedSeconds = $elapsed
    processes = $cpu.Count
    peakWorkingSetMiB = $peak / 1MB
    approximateCpuPercent = ($cpu.Values | Measure-Object -Sum).Sum * 100 / $elapsed / [Environment]::ProcessorCount
    processPeakMiB = $perProcess
} | ConvertTo-Json | Tee-Object artifacts/perf.json

