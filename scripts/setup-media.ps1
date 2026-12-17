# Developer-only bootstrap. The OneTake executable never downloads dependencies.
$ErrorActionPreference = 'Stop'
$root = Join-Path $PSScriptRoot '../.tools/media'
New-Item -ItemType Directory -Force $root | Out-Null
Push-Location $root
try {
    function Get-MediaSource($Url, $Name, $Sha) {
        if (!(Test-Path -LiteralPath $Name)) {
            Invoke-WebRequest -Uri $Url -OutFile $Name
        }
        if ((Get-FileHash -LiteralPath $Name).Hash -ne $Sha) { throw "Checksum mismatch for $Name" }
    }
    function Expand-MediaSource($Name, $Target, $Part) {
        if (!(Test-Path -LiteralPath $Target)) {
            if ($Part) { tar.exe -xf $Name $Part } else { tar.exe -xf $Name }
            if ($LASTEXITCODE) { throw "Cannot unpack $Name" }
        }
    }
    $llvm = 'llvm-mingw-20261215-ucrt-x86_64'
    $msys = 'https://repo.msys2.org/msys/x86_64'
    Get-MediaSource "https://github.com/mstorsjo/llvm-mingw/releases/download/20261215/$llvm.zip" llvm.zip 3a8a99a53ba23f48e8f9c41214e3170a97aeb1b0b7d9dd2eb4e2c514669a2797
    Get-MediaSource "$msys/make-4.4.1-2-x86_64.pkg.tar.zst" make.zst 2408AF61717DAE87B00C855B132769A125C708907FC94A46BB16DAE076113E5C
    Get-MediaSource "$msys/pkgconf-2.4.3-1-x86_64.pkg.tar.zst" pkgconf.zst 96229F5204EDDAC6F6AABB582B51F57AB1AB59F498FDE1CE6A1AF7B05289888B
    Get-MediaSource https://ffmpeg.org/releases/ffmpeg-7.1.1.tar.xz ffmpeg.tar.xz 733984395E0DBBE5C046ABDA2DC49A5544E7E0E1E2366BBA849222AE9E3A03B1
    Get-MediaSource https://download.videolan.org/pub/videolan/x264/snapshots/x264-snapshot-20191217-2245-stable.tar.bz2 x264.tar.bz2 B2495C8F2930167D470994B1CE02B0F4BFB24B3317BA36BA7F112E9809264160
    Expand-MediaSource llvm.zip $llvm
    Expand-MediaSource make.zst usr/bin/make.exe usr/bin/make.exe
    Expand-MediaSource pkgconf.zst usr/bin/pkgconf.exe usr/bin/
    Expand-MediaSource ffmpeg.tar.xz ffmpeg-7.1.1
    Expand-MediaSource x264.tar.bz2 x264-snapshot-20191217-2245-stable
    $bash = Join-Path (Split-Path (Split-Path (Get-Command git.exe).Source)) 'bin/bash.exe'
    & $bash --noprofile --norc -c 'export PATH=$PWD/usr/bin:$PWD/llvm-mingw-20261215-ucrt-x86_64/bin:$PATH; bash ../../scripts/build-media.sh'
    if ($LASTEXITCODE) { throw 'Media build failed' }
} finally { Pop-Location }
