use super::*;
use serde_json::json;
use std::{fs, io::Write, path::Path, sync::mpsc};

pub struct Take {
    pub id: String,
    pub duration: u64,
    pub camera: bool,
    pub mic: bool,
}
pub struct Timeline {
    pub start: Instant,
    end: std::sync::OnceLock<Duration>,
    pub journal: Mutex<recovery::Journal>,
}
impl Timeline {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            end: Default::default(),
            journal: Default::default(),
        }
    }
    pub fn stop(&self) {
        let _ = self.end.set(self.start.elapsed());
    }
    pub fn ticks(&self) -> usize {
        // Round up to the boundary shared by 30 fps, 15 fps and 48 kHz.
        self.end.get().map_or(0, |t| {
            (t.as_nanos() * 15).div_ceil(1_000_000_000).max(1) as usize
        })
    }
    fn sample_limit(&self) -> usize {
        self.end.get().map_or(usize::MAX, |t| {
            (t.as_nanos() * 48000 / 1_000_000_000) as usize
        })
    }
}

fn options(c: &mut Command, hardware: bool, camera: bool) {
    c.args([
        "-pix_fmt",
        "nv12",
        "-g",
        if camera { "15" } else { "30" },
        "-b:v",
        if camera { "900k" } else { "5M" },
    ]);
    if hardware {
        c.args(["-c:v", "h264_mf", "-hw_encoding", "1"]);
    } else {
        c.args([
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-threads",
            if camera { "1" } else { "3" },
        ]);
    }
}
pub fn hardware(w: usize, h: usize) -> bool {
    let mut cmd = ffmpeg();
    cmd.args([
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        &format!("color=size={w}x{h}:rate=30"),
        "-frames:v",
        "5",
    ]);
    options(&mut cmd, true, false);
    cmd.args(["-f", "null", "-"])
        .status()
        .is_ok_and(|s| s.success())
}
fn encode(dir: &Path, live: &Live, time: &Timeline, cam: bool, hw: bool) -> Fallible<usize> {
    let slot = if cam { &live.camera } else { &live.screen };
    let fps = if cam { 15 } else { 30 };
    let first = slot.lock().unwrap().clone().ok_or("Missing video source")?;
    let mut cmd = ffmpeg();
    cmd.current_dir(dir).args([
        "-nostdin",
        "-f",
        "rawvideo",
        "-pix_fmt",
        if first.nv12 { "nv12" } else { "bgra" },
        "-video_size",
        &format!("{}x{}", first.w, first.h),
        "-framerate",
        &fps.to_string(),
        // Raw frames already have a known format and cadence.
        "-threads",
        "1",
        "-probesize",
        "32",
        "-fpsprobesize",
        "0",
        "-i",
        "pipe:0",
        "-filter_threads",
        "1",
    ]);
    if first.nv12 {
        cmd.args(["-colorspace", "bt709"]);
    }
    options(&mut cmd, hw, cam);
    let mut child = cmd
        .args([
            "-cluster_time_limit",
            "1000",
            "-flush_packets",
            "1",
            if cam { "camera.mkv" } else { "screen.mkv" },
        ])
        .stdin(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdin.take().unwrap();
    let mut count = 0usize;
    let mut duplicates = 0;
    let mut prev = None;
    let bytes_per_frame = first.data.len();
    let mut frame = first;
    let result = (|| -> Fallible<()> {
        loop {
            // Sample at the midpoint so an event is rounded to the closest output timestamp.
            let due = Duration::from_secs_f64((count as f64 + 0.5) / fps as f64);
            thread::sleep(due.saturating_sub(time.start.elapsed()));
            if time.ticks() != 0 && count >= time.ticks() * (fps / 15) {
                break;
            }
            if time.start.elapsed().saturating_sub(due) > Duration::from_secs(2)
                && time.ticks() == 0
            {
                live.fail("Encoding cannot keep up. Try a smaller window.");
                time.stop();
            }
            // Hold the last frame during end padding. Never sample the paused preview.
            if time.ticks() == 0 {
                let next = slot.lock().unwrap().clone().ok_or("Video source lost")?;
                if time.ticks() == 0 {
                    frame = next;
                }
            }
            if Some(frame.at) == prev {
                duplicates += 1
            }
            prev = Some(frame.at);
            if frame.data.len() != bytes_per_frame {
                return Err("Unexpected pixel format change".into());
            }
            pipe.write_all(&frame.data)?;
            count += 1;
        }
        Ok(())
    })();
    drop(pipe);
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err("H.264 encoding failed.".into());
    }
    Ok(duplicates)
}

fn audio(dir: &Path, live: &Live, time: &Timeline, rx: mpsc::Receiver<Packet>) -> Fallible<usize> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = hound::WavWriter::create(dir.join("microphone.wav"), spec)?;
    let mut written = 0usize;
    let mut padded = 0;
    let mut last_flush = 0;
    let mut last = Instant::now();
    loop {
        let end = time.ticks() * 3200;
        if end > 0
            && (written >= time.sample_limit()
                || time.start.elapsed() > Duration::from_secs_f64(end as f64 / 48000. + 0.12))
        {
            break;
        }
        let Ok(pkt) = rx.recv_timeout(Duration::from_millis(20)) else {
            if last.elapsed() > Duration::from_secs(2) {
                live.lose_mic()
            }
            if live.mic_lost.load(Ordering::Acquire) {
                let target = if end > 0 {
                    end
                } else {
                    (time.start.elapsed().as_secs_f64() * 48000.) as usize
                };
                while written < target {
                    out.write_sample(0i16)?;
                    written += 1;
                    padded += 1;
                }
                if written - last_flush >= 48000 {
                    out.flush()?;
                    last_flush = written;
                }
            }
            continue;
        };
        last = Instant::now();
        let delta = if pkt.captured >= time.start {
            pkt.captured.duration_since(time.start).as_secs_f64()
        } else {
            -time.start.duration_since(pkt.captured).as_secs_f64()
        };
        let mut at = (delta * 48000.).round() as i64;
        // Ignore small callback jitter. Re-anchor larger discontinuities against the common clock.
        if at >= 0 && (at - written as i64).abs() < 96 {
            at = written as i64
        }
        let limit = time.sample_limit();
        while (written as i64) < at && written < limit {
            out.write_sample(0i16)?;
            written += 1;
            padded += 1;
        }
        let length = (pkt.mono.len() * 48000 + pkt.rate as usize / 2) / pkt.rate as usize;
        for i in 0..length {
            if written >= limit {
                break;
            }
            if at + (i as i64) < written as i64 {
                continue;
            }
            let x = i as f64 * pkt.rate as f64 / 48000.;
            let a = x as usize;
            let b = (a + 1).min(pkt.mono.len() - 1);
            let v = pkt.mono[a] + (pkt.mono[b] - pkt.mono[a]) * x.fract() as f32;
            out.write_sample((v.clamp(-1., 1.) * 32767.) as i16)?;
            written += 1;
        }
        if written - last_flush >= 48000 {
            out.flush()?;
            last_flush = written;
        }
    }
    while written < time.ticks() * 3200 {
        out.write_sample(0i16)?;
        written += 1;
        padded += 1
    }
    out.finalize()?;
    Ok(padded)
}

pub fn run(
    root: &Path,
    live: &Live,
    time: &Timeline,
    camera: bool,
    mic: bool,
    hw: bool,
) -> Fallible<Take> {
    let media = root.join("media");
    fs::create_dir_all(&media)?;
    recovery::check(recovery::free(&media)?)?;
    let mut n = 1;
    let (id, dir) = loop {
        let id = format!("take-{n:03}");
        let dir = media.join(&id);
        match fs::create_dir(&dir) {
            Ok(()) => break (id, dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e.into()),
        }
    };
    time.journal.lock().unwrap().begin(&dir, camera, mic)?;
    live.recording.store(true, Ordering::Relaxed);
    let (tx, rx) = mpsc::sync_channel(64);
    if mic {
        *live.audio.lock().unwrap() = Some(tx);
    }
    let result = thread::scope(|scope| {
        let screen = scope.spawn(|| encode(&dir, live, time, false, hw));
        let webcam = camera.then(|| scope.spawn(|| encode(&dir, live, time, true, false)));
        let voice = mic.then(|| scope.spawn(|| audio(&dir, live, time, rx)));
        let mut last_check = Instant::now();
        while time.ticks() == 0 {
            if last_check.elapsed() >= Duration::from_secs(1) {
                let result = recovery::free(&dir).and_then(|bytes| {
                    #[cfg(test)]
                    let bytes = live.simulated_free.lock().unwrap().unwrap_or(bytes);
                    live.available.store(bytes, Ordering::Relaxed);
                    recovery::check(bytes)?;
                    time.journal
                        .lock()
                        .unwrap()
                        .checkpoint(time.start.elapsed().as_micros() as u64)?;
                    Ok(())
                });
                if let Err(e) = result {
                    live.fail(&format!("Recording stopped. {e}"))
                }
                last_check = Instant::now();
            }
            if live.closed()
                || screen.is_finished()
                || webcam.as_ref().is_some_and(|t| t.is_finished())
                || voice.as_ref().is_some_and(|t| t.is_finished())
            {
                time.stop()
            }
            thread::sleep(Duration::from_millis(10));
        }
        let screen = screen.join();
        let camera = webcam.map(|t| t.join());
        let mic = voice.map(|t| t.join());
        (screen, camera, mic)
    });
    *live.audio.lock().unwrap() = None;
    live.recording.store(false, Ordering::Relaxed);
    let repeats = result.0.map_err(|_| "Screen encoder stopped")??;
    let cam_repeats = result
        .1
        .map(|r| r.map_err(|_| "Camera encoder stopped"))
        .transpose()?
        .transpose()?;
    let padding = result
        .2
        .map(|r| r.map_err(|_| "Audio writer stopped"))
        .transpose()?
        .transpose()?;
    let duration = time.ticks() as u64 * 1_000_000 / 15;
    let gpu = live.screen.lock().unwrap().as_ref().is_some_and(|f| f.nv12);
    let info = json!({"cameraLost":live.camera_lost.load(Ordering::Acquire),"microphoneLost":live.mic_lost.load(Ordering::Acquire),"gpuConversion":gpu,"timebase":1000000,"duration":duration,"screenFrames":time.ticks()*2,"screenRepeats":repeats,"cameraRepeats":cam_repeats,"audioPaddingSamples":padding,"encoder":if hw{"h264_mf"}else{"libx264"}});
    fs::write(dir.join("timing.json"), serde_json::to_vec_pretty(&info)?)?;
    Ok(Take {
        id,
        duration,
        camera,
        mic,
    })
}
