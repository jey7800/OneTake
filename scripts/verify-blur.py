"""Decode all demo frames with a separate development FFmpeg."""
from pathlib import Path
import subprocess
import sys
import numpy as np

root = Path(sys.argv[1]) if len(sys.argv)>1 else max(Path("artifacts").glob("Blur demo [0-9]*"))
print(root)
assert (root/"media/take-001/camera.mkv").read_bytes() == Path("artifacts/blur-camera.mkv").read_bytes()


def frames(number):
    file = root / "exports" / f"OneTake-{number:03d}.mp4"
    raw = subprocess.check_output(["ffmpeg","-v","error","-xerror","-i",file,"-an",
                                   "-vf","scale=640:360","-pix_fmt","gray","-f","rawvideo","-"])
    return np.frombuffer(raw, np.uint8).reshape(150, 360, 640)


def detail(a):
    return np.abs(np.diff(a.astype(np.float32),axis=-1)).mean(axis=(1,2))


original = frames(1)
for number in (2,3):
    blurred = frames(number)
    for t,x in [(slice(0,60),514),(slice(90,150),124)]:
        bg = (t,slice(157,200),slice(x+38,x+70))
        eyes = (t,slice(170,198),slice(x-20,x+20))
        remaining = detail(blurred[bg]) / detail(original[bg])
        face = detail(blurred[eyes]) / detail(original[eyes])
        print(number,x,"background detail",round(float(remaining.mean()),3),
              "eye detail",round(float(face.mean()),3))
        assert np.all(remaining < .35) and np.all(face > .55)
    off = (slice(60,90),slice(145,207),slice(470,550))
    assert np.abs(blurred[off].astype(float)-original[off]).mean() < 4
    subprocess.run(["ffmpeg","-v","error","-xerror","-i",root/"exports"/f"OneTake-{number:03d}.mp4",
                    "-f","null","-"], check=True)
