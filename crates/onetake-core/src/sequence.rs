use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};
type Extra = BTreeMap<String, serde_json::Value>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Bubble {
    pub visible: bool,
    pub shape: String,
    pub center_x: f32,
    pub center_y: f32,
    pub size: f32,
    #[serde(flatten)]
    extra: Extra,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub source_id: String,
    pub source_in: u64,
    pub source_out: u64,
    pub camera: Bubble,
    #[serde(flatten)]
    extra: Extra,
}
impl Clip {
    pub fn duration(&self) -> u64 {
        self.source_out - self.source_in
    }
}
#[derive(Clone, Debug)]
pub struct Source {
    pub folder: PathBuf,
    pub duration: u64,
    pub mic: bool,
    pub camera: bool,
    pub markers: Vec<u64>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Sequence(pub Vec<Clip>);
impl Sequence {
    pub fn append(&mut self, id: &str, duration: u64, camera: bool) {
        self.0.push(Clip {
            id: Uuid::new_v4().to_string(),
            source_id: id.into(),
            source_in: 0,
            source_out: duration,
            camera: Bubble {
                visible: camera,
                shape: "circle".into(),
                center_x: 0.88,
                center_y: 0.8,
                size: 0.28,
                extra: Extra::new(),
            },
            extra: Extra::new(),
        });
    }
    pub fn duration(&self) -> u64 {
        self.0.iter().map(Clip::duration).sum()
    }
    pub fn start(&self, i: usize) -> u64 {
        self.0.iter().take(i).map(Clip::duration).sum()
    }
    // Ranges are half-open. Exactly at a cut, show the incoming clip.
    pub fn locate(&self, mut time: u64) -> Option<(usize, u64)> {
        for (i, c) in self.0.iter().enumerate() {
            if time < c.duration() {
                return Some((i, c.source_in + time));
            }
            time -= c.duration();
        }
        None
    }
    pub fn marks(&self, sources: &HashMap<String, Source>) -> Vec<u64> {
        let mut start = 0;
        let mut result = Vec::new();
        for c in &self.0 {
            for &m in &sources[&c.source_id].markers {
                if (c.source_in..c.source_out).contains(&m) {
                    result.push(start + (m - c.source_in));
                }
            }
            start += c.duration();
        }
        result.sort_unstable();
        result
    }
    pub fn split(&mut self, at: u64) -> bool {
        let Some((i, t)) = self.locate(at) else {
            return false;
        };
        if t == self.0[i].source_in {
            return false;
        }
        let mut next = self.0[i].clone();
        self.0[i].source_out = t;
        next.source_in = t;
        next.id = Uuid::new_v4().to_string();
        self.0.insert(i + 1, next);
        true
    }
    pub fn cut(&mut self, from: u64, to: u64) -> bool {
        if from >= to || to > self.duration() {
            return false;
        }
        self.split(to);
        self.split(from);
        let mut start = 0;
        self.0.retain(|c| {
            let keep = start < from || start >= to;
            start += c.duration();
            keep
        });
        true
    }
    pub fn move_clip(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.0.len() || to >= self.0.len() {
            return false;
        }
        let clip = self.0.remove(from);
        self.0.insert(to, clip);
        true
    }
    fn validate(&self, sources: &HashMap<String, Source>) -> io::Result<()> {
        let mut ids = HashSet::new();
        let mut total = 0u64;
        for c in &self.0 {
            let b = &c.camera;
            if !ids.insert(&c.id)
                || c.source_in >= c.source_out
                || sources
                    .get(&c.source_id)
                    .is_none_or(|s| s.duration < c.source_out)
                || ![b.center_x, b.center_y, b.size]
                    .iter()
                    .all(|v| (0.0..=1.0).contains(v))
                || b.size == 0.
                || !matches!(b.shape.as_str(), "circle" | "rounded")
            {
                return Err(io::Error::other(
                    "Invalid clip, camera layout or source range.",
                ));
            }
            total = total
                .checked_add(c.duration())
                .filter(|t| *t <= i64::MAX as u64 / 48)
                .ok_or_else(|| io::Error::other("Sequence too long."))?;
        }
        Ok(())
    }
}
impl Document {
    pub fn sequence(&self) -> io::Result<(Sequence, HashMap<String, Source>)> {
        let mut sources = HashMap::new();
        let invalid = || io::Error::other("Unsupported recording or media path.");
        for s in &self.project.sources {
            let id = s["id"].as_str().ok_or_else(invalid)?;
            validate_name(id)?;
            let duration = s["duration"].as_u64().ok_or_else(invalid)?;
            if s["type"] != "recording"
                || duration == 0
                || duration > i64::MAX as u64 / 48
                || sources.contains_key(id)
            {
                return Err(invalid());
            }
            let streams = &s["streams"];
            for (kind, file) in [
                ("screen", "screen.mkv"),
                ("microphone", "microphone.wav"),
                ("camera", "camera.mkv"),
            ] {
                if (kind == "screen" || !streams[kind].is_null())
                    && streams[kind] != format!("media/{id}/{file}")
                {
                    return Err(invalid());
                }
            }
            sources.insert(
                id.to_owned(),
                Source {
                    folder: self.path.parent().unwrap().join("media").join(id),
                    duration,
                    mic: !streams["microphone"].is_null(),
                    camera: !streams["camera"].is_null(),
                    markers: vec![],
                },
            );
        }
        for (id, m) in self.markers() {
            if let Some(source) = sources.get_mut(id) {
                source.markers.push(m)
            }
        }
        let track = &self.project.timeline.tracks[0];
        if track.kind != "sequence" {
            return Err(invalid());
        }
        let seq = Sequence(
            track
                .clips
                .iter()
                .cloned()
                .map(serde_json::from_value)
                .collect::<Result<_, _>>()?,
        );
        seq.validate(&sources)?;
        Ok((seq, sources))
    }
    pub fn set_sequence(&mut self, seq: &Sequence) -> io::Result<()> {
        seq.validate(&self.sequence()?.1)?;
        self.project.timeline.tracks[0].clips = seq
            .0
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<_, _>>()?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_roundtrip() -> io::Result<()> {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut d = Document::create(&root, "Demo", Preset::Standard)?;
        d.add_recording("take-001", 1000, true, true, &[120, 300, 900])?;
        d.project.timeline.tracks[0].clips[0]["future"] = true.into();
        let (mut seq, src) = d.sequence()?;
        assert!(!seq.split(0) && !seq.split(1000));
        assert!(seq.split(300));
        assert_eq!(seq.locate(300), Some((1, 300)));
        assert_eq!(seq.marks(&src), [120, 300, 900]);
        assert!(seq.cut(100, 300));
        assert_eq!(seq.marks(&src), [100, 700]);
        assert!(seq.move_clip(1, 0));
        assert_eq!(seq.marks(&src), [0, 600]);
        seq.0[0].camera.visible = false;
        d.set_sequence(&seq)?;
        d.save()?;
        let reopened = Document::open(d.path())?;
        assert_eq!(reopened.sequence()?.0, seq);
        assert_eq!(reopened.project.timeline.tracks[0].clips[0]["future"], true);
        assert_eq!(reopened.markers().count(), 3);
        seq.0[0].source_out = 1001;
        assert!(d.set_sequence(&seq).is_err());
        d.project.sources[0]["streams"]["screen"] = "../outside.mkv".into();
        assert!(d.sequence().is_err());
        fs::remove_dir_all(root)
    }
}
