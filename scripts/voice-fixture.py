"""Generate a ten-second synthetic audio and screen fixture using local Windows speech."""
import array
import math
from pathlib import Path
import random
import subprocess
import wave

folder = Path("artifacts/voice-fixture")
folder.mkdir(exist_ok=True)
speech = folder / "synthesis.wav"
if not speech.exists():
    subprocess.run(["powershell.exe", "-NoProfile", "-Command", """
    $ErrorActionPreference='Stop'
    Add-Type -AssemblyName System.Speech
    $s=New-Object System.Speech.Synthesis.SpeechSynthesizer
    $s.SetOutputToWaveFile((Join-Path $PWD 'artifacts/voice-fixture/synthesis.wav'))
    $s.Speak('Welcome to One Take. Open your project, choose the section you want to keep, and export your demo.')
    $s.Dispose()
    """], check=True)

data = subprocess.check_output(["ffmpeg", "-v", "error", "-i", speech,
                                "-ac", "1", "-ar", "48000", "-f", "s16le", "-"])
rate = 48000
voice = array.array("h", data)
peak = max(map(abs, voice))
rng = random.Random(7)
pcm = array.array("h")
for i in range(10 * rate):
    j = i - rate
    sample = voice[j] / peak if 0 <= j < len(voice) else 0
    noise = rng.gauss(0, 0.012) + 0.028 * math.sin(2 * math.pi * 50 * i / rate)
    pcm.append(round(32767 * (0.66 * sample + noise)))
with wave.open(str(folder / "microphone.wav"), "wb") as w:
    w.setparams((1, 2, rate, 0, "NONE", "NONE"))
    w.writeframes(pcm.tobytes())
subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", folder / "microphone.wav",
                "-filter_complex", "showwaves=s=960x540:mode=cline:colors=0x50e6c1:rate=30,format=yuv420p",
                "-r", "30", "-an", "-c:v", "libx264", "-g", "30", "-frames:v", "300",
                folder / "screen.mkv"], check=True)
