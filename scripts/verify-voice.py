"""Independently verify the synthetic narration, preview WAV and AAC output."""
import array
import math
from pathlib import Path
import re
import subprocess
import sys

folder = Path(sys.argv[1]) if len(sys.argv) > 1 else max(Path("artifacts").glob("Voice demo [0-9]*"))
print(folder)
original = folder / "media/take-001/microphone.wav"
assert original.read_bytes() == Path("artifacts/voice-fixture/microphone.wav").read_bytes()


def measure(file):
    cmd = ["ffmpeg", "-v", "error", "-xerror", "-i", file, "-vn"]
    pcm = array.array("h", subprocess.check_output(cmd + ["-f", "s16le", "-"]))
    assert 480000 <= len(pcm) < 481024
    quiet = pcm[12000:36000]
    rms = 10 * math.log10(sum(x*x for x in quiet) / len(quiet) / 32768**2)
    stats = subprocess.run(["ffmpeg", "-hide_banner", "-i", file, "-vn", "-af",
                            "ebur128=peak=true", "-f", "null", "-"],
                           capture_output=True, check=True).stderr.decode(errors="replace")
    loudness = float(re.findall(r"I:\s+(-?[0-9.]+) LUFS", stats)[-1])
    peak = float(re.findall(r"Peak:\s+(-?[0-9.]+) dBFS", stats)[-1])
    print(f"{file.name}: {loudness} LUFS, {peak} dBTP, background {rms:.1f} dBFS")
    return loudness, peak, rms


raw = measure(original)
for f in [folder / "clean.wav", folder / "exports/OneTake-001.mp4"]:
    level, peak, noise = measure(f)
    assert abs(level + 16) < 1 and peak < -1 and noise < raw[2] - 8
assert not list((folder / "cache").iterdir())
