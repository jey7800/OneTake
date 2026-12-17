use super::*;
use serde_json::json;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
};
use windows::{Win32::Storage::FileSystem::GetDiskFreeSpaceExW, core::HSTRING};

pub const RESERVE: u64 = 256 * 1024 * 1024;
pub fn free(dir: &Path) -> Fallible<u64> {
    let mut bytes = 0;
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(dir.as_os_str()),
            Some(&mut bytes),
            None,
            None,
        )?;
    }
    Ok(bytes)
}
pub fn check(bytes: u64) -> Fallible<()> {
    if bytes < RESERVE {
        return Err("Less than 256 MiB available. Free space before recording.".into());
    }
    Ok(())
}

#[derive(Default)]
pub struct Journal {
    file: Option<File>,
    pub markers: Vec<u64>,
}
impl Journal {
    pub fn begin(&mut self, dir: &Path, camera: bool, mic: bool) -> Fallible<()> {
        let mut f = File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .open(dir.join("pending.jsonl"))?;
        f.try_lock()?;
        writeln!(
            f,
            "{}",
            json!({"event":"begin","camera":camera,"microphone":mic})
        )?;
        for t in &self.markers {
            writeln!(f, "{}", json!({"marker":t}))?;
        }
        f.sync_data()?;
        self.file = Some(f);
        Ok(())
    }
    pub fn mark(&mut self, t: u64) -> io::Result<()> {
        self.markers.push(t);
        if let Some(f) = &mut self.file {
            writeln!(f, "{}", json!({"marker":t}))?;
            f.sync_data()?;
        }
        Ok(())
    }
    pub fn checkpoint(&mut self, elapsed: u64) -> io::Result<()> {
        if let Some(f) = &mut self.file {
            writeln!(f, "{}", json!({"elapsed":elapsed}))?;
            f.sync_data()?;
        }
        Ok(())
    }
    pub fn commit(&mut self, dir: &Path) {
        self.file.take();
        finish(dir);
    }
}
fn finish(dir: &Path) {
    let _ = fs::rename(dir.join("pending.jsonl"), dir.join("session.jsonl"));
}
fn valid(id: &str) -> bool {
    id.strip_prefix("take-")
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
}
fn lock(dir: &Path) -> io::Result<File> {
    let f = File::options()
        .read(true)
        .write(true)
        .open(dir.join("pending.jsonl"))?;
    f.try_lock()
        .map_err(|_| io::Error::other("This take is still active."))?;
    Ok(f)
}
pub fn pending(doc: &Document) -> Vec<String> {
    let root = doc.path().parent().unwrap().join("media");
    let mut ids = Vec::new();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        if valid(&id)
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && !doc
                .takes()
                .any(|(s, _)| s == id || s.starts_with(&format!("{id}-restored-")))
            && lock(&entry.path()).is_ok()
        {
            ids.push(id)
        }
    }
    ids.sort_by_key(|s| s[5..].parse::<u64>().unwrap_or(u64::MAX));
    ids
}

// Matroska clusters can survive an interrupted muxer. Rewrite the index in a new file.
fn remux(src: &Path, dest: &Path, name: &str, limit: Option<u64>) -> Fallible<u64> {
    let mut cmd = ffmpeg();
    cmd.args([
        "-nostdin",
        "-nostats",
        "-progress",
        "pipe:1",
        "-protocol_whitelist",
        "file",
        "-f",
        "matroska",
        "-i",
    ])
    .arg(src.join(name))
    .args(["-map", "0:v:0", "-c:v", "copy", "-f", "matroska"]);
    if let Some(frames) = limit {
        cmd.args(["-frames:v", &frames.to_string()]);
    }
    let output = cmd.arg(dest.join(name)).stdout(Stdio::piped()).output()?;
    let count = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|s| s.strip_prefix("frame=")?.trim().parse::<u64>().ok())
        .last()
        .unwrap_or(0);
    if count == 0 || !output.status.success() {
        return Err(format!("No recoverable frames in {name}. Original retained.").into());
    }
    Ok(count)
}
// OneTake writes canonical mono 16-bit PCM. Rebuild stale sizes from complete sample pairs.
fn repair_audio(src: &Path, dest: &Path, duration: u64) -> io::Result<()> {
    let mut f = File::open(src.join("microphone.wav"))?;
    let mut header = [0u8; 44];
    f.read_exact(&mut header)?;
    if &header[..4] != b"RIFF"
        || &header[8..16] != b"WAVEfmt "
        || &header[36..40] != b"data"
        || header[20..28] != [1, 0, 1, 0, 128, 187, 0, 0]
        || header[34..36] != [16, 0]
    {
        return Err(io::Error::other("Unexpected WAV header"));
    }
    let len = (f.metadata()?.len() - 44)
        .min(duration * 48 / 1000 * 2)
        .min(u32::MAX as u64 - 36)
        & !1;
    if len == 0 {
        return Err(io::Error::other("Empty WAV"));
    }
    header[4..8].copy_from_slice(&(len as u32 + 36).to_le_bytes());
    header[40..44].copy_from_slice(&(len as u32).to_le_bytes());
    let mut out = File::create_new(dest.join("microphone.wav"))?;
    out.write_all(&header)?;
    io::copy(&mut f.take(len), &mut out)?;
    out.sync_all()
}

pub struct Restored {
    pub take: record::Take,
    pub markers: Vec<u64>,
    pub warning: String,
    _lock: File,
}
pub fn restore(media: &Path, id: &str) -> Fallible<Restored> {
    if !valid(id) {
        return Err("Invalid take identifier".into());
    }
    let dir = media.join(id);
    let guard = lock(&dir)?;
    let mut markers = vec![];
    let mut expect_cam = false;
    let mut expect_mic = false;
    for line in BufReader::new(&guard).lines().map_while(Result::ok) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
            if let Some(t) = v["marker"].as_u64() {
                markers.push(t)
            }
            expect_cam |= v["camera"] == true;
            expect_mic |= v["microphone"] == true;
        }
    }
    check(free(media)?)?;
    let mut n = 1;
    let (new_id, out) = loop {
        let new_id = format!("{id}-restored-{n}");
        let path = media.join(&new_id);
        match fs::create_dir(&path) {
            Ok(()) => break (new_id, path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e.into()),
        }
    };
    let frames = remux(&dir, &out, "screen.mkv", None)?;
    let duration = frames * 1_000_000 / 30;
    let camera = expect_cam && remux(&dir, &out, "camera.mkv", Some(frames.div_ceil(2))).is_ok();
    let mic = expect_mic && repair_audio(&dir, &out, duration).is_ok();
    let mut warning = String::new();
    if expect_cam && !camera {
        warning.push_str(" Camera unavailable.")
    }
    if expect_mic && !mic {
        warning.push_str(" Audio unavailable.")
    }
    fs::write(
        out.join("timing.json"),
        serde_json::to_vec_pretty(
            &json!({"timebase":1_000_000,"duration":duration,"screenFrames":frames,"recoveredFrom":id}),
        )?,
    )?;
    Ok(Restored {
        take: record::Take {
            id: new_id,
            duration,
            camera,
            mic,
        },
        markers,
        warning,
        _lock: guard,
    })
}
pub fn attach(doc: &mut Document, id: &str, restored: Restored) -> Fallible<String> {
    let t = &restored.take;
    doc.add_recording(&t.id, t.duration, t.camera, t.mic, &restored.markers)?;
    let message = format!(
        "Recovered {} ({:.1} s).{}",
        id,
        t.duration as f64 / 1e6,
        restored.warning
    );
    drop(restored);
    finish(&doc.path().parent().unwrap().join("media").join(id));
    Ok(message)
}
