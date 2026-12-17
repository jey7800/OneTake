use super::super::blur::Effect;
use super::super::decode::Decoder;
use super::*;
use onetake_core::Bubble;

// One row span per plane and scanline. Coordinates stay even for 4:2:0.
struct Camera {
    decoder: Decoder,
    rgba: Vec<u8>,
    side: usize,
    frame: Vec<u8>,
    rows: Vec<(usize, usize, usize)>,
}
pub(super) fn layout(w: usize, h: usize, aspect: f32, b: &Bubble) -> (usize, usize, usize) {
    let height = (h as f32).min(w as f32 / aspect);
    let width = (height * aspect).min(w as f32);
    let size = ((height.min(width) * b.size).round() as usize).max(2) & !1;
    let position = |canvas: usize, extent: f32, center: f32| {
        let range = (extent - size as f32).max(0.);
        let pos =
            (canvas as f32 - extent) * 0.5 + (extent * center - size as f32 * 0.5).clamp(0., range);
        (pos.round() as usize).min(canvas - size) & !1
    };
    (
        position(w, width, b.center_x),
        position(h, height, b.center_y),
        size,
    )
}
fn spans(
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    size: usize,
    circle: bool,
) -> Vec<(usize, usize, usize)> {
    let mut rows = Vec::new();
    for (scale, input, output) in [
        (1, 0, 0),
        (2, size * size, w * h),
        (2, size * size * 5 / 4, w * h * 5 / 4),
    ] {
        let side = size / scale;
        let r = side as f64 * if circle { 0.5 } else { 0.16 };
        for j in 0..side {
            let edge = j.min(side - 1 - j) as f64 + 0.5;
            let d = (r - edge).max(0.);
            let inset = (r - (r * r - d * d).sqrt()).round() as usize;
            rows.push((
                input + j * side + inset,
                output + (y / scale + j) * (w / scale) + x / scale + inset,
                side - 2 * inset,
            ));
        }
    }
    rows
}
impl Camera {
    fn new(
        s: &Source,
        time: u64,
        b: &Bubble,
        w: usize,
        h: usize,
        aspect: f32,
        blur: bool,
    ) -> Result<Self> {
        let (x, y, size) = layout(w, h, aspect, b);
        let filter = format!("crop=min(iw\\,ih):min(iw\\,ih),scale={size}:{size}:flags=bicubic");
        let frame = vec![0; size * size * 3 / 2];
        let rgba = if blur {
            vec![0; size * size * 4]
        } else {
            Vec::new()
        };
        let (pix, len) = if blur {
            ("rgba", rgba.len())
        } else {
            ("yuv420p", frame.len())
        };
        let decoder = Decoder::open(s, time, true, &filter, pix, len)?;
        Ok(Self {
            decoder,
            rgba,
            side: size,
            frame,
            rows: spans(w, h, x, y, size, b.shape == "circle"),
        })
    }
    fn paint(
        &mut self,
        out: &mut [u8],
        refresh: bool,
        fx: &mut Effect,
        strength: f32,
    ) -> Result<()> {
        if refresh {
            self.decoder
                .read(if self.rgba.is_empty() {
                    &mut self.frame
                } else {
                    &mut self.rgba
                })
                .map_err(|_| "Incomplete camera track. Check the source or hide its camera.")?;
            if !self.rgba.is_empty() {
                fx.apply(&mut self.rgba, self.side, strength)?;
                to_yuv(&self.rgba, self.side, &mut self.frame);
            }
        }
        for &(from, to, len) in &self.rows {
            out[to..to + len].copy_from_slice(&self.frame[from..from + len]);
        }
        Ok(())
    }
}
// Limited-range BT.601 for the square webcam crop, averaging each 2x2 chroma block.
fn to_yuv(rgba: &[u8], side: usize, out: &mut [u8]) {
    let n = side * side;
    for y in (0..side).step_by(2) {
        for x in (0..side).step_by(2) {
            let i = y * side + x;
            let (mut r, mut g, mut b) = (0, 0, 0);
            for j in [i, i + 1, i + side, i + side + 1] {
                let p = &rgba[j * 4..];
                let (red, green, blue) = (p[0] as i32, p[1] as i32, p[2] as i32);
                out[j] = (16 + ((66 * red + 129 * green + 25 * blue + 128) >> 8)) as u8;
                r += red;
                g += green;
                b += blue;
            }
            let chroma = n + y / 2 * (side / 2) + x / 2;
            out[chroma] = (128 + ((-38 * r - 74 * g + 112 * b + 512) >> 10)) as u8;
            out[chroma + n / 4] = (128 + ((112 * r - 94 * g - 18 * b + 512) >> 10)) as u8;
        }
    }
}
fn boundary(time: u64) -> u64 {
    (time * 30 + 500_000) / 1_000_000
}
pub(super) fn render(plan: &Plan, progress: &Progress, pipe: &mut impl Write) -> Result<()> {
    let (w, h) = plan.size();
    let filter = format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=bicubic,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1"
    );
    let mut pixels = vec![0; w * h * 3 / 2];
    let mut start = 0;
    let mut fx = Effect::default();
    let total = plan.frames();
    let duration = plan.seq.duration();
    for clip in &plan.seq.0 {
        progress.check()?;
        let source = &plan.sources[&clip.source_id];
        let first = boundary(start);
        let end = start + clip.duration();
        let limit = if end == duration {
            total
        } else {
            boundary(end)
        };
        // Pick the source image at the first output frame's midpoint.
        let offset = ((first * 1_000_000 + 500_000) / 30)
            .saturating_sub(start)
            .min(clip.duration() - 1);
        start = end;
        if first >= limit {
            continue;
        }
        let time = clip.source_in + offset;
        let mut screen = Decoder::open(source, time, false, &filter, "yuv420p", pixels.len())?;
        fx.cut();
        let mut camera = if source.camera && clip.camera.visible {
            Some(Camera::new(
                source,
                time,
                &clip.camera,
                w,
                h,
                screen.aspect,
                plan.blur > 0.,
            )?)
        } else {
            None
        };
        let initial = time * 30 / 1_000_000;
        for i in first..limit {
            progress.check()?;
            if i % 60 == 0 {
                reserve(&plan.folder, 0)?
            }
            screen.read(&mut pixels).map_err(|_| {
                format!(
                    "Cannot decode screen from {}. Check the source media.",
                    clip.source_id
                )
            })?;
            if let Some(cam) = &mut camera {
                cam.paint(
                    &mut pixels,
                    i == first || (initial + i - first) % 2 == 0,
                    &mut fx,
                    plan.blur,
                )?;
            }
            pipe.write_all(&pixels).map_err(|_| EncodingFailed)?;
            progress
                .done
                .store((i + 1) * 1000 / total, Ordering::Relaxed);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masks() {
        for (size, circle) in [(202, true), (214, false), (2, true)] {
            let mut out = vec![0; 640 * 360 * 3 / 2];
            for (from, to, n) in spans(640, 360, 640 - size, 360 - size, size, circle) {
                assert!(from + n <= size * size * 3 / 2);
                out[to..to + n].fill(1);
            }
            if size > 2 {
                assert_eq!(out[640 * 360 - 1], 0);
            }
            assert_eq!(out[(360 - size / 2) * 640 + 640 - size / 2], 1);
        }
    }
}
