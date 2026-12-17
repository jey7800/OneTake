"""Decode and check the latest completed milestone 3 test fixtures."""
import json
import subprocess
import wave
from pathlib import Path


def duration(path, audio):
    subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", path, "-f", "null", "-"], check=True)
    if audio:
        with wave.open(str(path)) as f:
            return f.getnframes() / f.getframerate()
    return float(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries", "format=duration",
        "-of", "csv=p=0", path,
    ]))


for label, takes, marks in [("pauses", 21, 21), ("loss", 1, 0), ("reserve", 1, 0), ("crash", 1, 1)]:
    folder = max(Path("artifacts").glob(f"{label}-[0-9]*"))
    project = json.loads((folder / "project.json").read_text(encoding="utf-8"))
    sources = project["sources"]
    clips = project["timeline"]["tracks"][0]["clips"]
    if len(sources) != takes or len(clips) != takes or len(project["markers"]) != marks:
        raise ValueError(f"{folder}: unexpected project structure")
    for source, clip in zip(sources, clips):
        if source["id"] != clip["sourceId"] or clip["sourceOut"] != source["duration"]:
            raise ValueError(f"{folder}: incorrect clip range")
        for track in ("screen", "camera", "microphone"):
            file = folder / source["streams"][track]
            measured = duration(file, track == "microphone")
            tolerance = .067 if label == "crash" and track == "camera" else .002
            if abs(measured - source["duration"] / 1e6) > tolerance:
                raise ValueError(f"{file}: duration mismatch ({measured} s)")
    print(f"{folder}: {takes} takes, {marks} markers, {takes * 3} streams verified")
