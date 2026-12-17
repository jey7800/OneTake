"""Create a standalone synthetic timeline example from an edited_playback fixture."""
import array
import json
import math
from pathlib import Path
import subprocess
import sys
import uuid
import wave

from PIL import Image, ImageDraw, ImageFont

root = Path("artifacts")
destination = root / "OneTake timeline tour"
source = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
assert len(source["timeline"]["tracks"][0]["clips"]) == 3
destination.mkdir()
for name in ("media", "exports", "cache", "recovery"):
    (destination / name).mkdir()
media = destination / "media" / "take-001"
media.mkdir()
source["id"] = str(uuid.uuid4())
source["name"] = destination.name
source["notes"] = "Six seconds of synthetic media. The middle clip hides the camera. Try Find silence, remove one gap and undo."
colors = ["#55e4bf", "#f7ba61", "#b8a2ff"]
fonts = {n: ImageFont.truetype("segoeuib.ttf", n) for n in (20, 32, 54, 96)}


def render(camera):
    name, width, height, fps = ("camera", 640, 480, 15) if camera else ("screen", 960, 540, 30)
    cmd = [root / "OneTake" / "ffmpeg.exe", "-v", "error", "-f", "rawvideo",
           "-pixel_format", "rgb24", "-video_size", f"{width}x{height}", "-framerate", str(fps),
           "-i", "pipe:0", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "veryfast",
           "-g", str(fps), media / f"{name}.mkv"]
    with subprocess.Popen(cmd, stdin=subprocess.PIPE) as encoder:
        for i in range(fps * 6):
            t = i / fps
            index = int(t // 2)
            color = colors[index]
            frame = Image.new("RGB", (width, height), "#172537" if not camera else "#ff826e")
            draw = ImageDraw.Draw(frame)
            if camera:
                draw.text((320, 238), "CAM", font=fonts[96], anchor="mm", fill="#302135")
                draw.arc((140, 60, 500, 420), -90, -90 + 360 * (t % 1), "#302135", 16)
            else:
                draw.text((62, 48), "ONE TAKE     /     TIMELINE TOUR", font=fonts[20], fill=color)
                draw.text((62, 128), ["Camera hidden", "Rounded camera", "Circle camera"][index],
                          font=fonts[54], fill="white")
                draw.text((62, 222), f"Source   {t:04.2f} s", font=fonts[32], fill=color)
                for k in range(42):
                    x = 68 + k * 20
                    h = 16 + 84 * (0.5 + 0.5 * math.sin(t * 5 + k * 0.32))
                    draw.rounded_rectangle((x, 430 - h, x + 10, 430), 5, fill=color)
                draw.rounded_rectangle((66, 474, 900, 482), 4, fill="#344960")
                draw.rounded_rectangle((66, 474, 67 + 833 * t / 6, 482), 4, fill=color)
            encoder.stdin.write(frame.tobytes())
        encoder.stdin.close()
        if encoder.wait():
            raise RuntimeError("Could not encode synthetic media")


render(False)
render(True)
with wave.open(str(media / "microphone.wav"), "wb") as w:
    w.setparams((1, 2, 48000, 0, "NONE", "NONE"))
    pcm = array.array("h")
    for i in range(6 * 48000):
        t = i / 48000
        x = (t % 1) - 0.4
        gain = max(0, min(1, x * 80, (0.6 - t % 1) * 80))
        pcm.append(round(2400 * gain * math.sin(2 * math.pi * t * (330 + 55 * int(t)))))
    w.writeframes(pcm.tobytes())
(media / "timing.json").write_text(json.dumps(dict(timebase=1000000, duration=6000000,
                                                    screenFrames=180, encoder="libx264")))
(destination / "project.json").write_text(json.dumps(source, indent=2), encoding="utf-8")
print(destination)
