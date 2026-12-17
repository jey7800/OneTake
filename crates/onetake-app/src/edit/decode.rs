use super::*;
use std::{
    io::{self, BufRead, BufReader, Read},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
};

pub struct Frame {
    pub at: u64,
    pub aspect: f32,
    pub screen: Vec<u8>,
    pub camera: Option<Vec<u8>>,
    pub audio: Vec<i16>,
}
pub(super) struct Decoder {
    child: Child,
    pub(super) aspect: f32,
    bytes: usize,
}
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Decoder {
    fn new(s: &Source, time: u64, cam: bool) -> io::Result<Self> {
        let (filter, bytes) = if cam {
            (
                "scale=256:192:flags=fast_bilinear,crop=192:192",
                192 * 192 * 4,
            )
        } else {
            ("scale=640:360:flags=fast_bilinear", 640 * 360 * 4)
        };
        Self::open(s, time, cam, filter, "rgba", bytes)
    }
    pub(super) fn open(
        s: &Source,
        time: u64,
        cam: bool,
        filter: &str,
        pix: &str,
        bytes: usize,
    ) -> io::Result<Self> {
        let (name, rate) = if cam {
            ("camera.mkv", 15)
        } else {
            ("screen.mkv", 30)
        };
        // Seek just before the frame timestamp, allowing for Matroska millisecond rounding.
        let index = time * rate / 1_000_000;
        let seek = (index * 1_000_000 / rate).saturating_sub(1000);
        #[cfg(not(test))]
        let exe = crate::home().join("ffmpeg.exe");
        #[cfg(test)]
        let exe = std::path::PathBuf::from("ffmpeg.exe");
        let child = Command::new(exe)
            .creation_flags(0x08000000)
            .args([
                "-nostdin",
                "-hide_banner",
                "-nostats",
                "-xerror",
                "-threads",
                "2",
                "-ss",
                &format!("{:.6}", seek as f64 / 1e6),
                "-f",
                "matroska",
                "-i",
            ])
            .arg(s.folder.join(name))
            .args([
                "-an",
                "-filter_threads",
                "1",
                "-vf",
                filter,
                "-pix_fmt",
                pix,
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut d = Self {
            child,
            aspect: 16. / 9.,
            bytes,
        };
        let stderr = d.child.stderr.take().unwrap();
        // Only inspect stream headers. Drain further diagnostics without buffering them.
        let mut lines = BufReader::new(stderr);
        let mut line = String::new();
        while lines.read_line(&mut line)? > 0 {
            if line.contains("Video:") {
                for word in line.split_whitespace() {
                    if let Some((w, h)) = word.trim_end_matches(',').split_once('x')
                        && let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>())
                        && w > 0
                        && h > 0
                    {
                        d.aspect = w as f32 / h as f32;
                        break;
                    }
                }
                break;
            }
            line.clear();
        }
        std::thread::spawn(move || {
            let _ = io::copy(&mut lines, &mut io::sink());
        });
        Ok(d)
    }
    pub(super) fn read(&mut self, buf: &mut [u8]) -> io::Result<()> {
        debug_assert_eq!(buf.len(), self.bytes);
        self.child.stdout.as_mut().unwrap().read_exact(buf)
    }
    fn frame(&mut self) -> io::Result<Vec<u8>> {
        let mut buf = vec![0; self.bytes];
        self.read(&mut buf)?;
        Ok(buf)
    }
}
pub type Feed = Receiver<Result<Frame, String>>;
#[cfg(test)]
pub fn start(seq: Sequence, sources: HashMap<String, Source>, at: u64, play: bool) -> Feed {
    start_with_voice(seq, sources, at, play, None, 0.)
}
pub fn start_with_voice(
    seq: Sequence,
    sources: HashMap<String, Source>,
    at: u64,
    play: bool,
    clean: Option<std::sync::Arc<export::voice::Track>>,
    blur_strength: f32,
) -> Feed {
    let (tx, rx) = mpsc::sync_channel(5);
    std::thread::spawn(move || {
        if let Err(e) = decode(seq, sources, at, play, &tx, clean, blur_strength) {
            let _ = tx.send(Err(e.to_string()));
        }
    });
    rx
}
fn decode(
    seq: Sequence,
    sources: HashMap<String, Source>,
    mut at: u64,
    play: bool,
    tx: &SyncSender<Result<Frame, String>>,
    clean: Option<std::sync::Arc<export::voice::Track>>,
    blur_strength: f32,
) -> io::Result<()> {
    let Some((i, first)) = seq.locate(at) else {
        return Ok(());
    };
    let mut processed = if play && let Some(track) = &clean {
        let mut w = hound::WavReader::open(track.path()).map_err(io::Error::other)?;
        w.seek(
            ((at * 48 + 500) / 1000)
                .try_into()
                .map_err(io::Error::other)?,
        )
        .map_err(io::Error::other)?;
        Some(w)
    } else {
        None
    };
    let origin = at;
    let mut fx = blur::Effect::default();
    for (n, c) in seq.0[i..].iter().enumerate() {
        fx.cut();
        let source = &sources[&c.source_id];
        let from = if n == 0 { first } else { c.source_in };
        let mut screen = Decoder::new(source, from, false)?;
        let mut camera = if source.camera && c.camera.visible {
            Some(Decoder::new(source, from, true)?)
        } else {
            None
        };
        let mut mic = if play && source.mic && processed.is_none() {
            let mut reader = wave::open(source)?;
            reader
                .seek(
                    ((from * 48 + 500) / 1000)
                        .try_into()
                        .map_err(io::Error::other)?,
                )
                .map_err(io::Error::other)?;
            Some(reader)
        } else {
            None
        };
        let mut local = from;
        let mut image = None;
        let mut last = None;
        let mut camera_idx = None;
        let mut frame = from * 30 / 1_000_000;
        while local < c.source_out {
            let next = ((frame + 1) * 1_000_000).div_ceil(30).min(c.source_out);
            let pixels = match screen.frame() {
                Ok(p) => p,
                Err(_) if last.is_some() && c.source_out - local <= 33334 => last.take().unwrap(),
                Err(e) => {
                    return Err(io::Error::other(format!(
                        "Cannot decode {} screen. {e}",
                        c.source_id
                    )));
                }
            };
            if c.source_out - next <= 33334 {
                last = Some(pixels.clone());
            }
            if let Some(cam) = &mut camera
                && camera_idx != Some(frame / 2)
            {
                match cam.frame() {
                    Ok(mut p) => {
                        fx.apply(&mut p, 192, blur_strength)?;
                        image = Some(p)
                    }
                    Err(_) if image.is_some() && c.source_out - local <= 66667 => {}
                    Err(e) => {
                        return Err(io::Error::other(format!(
                            "Cannot decode {} camera. {e}",
                            c.source_id
                        )));
                    }
                }
                camera_idx = Some(frame / 2)
            }
            // Round cumulative sequence time, so fractional cuts never accumulate audio drift.
            let elapsed = at - origin;
            let count = (((elapsed + next - local) * 48 + 500) / 1000 - (elapsed * 48 + 500) / 1000)
                as usize;
            let mut audio = vec![0; count];
            if let Some(w) = processed.as_mut().or(mic.as_mut()) {
                for (dst, s) in audio.iter_mut().zip(w.samples::<i16>()) {
                    *dst = s.map_err(io::Error::other)?;
                }
            }
            if tx
                .send(Ok(Frame {
                    at,
                    aspect: screen.aspect,
                    screen: pixels,
                    camera: image.clone(),
                    audio,
                }))
                .is_err()
                || !play
            {
                return Ok(());
            }
            at += next - local;
            local = next;
            frame += 1;
        }
    }
    Ok(())
}
