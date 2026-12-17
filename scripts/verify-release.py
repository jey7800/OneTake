"""Check the combined synthetic recording, edit and export with a separate FFmpeg."""
import array
import json
from pathlib import Path
import subprocess
import sys

project = Path(sys.argv[1]) if len(sys.argv) > 1 else max(Path("artifacts").glob("Release-[0-9]*"))
doc = json.loads((project / "project.json").read_text(encoding="utf-8"))
clips = doc["timeline"]["tracks"][0]["clips"]
assert len(doc["sources"]) == len(clips) == 3
assert [clip["camera"]["visible"] for clip in clips] == [True, False, True]
assert all(doc["effects"][effect]["enabled"] for effect in ("voice", "backgroundBlur"))
duration = sum(clip["sourceOut"] - clip["sourceIn"] for clip in clips) / doc["timebase"]
path = project / "exports/OneTake-001.mp4"
video, audio = json.loads(subprocess.check_output([
    "ffprobe", "-v", "error", "-show_streams", "-of", "json", path
]))["streams"]
assert (video["codec_name"], video["width"], video["height"]) == ("h264", 1280, 720)
assert video["r_frame_rate"] == "30/1"
assert (audio["codec_name"], audio["sample_rate"]) == ("aac", "48000")
for stream in (audio, video):
    assert float(stream["start_time"]) == 0
    assert abs(float(stream["duration"]) - duration) < 1 / 30
cmd = ["ffmpeg", "-v", "error", "-xerror", "-i", path]
pcm = array.array("h", subprocess.check_output(cmd + ["-vn", "-f", "s16le", "-"]))
assert 1000 < max(map(abs, pcm)) < 32768
raw = subprocess.check_output(cmd + ["-an", "-vf", "scale=160:90", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
count, tail = divmod(len(raw), 160 * 90 * 3)
assert not tail and count == round(30 * duration)
print(f"{path}  {duration:.3f}s  {count} video frames and {len(pcm)} audio samples decoded")
