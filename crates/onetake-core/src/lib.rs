mod sequence;
pub use sequence::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Instant,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

pub const TIMEBASE: u64 = 1_000_000;
pub struct Clock(Instant);
impl Clock {
    pub fn start() -> Self {
        Self(Instant::now())
    }
    pub fn micros(&self) -> u64 {
        self.0.elapsed().as_micros() as u64
    }
}
fn now() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .expect("UTC timestamp")
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum Preset {
    #[default]
    Standard,
    Compact,
}
pub fn default_shortcuts() -> [char; 3] {
    ['R', 'P', 'M']
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Reading {
    pub font: u16,
    pub width: u16,
    pub opacity: u16,
    pub speed: u16,
    pub bar: bool,
}
impl Default for Reading {
    fn default() -> Self {
        Self {
            font: 24,
            width: 480,
            opacity: 88,
            speed: 22,
            bar: true,
        }
    }
}
impl Reading {
    pub fn normalize(&mut self) {
        self.font = self.font.clamp(16, 44);
        self.width = self.width.clamp(350, 760);
        self.opacity = self.opacity.clamp(35, 100);
        self.speed = self.speed.clamp(4, 90);
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            folder: None,
            recent: Vec::new(),
            preset: Preset::default(),
            shortcuts: default_shortcuts(),
            reading: Default::default(),
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub reading: Reading,
    #[serde(default = "default_shortcuts")]
    pub shortcuts: [char; 3],
    pub folder: Option<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub preset: Preset,
}
impl Settings {
    pub fn remember(&mut self, p: PathBuf) {
        self.recent.retain(|v| v != &p);
        self.recent.insert(0, p);
        self.recent.truncate(8);
    }
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(data) => {
                let mut prefs: Self = serde_json::from_slice(&data)?;
                prefs.reading.normalize();
                Ok(prefs)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn save(&self, path: &Path) -> io::Result<()> {
        atomic(path, &serde_json::to_vec_pretty(self)?)
    }
}

fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let temp = path.with_file_name(format!(".{}.tmp", Uuid::new_v4()));
    let mut f = fs::File::create_new(&temp)?;
    let result = (|| {
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Project {
    schema_version: u32,
    id: String,
    pub name: String,
    created_at: String,
    updated_at: String,
    timebase: u64,
    canvas: Canvas,
    sources: Vec<serde_json::Value>,
    timeline: Timeline,
    markers: Vec<serde_json::Value>,
    effects: Effects,
    pub export: Export,
    pub notes: String,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Canvas {
    width: u32,
    height: u32,
    fps: u32,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Timeline {
    tracks: Vec<Track>,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Track {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    clips: Vec<serde_json::Value>,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Effects {
    voice: Voice,
    background_blur: Blur,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Voice {
    enabled: bool,
    target_lufs: i32,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Blur {
    enabled: bool,
    strength: f32,
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub preset: Preset,
}

pub fn validate_name(name: &str) -> io::Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
    });
    if reserved
        || name.trim().is_empty()
        || name.trim() != name
        || name.ends_with('.')
        || name.encode_utf16().count() > 80
        || name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
    {
        return Err(io::Error::other(
            "Choose a valid Windows folder name (1–80 characters).",
        ));
    }
    Ok(())
}

pub struct Document {
    pub project: Project,
    path: PathBuf,
    original: Vec<u8>,
}
impl Document {
    pub fn background_blur(&self) -> (bool, f32) {
        let b = &self.project.effects.background_blur;
        (b.enabled, b.strength.clamp(0.0, 1.0))
    }
    pub fn set_background_blur(&mut self, enabled: bool, strength: f32) {
        self.project.effects.background_blur = Blur {
            enabled,
            strength: strength.clamp(0.0, 1.0),
        };
    }
    pub fn clean_voice(&self) -> bool {
        self.project.effects.voice.enabled
    }
    pub fn set_clean_voice(&mut self, enabled: bool) {
        self.project.effects.voice.enabled = enabled;
    }
    pub fn voice_target(&self) -> i32 {
        self.project.effects.voice.target_lufs.clamp(-24, -14)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn create(root: &Path, name: &str, preset: Preset) -> io::Result<Self> {
        validate_name(name)?;
        let stamp = now();
        let project = Project {
            schema_version: 1,
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            created_at: stamp.clone(),
            updated_at: stamp,
            timebase: TIMEBASE,
            canvas: Canvas {
                width: 1920,
                height: 1080,
                fps: 30,
            },
            sources: vec![],
            timeline: Timeline {
                tracks: vec![Track {
                    id: "main".into(),
                    kind: "sequence".into(),
                    clips: vec![],
                }],
            },
            markers: vec![],
            effects: Effects {
                voice: Voice {
                    enabled: false,
                    target_lufs: -16,
                },
                background_blur: Blur {
                    enabled: false,
                    strength: 0.65,
                },
            },
            export: Export { preset },
            notes: String::new(),
        };
        let dir = root.join(name);
        let path = dir.join("project.json");
        let original = serde_json::to_vec_pretty(&project)?;
        fs::create_dir_all(root)?;
        fs::create_dir(&dir)?;
        let folders = ["media", "cache", "recovery", "exports"];
        let result = (|| {
            for folder in folders {
                fs::create_dir(dir.join(folder))?;
            }
            atomic(&path, &original)
        })();
        if let Err(e) = result {
            for folder in folders {
                let _ = fs::remove_dir(dir.join(folder));
            }
            let _ = fs::remove_dir(dir);
            return Err(e);
        }
        Ok(Self {
            project,
            path,
            original,
        })
    }
    pub fn open(path: &Path) -> io::Result<Self> {
        if path.file_name().and_then(|f| f.to_str()) != Some("project.json") {
            return Err(io::Error::other("Select a project.json file."));
        }
        let original = fs::read(path)?;
        let project: Project = serde_json::from_slice(&original)?;
        validate_name(&project.name)?;
        if project.schema_version != 1
            || project.timebase != TIMEBASE
            || project.timeline.tracks.is_empty()
            || Uuid::parse_str(&project.id).is_err()
        {
            return Err(io::Error::other(
                "Unsupported project version or invalid project metadata.",
            ));
        }
        Ok(Self {
            project,
            path: path.into(),
            original,
        })
    }
    pub fn takes(&self) -> impl Iterator<Item = (&str, u64)> {
        self.project
            .sources
            .iter()
            .filter_map(|s| Some((s["id"].as_str()?, s["duration"].as_u64()?)))
    }
    pub fn add_take(&mut self, id: &str, duration: u64, camera: bool, mic: bool) -> io::Result<()> {
        self.add_recording(id, duration, camera, mic, &[])
    }
    pub fn markers(&self) -> impl Iterator<Item = (&str, u64)> {
        self.project
            .markers
            .iter()
            .filter_map(|m| Some((m["sourceId"].as_str()?, m["sourceTime"].as_u64()?)))
    }
    pub fn add_recording(
        &mut self,
        id: &str,
        duration: u64,
        camera: bool,
        mic: bool,
        markers: &[u64],
    ) -> io::Result<()> {
        use serde_json::json;
        validate_name(id)?;
        if duration == 0 || self.takes().any(|(key, _)| key == id) {
            return Err(io::Error::other("Invalid or duplicate recording"));
        }
        let base = format!("media/{id}");
        let mut streams = json!({"screen":format!("{base}/screen.mkv")});
        if camera {
            streams["camera"] = format!("{base}/camera.mkv").into();
        }
        if mic {
            streams["microphone"] = format!("{base}/microphone.wav").into();
        }
        self.project.sources.push(json!({"type":"recording","id":id,"streams":streams,"timing":format!("{base}/timing.json"),"duration":duration}));
        self.project.timeline.tracks[0].clips.push(json!({"id":Uuid::new_v4().to_string(),"sourceId":id,"sourceIn":0,"sourceOut":duration,"camera":{"visible":camera,"shape":"circle","centerX":0.88,"centerY":0.8,"size":0.28}}));
        let before = self.project.markers.len();
        for &t in markers.iter().filter(|&&t| t < duration) {
            self.project.markers.push(json!({"id":Uuid::new_v4().to_string(),"sourceId":id,"sourceTime":t,"type":"mistake"}));
        }
        if let Err(e) = self.save() {
            self.project.markers.truncate(before);
            self.project.sources.pop();
            self.project.timeline.tracks[0].clips.pop();
            return Err(e);
        }
        Ok(())
    }
    pub fn save(&mut self) -> io::Result<()> {
        validate_name(&self.project.name)?;
        let current = fs::read(&self.path)?;
        if current != self.original {
            return Err(io::Error::other(
                "This project changed on disk. Reopen it before saving.",
            ));
        }
        self.project.updated_at = now();
        let bytes = serde_json::to_vec_pretty(&self.project)?;
        let recovery = self.path.parent().unwrap().join("recovery");
        fs::create_dir_all(&recovery)?;
        atomic(&recovery.join("project.backup.json"), &current)?;
        atomic(&self.path, &bytes)?;
        self.original = bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unsafe_names() {
        for s in [
            "",
            "..",
            "../escape",
            "a/b",
            "a\\b",
            "CON.txt",
            "nul",
            "Lpt1",
            "ab.",
            " a",
            "x:y",
        ] {
            assert!(validate_name(s).is_err(), "{s}");
        }
    }
    #[test]
    fn round_trip_move_and_conflict() -> io::Result<()> {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut a = Document::create(&root, "Démo", Preset::Compact)?;
        assert!(Document::create(&root, "Démo", Preset::Standard).is_err());
        let mut b = Document::open(a.path())?;
        a.project.notes = "Hello".into();
        a.save()?;
        assert!(b.save().is_err());
        assert_eq!(
            fs::read(root.join("Démo/recovery/project.backup.json"))?,
            b.original
        );
        fs::rename(root.join("Démo"), root.join("Moved"))?;
        let p = Document::open(&root.join("Moved/project.json"))?.project;
        assert_eq!(p.notes, "Hello");
        assert_eq!(p.export.preset, Preset::Compact);
        fs::write(
            root.join("Moved/project.json"),
            a.original.iter().copied().take(17).collect::<Vec<_>>(),
        )?;
        assert!(Document::open(&root.join("Moved/project.json")).is_err());
        fs::remove_dir_all(root)
    }
    #[test]
    fn preferences() -> io::Result<()> {
        let path = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut prefs = Settings::load(&path)?;
        for i in 0..10 {
            prefs.remember(i.to_string().into())
        }
        prefs.remember("8".into());
        prefs.save(&path)?;
        let prefs = Settings::load(&path)?;
        assert_eq!(prefs.recent.len(), 8);
        assert_eq!(prefs.recent[0], Path::new("8"));
        fs::remove_file(path)
    }
    #[test]
    fn reader_preferences() -> io::Result<()> {
        let path = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut data = serde_json::to_value(Settings::default())?;
        data.as_object_mut().unwrap().remove("reading");
        fs::write(&path, serde_json::to_vec(&data)?)?;
        assert_eq!(Settings::load(&path)?.reading, Reading::default());
        data["reading"] = serde_json::json!({"width":910,"font":7,"opacity":4,"speed":65,"bar":false,"script":"transient"});
        fs::write(&path, serde_json::to_vec(&data)?)?;
        let prefs = Settings::load(&path)?;
        assert_eq!(
            prefs.reading,
            Reading {
                width: 760,
                font: 16,
                opacity: 35,
                speed: 65,
                bar: false
            }
        );
        prefs.save(&path)?;
        assert!(!fs::read_to_string(&path)?.contains("transient"));
        fs::remove_file(path)
    }
    #[test]
    fn reject_future_schema_without_rewriting() -> io::Result<()> {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let doc = Document::create(&root, "Future", Preset::Standard)?;
        let mut data = serde_json::to_value(&doc.project)?;
        data["schemaVersion"] = 2.into();
        let bytes = serde_json::to_vec(&data)?;
        fs::write(doc.path(), &bytes)?;
        assert!(Document::open(doc.path()).is_err());
        assert_eq!(fs::read(doc.path())?, bytes);
        fs::remove_dir_all(root)
    }
    #[test]
    fn preserve_extension_data() -> io::Result<()> {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut doc = Document::create(&root, "Tracks", Preset::Standard)?;
        let clip = serde_json::json!({"sourceId":"take-001","sourceIn":0,"sourceOut":90000000});
        doc.project.timeline.tracks[0].clips.push(clip.clone());
        doc.save()?;
        let reopened = Document::open(doc.path())?;
        assert_eq!(reopened.project.timeline.tracks[0].clips[0], clip);
        fs::remove_dir_all(root)
    }
    #[test]
    fn recordings_use_relative_paths_and_separate_clips() -> io::Result<()> {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let mut doc = Document::create(&root, "Demo", Preset::Standard)?;
        doc.add_take("take-001", 2_000_000, true, true)?;
        doc.add_take("take-002", 3_000_000, false, false)?;
        assert!(doc.add_take("take-002", 1, false, false).is_err());
        assert!(doc.add_take("../outside", 1, false, false).is_err());
        let doc = Document::open(doc.path())?;
        assert_eq!(doc.takes().count(), 2);
        let sources = &doc.project.sources;
        assert_eq!(sources[0]["streams"]["camera"], "media/take-001/camera.mkv");
        assert_eq!(
            sources[0]["streams"]["microphone"],
            "media/take-001/microphone.wav"
        );
        assert!(sources[1]["streams"].get("camera").is_none());
        let clips = &doc.project.timeline.tracks[0].clips;
        assert_eq!(clips[1]["sourceOut"], 3_000_000);
        assert_eq!(clips[1]["camera"]["visible"], false);
        fs::remove_dir_all(root)
    }
    #[test]
    fn monotonic() {
        let c = Clock::start();
        let t = c.micros();
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert!(c.micros() > t);
    }
}
