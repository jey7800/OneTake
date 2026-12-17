"""Independently decode the three test exports with a development FFmpeg."""
from pathlib import Path
import array
import json
import subprocess
import sys


def check(path, width, count):
    info = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_streams", "-of", "json", path
    ]))
    video, audio = info["streams"]
    assert video["codec_name"] == "h264" and video["pix_fmt"] == "yuv420p"
    assert (video["width"], video["height"]) == (width, width * 9 // 16)
    assert video["r_frame_rate"] == "30/1" and int(video["nb_frames"]) == count
    assert audio["codec_name"] == "aac" and audio["sample_rate"] == "48000"
    assert float(audio["start_time"]) == float(video["start_time"]) == 0
    assert abs(float(video["duration"]) - float(audio["duration"])) < 1 / 30
    header = path.read_bytes()
    assert 0 < header.index(b"moov") < header.index(b"mdat")
    cmd = ["ffmpeg", "-v", "error", "-xerror", "-i", path]
    pcm = array.array("h", subprocess.check_output(cmd + ["-vn", "-f", "s16le", "-"]))
    frames = subprocess.check_output(cmd + [
        "-an", "-vf", "scale=320:180", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"
    ])
    assert len(frames) == count * 320 * 180 * 3

    def coral(t, x, y):
        pos = ((t * 180 + y) * 320 + x) * 3
        r, g, b = frames[pos:pos + 3]
        return r > 190 and g < 170 and b < 160

    for i in range(count):
        assert coral(i, 282, 128) == (count == 150 and i < 60), ("circle", i)
        assert not coral(i, 262, 124), ("circle corner", i)
        assert coral(i, 64, 128) == (count == 150 and i >= 90), ("rounded", i)
        assert coral(i, 44, 124) == (count == 150 and i >= 90), ("rounded corner", i)
    if count == 150:
        for i, second in enumerate([4, 5, 0, 2, 3]):
            part = pcm[i * 48000:(i + 1) * 48000]
            assert len(part) == 48000
            first = next(j for j, v in enumerate(part) if abs(v) > 400)
            assert abs(first - 19200) < 480, (i, first)
            tone = part[19680:28320]
            hz = sum(a < 0 <= b for a, b in zip(tone, tone[1:])) * 48000 / len(tone)
            assert abs(hz - (330 + 55 * second)) < 9, (i, hz)
    else:
        assert max(map(abs, pcm)) < 5
    print(f"{path.name}  {width} px  {count} frames  AAC and composition verified")


folder = Path(sys.argv[1]) if len(sys.argv) > 1 else max(
    (p.parent for p in Path("artifacts").glob("export-check-*/OneTake-004.mp4")),
    key=lambda p: p.stat().st_mtime_ns,
)
print(folder)
assert (folder / "OneTake-001.mp4").read_bytes() == b"existing"
check(folder / "OneTake-002.mp4", 1280, 150)
check(folder / "OneTake-003.mp4", 1920, 150)
check(folder / "OneTake-004.mp4", 1280, 41)
