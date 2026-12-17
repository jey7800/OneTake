"""Decode the synthetic recording fixture and compare video flashes with WAV tone onsets."""
import argparse
import array
import json
import statistics
import subprocess
import wave
from pathlib import Path


def decode(video, rate, count):
    packets = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
        "packet=pts_time", "-of", "csv=p=0", str(video)
    ])
    pts = sorted(float(t) for t in packets.splitlines())
    if len(pts) != count or any(abs(t - i / rate) > .0011 for i, t in enumerate(pts)):
        raise ValueError(f"{video.name}: wrong frame count or PTS discontinuity")
    pixels = subprocess.check_output([
        "ffmpeg", "-v", "error", "-xerror", "-threads", "2", "-i", str(video),
        "-vf", "scale=2:2:flags=neighbor,format=gray", "-fps_mode", "passthrough",
        "-f", "rawvideo", "pipe:1"
    ])[::4]
    if len(pixels) != count:
        raise ValueError(f"{video.name}: decoded {len(pixels)} of {count} frames")
    return [pts[i] for i in range(1, count) if pixels[i - 1] < 128 <= pixels[i]]


def onsets(wav, seconds, count):
    with wave.open(str(wav)) as reader:
        if (reader.getnchannels(), reader.getframerate(), reader.getsampwidth(),
                reader.getnframes()) != (1, 48000, 2, count):
            raise ValueError("Wrong PCM format or sample count")
        times = []
        for second in range(seconds):
            samples = array.array("h", reader.readframes(48000))
            start = next((i for i, v in enumerate(samples) if abs(v) > 500), None)
            if start is None or abs(start - 19200) > 96:
                raise ValueError(f"Missing or mistimed tone at second {second}")
            times.append(second + start / 48000)
        return times


def analyze(folder, seconds):
    info = json.loads((folder / "timing.json").read_text())
    ticks = round(info["duration"] * 15 / info["timebase"])
    if abs(ticks - seconds * 15) > 1:
        raise ValueError("Unexpected take duration")
    audio = onsets(folder / "microphone.wav", seconds, ticks * 3200)
    report = {"seconds": seconds, **info}
    for track, fps in [("screen", 30), ("camera", 15)]:
        flashes = decode(folder / f"{track}.mkv", fps, ticks * (fps // 15))
        if len(flashes) != seconds:
            raise ValueError(f"{track}: {len(flashes)} flashes for {seconds} tones")
        errors = [(v - a) * 1000 for v, a in zip(flashes, audio)]
        ordered = sorted(abs(x) for x in errors)
        report[track] = {
            "flashes": len(flashes),
            "medianMs": round(statistics.median(errors), 3),
            "p95AbsoluteMs": round(ordered[int(.95 * (seconds - 1))], 3),
            "maxAbsoluteMs": round(max(ordered), 3),
            "over40Ms": sum(x > 40 for x in ordered),
            "firstMs": round(errors[0], 3),
            "lastMs": round(errors[-1], 3),
        }
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("take", type=Path)
    parser.add_argument("seconds", type=int)
    args = parser.parse_args()
    result = analyze(args.take, args.seconds)
    print(json.dumps(result, indent=2))
    if any(result[t]["over40Ms"] for t in ["camera", "screen"]):
        raise SystemExit(1)
