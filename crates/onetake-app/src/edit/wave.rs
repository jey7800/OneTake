use super::*;
use std::fs::File;
use std::io::{BufReader, Error, Result};
pub const STEP: u64 = 10_000;
pub fn open(s: &Source) -> Result<hound::WavReader<BufReader<File>>> {
    let w = hound::WavReader::open(s.folder.join("microphone.wav")).map_err(Error::other)?;
    let spec = w.spec();
    if spec.channels != 1
        || spec.sample_rate != 48000
        || spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
    {
        return Err(Error::other("Expected 48 kHz mono PCM"));
    }
    Ok(w)
}
pub fn analyze(s: &Source, cancel: &AtomicBool) -> Result<Vec<u16>> {
    let mut w = open(s)?;
    let mut peaks = vec![];
    let mut high = 0;
    for (i, sample) in w.samples::<i16>().enumerate() {
        if i % 16384 == 0 && cancel.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        high = high.max(sample.map_err(Error::other)?.unsigned_abs());
        if i % 480 == 479 {
            peaks.push(high);
            high = 0;
        }
    }
    if w.duration() % 480 != 0 {
        peaks.push(high)
    }
    Ok(peaks)
}
pub type Waves = HashMap<String, Vec<u16>>;
pub fn silences(seq: &Sequence, waves: &Waves, db: i32, min_ms: u64) -> Vec<(u64, u64)> {
    let threshold = 32768. * 10f32.powf(db as f32 / 20.);
    let mut start = 0;
    let mut gaps = vec![];
    for c in &seq.0 {
        if let Some(peaks) = waves.get(&c.source_id) {
            let mut quiet = None;
            let mut end = c.source_in;
            for i in c.source_in / STEP..c.source_out.div_ceil(STEP) {
                let Some(&v) = peaks.get(i as usize) else {
                    break;
                };
                if (v as f32) <= threshold {
                    quiet.get_or_insert(end);
                } else if let Some(from) = quiet.take()
                    && end - from >= min_ms * 1000
                {
                    gaps.push((start + (from - c.source_in), start + (end - c.source_in)))
                }
                end = ((i + 1) * STEP).min(c.source_out);
            }
            if let Some(from) = quiet
                && end - from >= min_ms * 1000
            {
                gaps.push((start + (from - c.source_in), start + (end - c.source_in)))
            }
        }
        start += c.duration();
    }
    gaps
}
#[test]
fn silence_edges() {
    let seq:Sequence=Sequence(vec![serde_json::from_value(serde_json::json!({"sourceId":"a","sourceIn":5000,"sourceOut":995000,"id":"x","camera":{"visible":false,"centerX":0.5,"centerY":0.5,"size":0.2,"shape":"circle"}})).unwrap()]);
    let mut peaks = vec![0; 100];
    peaks[50] = 1000;
    let waves = HashMap::from([("a".into(), peaks)]);
    assert_eq!(
        silences(&seq, &waves, -40, 400),
        [(0, 495000), (505000, 990000)]
    );
    assert_eq!(silences(&seq, &waves, -20, 400), [(0, 990000)]);
    assert!(silences(&seq, &waves, -40, 500).is_empty());
    assert!(silences(&seq, &HashMap::new(), -40, 400).is_empty());
}
