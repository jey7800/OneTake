use super::*;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::io::Read;

pub fn cameras() -> Vec<String> {
    let Ok(output) = ffmpeg()
        .stderr(Stdio::piped())
        .args([
            "-loglevel",
            "info",
            "-list_devices",
            "true",
            "-f",
            "dshow",
            "-i",
            "dummy",
        ])
        .output()
    else {
        return vec![];
    };
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once("\"")?;
            Some(rest.strip_suffix("\" (video)")?.to_owned())
        })
        .collect()
}
pub fn microphones() -> Vec<String> {
    cpal::default_host()
        .input_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| d.name().ok())
        .collect()
}
pub fn camera(name: String, live: &Live) -> Fallible<()> {
    // Try a low-resolution native format first. Some virtual cameras only expose full HD.
    for native in [true, false] {
        let mut cmd = ffmpeg();
        cmd.args(["-nostdin", "-f", "dshow", "-rtbufsize", "16M"]);
        if native {
            cmd.args(["-video_size", "640x480", "-framerate", "15"]);
        }
        cmd.args(["-i", &format!("video={name}")]);
        camera_pipe(cmd, live)?;
        if live.closed() {
            return Ok(());
        }
        if live.camera.lock().unwrap().is_some() {
            break;
        }
    }
    Err("Camera unavailable. Check access or choose another camera.".into())
}
pub(super) fn camera_pipe(mut cmd: Command, live: &Live) -> Fallible<()> {
    let mut child = cmd
        .args([
            "-an",
            "-filter_threads",
            "1",
            "-vf",
            "scale=640:480:flags=fast_bilinear:out_color_matrix=bt709:force_original_aspect_ratio=increase,crop=640:480",
            "-fps_mode",
            "passthrough",
            "-pix_fmt",
            "nv12",
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let deadline = Instant::now();
    thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut spare = super::Buffers::default();
            while !live.closed() {
                let mut buf = spare.take();
                buf.resize(640 * 480 * 3 / 2, 0);
                if pipe.read_exact(&mut buf).is_err() {
                    break;
                }
                let old = live.camera.lock().unwrap().replace(Frame {
                    nv12: true,
                    w: 640,
                    h: 480,
                    data: Arc::new(buf),
                    at: Instant::now(),
                });
                spare.retire(old);
            }
        });
        while !live.closed() && !reader.is_finished() {
            if live
                .camera
                .lock()
                .unwrap()
                .as_ref()
                .map_or(deadline.elapsed(), |f| f.at.elapsed())
                > Duration::from_secs(8)
            {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    Ok(())
}
pub fn mic(name: String, live: Arc<Live>) -> Fallible<()> {
    let device = cpal::default_host()
        .input_devices()?
        .find(|d| d.name().ok().as_ref() == Some(&name))
        .ok_or("Microphone unavailable")?;
    let config = device.default_input_config()?;
    let channels = config.channels() as usize;
    let rate = config.sample_rate().0;
    let tap = live.clone();
    let errors = live.clone();
    let stream = device.build_input_stream_raw(
        &config.clone().into(),
        config.sample_format(),
        move |data, info| {
            let stamp = info.timestamp();
            let captured = Instant::now()
                - stamp
                    .callback
                    .duration_since(&stamp.capture)
                    .unwrap_or_default();
            let mono = match data.sample_format() {
                cpal::SampleFormat::F32 => data
                    .as_slice::<f32>()
                    .unwrap()
                    .chunks_exact(channels)
                    .map(|s| s.iter().sum::<f32>() / channels as f32)
                    .collect::<Vec<_>>(),
                cpal::SampleFormat::I16 => data
                    .as_slice::<i16>()
                    .unwrap()
                    .chunks_exact(channels)
                    .map(|s| s.iter().map(|&x| x as f32).sum::<f32>() / (channels as f32 * 32768.))
                    .collect(),
                _ => {
                    tap.fail("Unsupported microphone sample format");
                    return;
                }
            };
            let peak = mono.iter().fold(0f32, |p, x| p.max(x.abs()));
            tap.level
                .store((peak * 1000.) as usize + 1, Ordering::Relaxed);
            if let Ok(guard) = tap.audio.try_lock()
                && let Some(tx) = guard.as_ref()
            {
                let _ = tx.try_send(Packet {
                    captured,
                    rate,
                    mono,
                });
            }
        },
        move |_| errors.lose_mic(),
        None,
    )?;
    stream.play()?;
    while !live.closed() && !live.mic_lost.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
