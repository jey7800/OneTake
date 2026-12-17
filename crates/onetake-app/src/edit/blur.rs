use windows::{
    AI::MachineLearning::*,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::{HSTRING, Interface, Result, h},
};
use windows_collections::IIterable;
const SIDE: usize = 256;
const AREA: usize = SIDE * SIDE;
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

struct Segmenter {
    session: LearningModelSession,
    shape: IIterable<i64>,
    input: Vec<f32>,
    _apartment: Apartment,
}
impl Segmenter {
    fn new() -> Result<Self> {
        // WinRT factories are cached process-wide by windows-rs. Keep the MTA
        // alive across short-lived decoder threads until process termination.
        static MTA: std::sync::OnceLock<Result<()>> = std::sync::OnceLock::new();
        MTA.get_or_init(|| unsafe {
            windows::Win32::System::Com::CoIncrementMTAUsage().map(|_| ())
        })
        .clone()?;
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let apartment = Apartment;
        #[cfg(test)]
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/selfie.onnx");
        #[cfg(not(test))]
        let path = crate::home().join("selfie.onnx");
        let model = LearningModel::LoadFromFilePath(&HSTRING::from(path.as_os_str()))?;
        let device = LearningModelDevice::Create(LearningModelDeviceKind::Cpu)?;
        let session = LearningModelSession::CreateFromModelOnDevice(&model, &device)?;
        Ok(Self {
            session,
            shape: vec![1i64, 3, 256, 256].into(),
            input: vec![0.; 3 * AREA],
            _apartment: apartment,
        })
    }
    fn predict(&mut self, rgba: &[u8], side: usize) -> Result<Vec<f32>> {
        for y in 0..SIDE {
            for x in 0..SIDE {
                let src =
                    4 * ((y * 2 + 1) * side / (2 * SIDE) * side + (x * 2 + 1) * side / (2 * SIDE));
                for c in 0..3 {
                    self.input[c * AREA + y * SIDE + x] = rgba[src + c] as f32 / 255.;
                }
            }
        }
        let tensor = TensorFloat::CreateFromArray(&self.shape, &self.input)?;
        let binding = LearningModelBinding::CreateFromSession(&self.session)?;
        binding.Bind(h!("pixel_values"), &tensor)?;
        let eval = self.session.Evaluate(&binding, h!("OneTake"))?;
        if !eval.Succeeded()? {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                eval.ErrorStatus()?,
            )));
        }
        let output: TensorFloat = eval.Outputs()?.Lookup(h!("alphas"))?.cast()?;
        let mut mask = vec![0.; AREA];
        let count = output.GetAsVectorView()?.GetMany(0, &mut mask)?;
        if count as usize != AREA || mask.iter().any(|v| !v.is_finite()) {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL,
                "Invalid person mask",
            ));
        }
        Ok(mask)
    }
}
// A decoder worker owns one lazy CPU session. No model is opened during capture.
#[derive(Default)]
pub(super) struct Effect {
    model: Option<Segmenter>,
    previous: Vec<f32>,
}
impl Effect {
    pub fn cut(&mut self) {
        self.previous.clear();
    }
    pub fn apply(&mut self, frame: &mut [u8], side: usize, strength: f32) -> std::io::Result<()> {
        if strength <= 0. {
            return Ok(());
        }
        let unavailable = |e: windows::core::Error| {
            std::io::Error::other(format!(
                "Background blur unavailable. Check selfie.onnx and Windows ML, or disable blur. {e}"
            ))
        };
        if self.model.is_none() {
            self.model = Some(Segmenter::new().map_err(unavailable)?);
        }
        let mut mask = self
            .model
            .as_mut()
            .unwrap()
            .predict(frame, side)
            .map_err(unavailable)?;
        for (v, old) in mask.iter_mut().zip(&self.previous) {
            // Stabilize small variations without dragging a silhouette behind motion.
            let blend = 0.35 * (1. - (*v - old).abs() * 3.).max(0.);
            *v += blend * (old - *v);
        }
        composite(frame, side, strength, &mask);
        self.previous = mask;
        Ok(())
    }
}
type Pixel = [f32; 4];
// Transposing between passes keeps both sliding windows contiguous.
fn pass(src: &[Pixel], out: &mut [Pixel], r: usize) {
    for (y, row) in src.chunks_exact(SIDE).enumerate() {
        let mut sum = [0.; 4];
        for p in &row[..r] {
            for c in 0..4 {
                sum[c] += p[c]
            }
        }
        for x in 0..SIDE {
            if x + r < SIDE {
                for c in 0..4 {
                    sum[c] += row[x + r][c]
                }
            }
            if x > r {
                for c in 0..4 {
                    sum[c] -= row[x - r - 1][c]
                }
            }
            let count = ((x + r + 1).min(SIDE) - x.saturating_sub(r)) as f32;
            out[x * SIDE + y] = sum.map(|v| v / count);
        }
    }
}
fn composite(frame: &mut [u8], side: usize, strength: f32, mask: &[f32]) {
    let mut layer = vec![[0.; 4]; AREA];
    let mut scratch = layer.clone();
    // Weight colors by background probability to keep skin and hair out of the blur.
    for (i, p) in layer.iter_mut().enumerate() {
        let x = (2 * (i % SIDE) + 1) * side / (2 * SIDE);
        let y = (2 * (i / SIDE) + 1) * side / (2 * SIDE);
        let weight = (1. - mask[i]).clamp(0., 1.);
        for c in 0..3 {
            p[c] = frame[(y * side + x) * 4 + c] as f32 * weight;
        }
        p[3] = weight;
    }
    let radius = (2. + strength * 15.).round() as usize;
    for _ in 0..3 {
        pass(&layer, &mut scratch, radius);
        pass(&scratch, &mut layer, radius);
    }
    let axes: Vec<_> = (0..side)
        .map(|i| {
            let v =
                ((i as f32 + 0.5) * SIDE as f32 / side as f32 - 0.5).clamp(0., (SIDE - 1) as f32);
            (v as usize, (v as usize + 1).min(SIDE - 1), v.fract())
        })
        .collect();
    for (row, &(y, yy, dy)) in frame.chunks_exact_mut(side * 4).zip(&axes) {
        for (pixel, &(x, xx, dx)) in row.chunks_exact_mut(4).zip(&axes) {
            let ids = [y * SIDE + x, y * SIDE + xx, yy * SIDE + x, yy * SIDE + xx];
            let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let sample = |v: [f32; 4]| mix(mix(v[0], v[1], dx), mix(v[2], v[3], dx), dy);
            let fg = ((sample(ids.map(|i| mask[i])) - 0.15) / 0.70).clamp(0., 1.);
            if fg >= 1. {
                continue;
            }
            let weight = sample(ids.map(|i| layer[i][3]));
            if weight < 0.001 {
                continue;
            }
            let opacity = (1. - fg * fg * (3. - 2. * fg)) * (strength * 10.).min(1.);
            for c in 0..3 {
                let blurred = sample(ids.map(|i| layer[i][c])) / weight;
                pixel[c] = mix(pixel[c] as f32, blurred, opacity).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_strength() {
        let mut raw = vec![255; AREA * 4];
        for i in 0..AREA {
            raw[i * 4] = if i % SIDE < 128 { 0 } else { 255 };
        }
        let mut low = raw.clone();
        let mask = vec![0.; AREA];
        composite(&mut low, SIDE, 0.15, &mask);
        composite(&mut raw, SIDE, 1., &mask);
        assert!(raw[(SIDE * 100 + 116) * 4] > low[(SIDE * 100 + 116) * 4]);
    }
    #[test]
    fn disabled_and_edges() {
        let mut fx = Effect::default();
        let mut raw = vec![0u8; AREA * 4];
        for i in 0..AREA {
            raw[i * 4] = (i % 2 * 255) as u8;
            raw[i * 4 + 3] = 255;
        }
        let mut out = raw.clone();
        fx.apply(&mut out, SIDE, 0.).unwrap();
        assert!(fx.model.is_none() && out == raw);
        let mut mask = vec![0.; AREA];
        for y in 0..SIDE {
            mask[y * SIDE..y * SIDE + 128].fill(1.);
        }
        composite(&mut out, SIDE, 0.8, &mask);
        assert!(out[..128 * 4] == raw[..128 * 4]);
        assert!((out[200 * 4] as i32 - 128).abs() < 4);
        assert!(out.chunks_exact(4).all(|p| p[3] == 255));
    }
    #[test]
    #[ignore = "Requires synthetic portrait and Windows ML"]
    fn portrait() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts");
        let image = std::fs::read(root.join("blur.rgba")).unwrap();
        let now = std::time::Instant::now();
        let mut model = Segmenter::new().unwrap();
        println!("Load {:?}", now.elapsed());
        let now = std::time::Instant::now();
        let mask = model.predict(&image, 256).unwrap();
        println!(
            "Face {}, background {}, prediction {:?}",
            mask[128 * 256 + 128],
            mask[32 * 256 + 32],
            now.elapsed()
        );
        assert!(mask[128 * 256 + 128] > 0.9 && mask[32 * 256 + 32] < 0.1);
        if let Ok(reference) = std::fs::read(root.join("reference-mask.f32")) {
            assert_eq!(reference.len(), AREA * 4);
            let error = reference
                .chunks_exact(4)
                .zip(mask)
                .map(|(bytes, v)| (f32::from_le_bytes(bytes.try_into().unwrap()) - v).abs())
                .fold(0f32, f32::max);
            println!("Max reference error {error}");
            assert!(error < 0.005);
        }
    }
}

pub(super) fn strength(doc: &onetake_core::Document) -> f32 {
    let (enabled, s) = doc.background_blur();
    if enabled { s } else { 0. }
}
