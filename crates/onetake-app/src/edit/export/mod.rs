mod picture;
pub(super) mod voice;
use super::{HashMap, Sequence, Source, wave};
use crate::capture::{ffmpeg, recovery};
use onetake_core::Preset;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};
use windows::{Win32::Storage::FileSystem::MoveFileW, core::HSTRING};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
struct Plan {
    seq: Sequence,
    sources: HashMap<String, Source>,
    preset: Preset,
    folder: PathBuf,
    cpu: bool,
    blur: f32,
    clean: Option<Arc<voice::Track>>,
}
impl Plan {
    fn size(&self) -> (usize, usize) {
        match self.preset {
            Preset::Standard => (1920, 1080),
            Preset::Compact => (1280, 720),
        }
    }
    fn frames(&self) -> u64 {
        ((self.seq.duration() * 30 + 500000) / 1000000).max(1)
    }
}
#[derive(Default)]
struct Progress {
    cancel: AtomicBool,
    done: AtomicU64,
    stage: AtomicU8,
}
impl Progress {
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Export cancelled.".into());
        }
        Ok(())
    }
}
fn reserve(folder: &Path, extra: u64) -> Result<()> {
    if recovery::free(folder)? < recovery::RESERVE + extra {
        return Err("Not enough disk space for export. Keep at least 256 MiB free.".into());
    }
    Ok(())
}
struct Work(PathBuf);
impl Work {
    fn create(folder: &Path) -> Result<Self> {
        fs::create_dir_all(folder)?;
        for i in 1..=10000 {
            let path = folder.join(format!(".render-{}-{i}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err("Cannot allocate export workspace.".into())
    }
    fn publish(&self, from: &Path) -> Result<PathBuf> {
        for i in 1..=10000 {
            let to = self.0.parent().unwrap().join(format!("OneTake-{i:03}.mp4"));
            // MoveFileW never replaces a previous export, even with concurrent writers.
            match unsafe {
                MoveFileW(
                    &HSTRING::from(from.as_os_str()),
                    &HSTRING::from(to.as_os_str()),
                )
            } {
                Ok(()) => return Ok(to),
                Err(_) if to.exists() => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err("No available output name.".into())
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        for name in ["sound.wav", "filtered.wav", "hardware.mp4", "cpu.mp4"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}
fn samples(us: u64) -> u64 {
    (us * 48 + 500) / 1000
}
fn audio(plan: &Plan, progress: &Progress, path: &Path) -> Result<()> {
    let total = samples(plan.seq.duration()).max(1);
    if total >= (u32::MAX as u64 - 64) / 2 {
        return Err("This edit exceeds the temporary WAV size limit.".into());
    }
    reserve(&plan.folder, total * 2)?;
    let mut out = hound::WavWriter::create(
        path,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )?;
    visit(plan, progress, total, 1000, |v, _| Ok(out.write_sample(v)?))?;
    out.finalize()?;
    Ok(())
}
fn visit(
    plan: &Plan,
    progress: &Progress,
    total: u64,
    scale: u64,
    mut consume: impl FnMut(i16, bool) -> Result<()>,
) -> Result<()> {
    let mut start = 0;
    let duration = plan.seq.duration();
    for clip in &plan.seq.0 {
        progress.check()?;
        let src = &plan.sources[&clip.source_id];
        let mut reader = if src.mic {
            let mut w = wave::open(src)
                .map_err(|e| format!("Cannot read {} audio. {e}", clip.source_id))?;
            w.seek(samples(clip.source_in).try_into()?)?;
            Some(w)
        } else {
            None
        };
        let mut pcm = reader.as_mut().map(|w| w.samples::<i16>());
        let from = samples(start);
        start += clip.duration();
        let end = if start == duration {
            total
        } else {
            samples(start)
        };
        for i in from..end {
            if i % 16384 == 0 {
                progress.check()?;
                progress.done.store(i * scale / total, Ordering::Relaxed);
            }
            let value = match &mut pcm {
                None => 0,
                Some(it) => match it.next() {
                    Some(v) => v?,
                    None if i + 1 == end => 0,
                    None => return Err(format!("Truncated audio in {}.", clip.source_id).into()),
                },
            };
            consume(value, src.mic)?;
        }
    }

    Ok(())
}
#[derive(Debug)]
struct EncodingFailed;
impl std::fmt::Display for EncodingFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Video encoder stopped. Check disk space and the bundled FFmpeg.")
    }
}
impl std::error::Error for EncodingFailed {}
struct Encoder(Child);
impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn encode(plan: &Plan, p: &Progress, work: &Work, hardware: bool) -> Result<PathBuf> {
    p.done.store(0, Ordering::Relaxed);
    p.stage.store(
        if hardware {
            1
        } else if plan.cpu {
            2
        } else {
            3
        },
        Ordering::Relaxed,
    );
    let (w, h) = plan.size();
    let path = work
        .0
        .join(if hardware { "hardware.mp4" } else { "cpu.mp4" });
    let mut cmd = ffmpeg();
    cmd.args([
        "-nostdin",
        "-xerror",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "yuv420p",
        "-video_size",
        &format!("{w}x{h}"),
        "-framerate",
        "30",
        "-i",
        "pipe:0",
        "-f",
        "wav",
        "-i",
    ])
    .arg(
        plan.clean
            .as_ref()
            .map_or_else(|| work.0.join("sound.wav"), |t| t.path()),
    )
    .args([
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-map_metadata",
        "-1",
        "-filter_threads",
        "1",
        "-g",
        "60",
    ]);
    if hardware {
        cmd.args([
            "-c:v",
            "h264_mf",
            "-hw_encoding",
            "1",
            "-pix_fmt",
            "nv12",
            "-b:v",
            if w == 1920 { "8M" } else { "4M" },
        ]);
    } else {
        cmd.args([
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "19", "-threads", "3", "-pix_fmt",
            "yuv420p",
        ]);
    }
    cmd.args([
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-ar",
        "48000",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ])
    .arg(&path)
    .stdin(Stdio::piped());
    let mut encoder = Encoder(cmd.spawn()?);
    let mut pipe = encoder.0.stdin.take().unwrap();
    picture::render(plan, p, &mut pipe)?;
    drop(pipe);
    loop {
        p.check()?;
        if let Some(status) = encoder.0.try_wait()? {
            if !status.success() || fs::metadata(&path)?.len() < 128 {
                return Err(EncodingFailed.into());
            }
            break;
        }
        thread::sleep(Duration::from_millis(30));
    }
    Ok(path)
}
fn run(plan: Plan, p: &Progress) -> Result<(PathBuf, bool)> {
    if plan.seq.0.is_empty() {
        return Err("The timeline is empty.".into());
    }
    p.check()?;
    let work = Work::create(&plan.folder)?;
    if let Some(clean) = &plan.clean {
        if clean.samples != samples(plan.seq.duration()).max(1) {
            return Err("Voice track must be rebuilt.".into());
        }
    } else {
        audio(&plan, p, &work.0.join("sound.wav"))?;
    }
    p.check()?;
    let (file, hw) = select_encoder(&plan, p, &work, |hw| encode(&plan, p, &work, hw))?;
    p.check()?;
    Ok((work.publish(&file)?, hw))
}
fn select_encoder(
    plan: &Plan,
    p: &Progress,
    work: &Work,
    attempt: impl Fn(bool) -> Result<PathBuf>,
) -> Result<(PathBuf, bool)> {
    let (file, hw) = if plan.cpu {
        (attempt(false)?, false)
    } else {
        match attempt(true) {
            Ok(file) => (file, true),
            Err(e) => {
                p.check()?;
                if !e.is::<EncodingFailed>() {
                    return Err(e);
                }
                let _ = fs::remove_file(work.0.join("hardware.mp4"));
                (attempt(false)?, false)
            }
        }
    };
    Ok((file, hw))
}
mod dialog;
pub(super) use dialog::Export;
#[cfg(test)]
mod tests;
