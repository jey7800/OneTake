param([Parameter(Mandatory)][ValidateSet('h264_mf','libx264')]$codec)
$ErrorActionPreference = 'Stop'
$log = Get-Content "artifacts/$codec.log"
$video = "artifacts/$codec.mkv"
$info = ffprobe -v error -count_frames -show_entries stream=codec_name,width,height,nb_read_frames:format=duration -of json $video | ConvertFrom-Json
$stream = $info.streams[0]
if ($stream.codec_name -ne 'h264' -or $stream.width -ne 1280 -or $stream.height -ne 720 -or
    $stream.nb_read_frames -ne 150 -or [double]$info.format.duration -ne 5 -or
    !($log -match 'excluded=true') -or !($log -match 'monotonic=true')) {
    throw "Invalid capture for $codec"
}
ffmpeg -v error -xerror -i $video -f null -
if ($LASTEXITCODE) { throw 'Decode failed' }

# Sample the moving bar below the egui header to catch frozen or blank input textures.
$filter = 'crop=100:20:40:360,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-'
$values = ffmpeg -v error -i $video -vf $filter -f null - |
    Where-Object { $_ -match '^lavfi.signalstats.YAVG=' } |
    ForEach-Object { [double]($_.Split('=')[1]) }
$range = $values | Measure-Object -Minimum -Maximum
if ($LASTEXITCODE -or $range.Count -ne 150 -or ($range.Maximum - $range.Minimum) -lt 70) {
    throw "Missing source motion in $video"
}
Write-Output "Verified $video"
