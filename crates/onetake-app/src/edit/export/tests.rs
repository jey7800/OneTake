use super::*;
fn fixture() -> Plan {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts")
        .canonicalize()
        .unwrap();
    let doc =
        onetake_core::Document::open(&root.join("OneTake timeline tour/project.json")).unwrap();
    let (seq, sources) = doc.sequence().unwrap();
    let folder = root.join(format!(
        "export-check-{}-{:?}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        thread::current().id()
    ));
    Plan {
        seq,
        sources,
        preset: Preset::Compact,
        folder,
        cpu: true,
        blur: 0.,
        clean: None,
    }
}
#[test]
#[ignore = "Requires the synthetic timeline tour and portable FFmpeg"]
fn export_tour() {
    let mut plan = fixture();
    let folder = plan.folder.clone();
    println!("{}", folder.display());
    fs::create_dir(&folder).unwrap();
    let prior = folder.join("OneTake-001.mp4");
    fs::write(&prior, b"existing").unwrap();
    for (preset, cpu) in [(Preset::Compact, true), (Preset::Standard, false)] {
        let p = Progress::default();
        plan.preset = preset;
        plan.cpu = cpu;
        let (file, hw) = run(plan, &p).unwrap();
        println!("{preset:?} hw={hw} {}", file.display());
        assert_eq!(fs::read(&prior).unwrap(), b"existing");
        plan = fixture();
        plan.folder = folder.clone();
    }
    let source = plan.sources.get_mut("take-001").unwrap();
    source.mic = false;
    source.camera = false;
    plan.seq.cut(812345, 4444666);
    let (file, _) = run(plan, &Progress::default()).unwrap();
    println!("Silent fractional cut {}", file.display());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 4);
}
#[test]
#[ignore = "Requires the synthetic timeline tour and portable FFmpeg"]
fn cancel_export() {
    let plan = fixture();
    let folder = plan.folder.clone();
    let p = Arc::new(Progress::default());
    let control = p.clone();
    let job = thread::spawn(move || run(plan, &control));
    while !job.is_finished()
        && (p.stage.load(Ordering::Relaxed) == 0 || p.done.load(Ordering::Relaxed) == 0)
    {
        thread::sleep(Duration::from_millis(2))
    }
    p.cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        job.join().unwrap().unwrap_err().to_string(),
        "Export cancelled."
    );
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    let mut plan = fixture();
    plan.sources.get_mut("take-001").unwrap().folder = folder.clone();
    plan.folder = folder.clone();
    assert!(run(plan, &Progress::default()).is_err());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

#[test]
#[ignore = "Exercises CPU retry with the tour fixture and an injected encoder failure"]
fn retry_export() {
    let mut plan = fixture();
    plan.cpu = false;
    let p = Progress::default();
    let work = Work::create(&plan.folder).unwrap();
    audio(&plan, &p, &work.0.join("sound.wav")).unwrap();
    let (file, hw) = select_encoder(&plan, &p, &work, |hardware| {
        if hardware {
            fs::write(work.0.join("hardware.mp4"), b"interrupted")?;
            Err(EncodingFailed.into())
        } else {
            encode(&plan, &p, &work, false)
        }
    })
    .unwrap();
    assert!(!hw);
    assert!(!work.0.join("hardware.mp4").exists());
    assert!(fs::metadata(file).unwrap().len() > 1024);
    assert_eq!(p.stage.load(Ordering::Relaxed), 3);
}

#[test]
#[ignore = "Uses the synthetic pause test project specified in ONETAKE_PAUSE_FIXTURE"]
fn export_pauses() {
    let path = PathBuf::from(std::env::var_os("ONETAKE_PAUSE_FIXTURE").unwrap());
    let doc = onetake_core::Document::open(&path).unwrap();
    let mut plan = fixture();
    (plan.seq, plan.sources) = doc.sequence().unwrap();
    assert_eq!(plan.seq.0.len(), 21);
    println!(
        "Expected {} frames for {} microseconds",
        plan.frames(),
        plan.seq.duration()
    );
    let (path, _) = run(plan, &Progress::default()).unwrap();
    println!("Pause export {}", path.display());
}

#[test]
fn portrait_bounds() {
    let mut seq = Sequence::default();
    seq.append("take", 1000000, true);
    let b = &mut seq.0[0].camera;
    b.center_x = 1.;
    b.center_y = 0.;
    let (x, y, n) = picture::layout(1280, 720, 0.5, b);
    assert_eq!(y, 0);
    assert_eq!(x + n, 820);
    assert_eq!(n, 100);
}

#[test]
#[ignore = "Uses the synthetic speech fixture and portable FFmpeg"]
fn voice_export() {
    use onetake_core::Document;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts")
        .canonicalize()
        .unwrap();
    let name = format!(
        "Voice demo {}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    );
    let mut doc = Document::create(&root, &name, Preset::Compact).unwrap();
    let folder = root.join(&name);
    println!("{}", folder.display());
    let take = folder.join("media/take-001");
    fs::create_dir(&take).unwrap();
    for f in ["microphone.wav", "screen.mkv"] {
        fs::copy(root.join("voice-fixture").join(f), take.join(f)).unwrap();
    }
    fs::write(
        take.join("timing.json"),
        r#"{"timebase":1000000,"duration":10000000,"screenFrames":300}"#,
    )
    .unwrap();
    let raw = fs::read(take.join("microphone.wav")).unwrap();
    doc.add_recording("take-001", 10000000, false, true, &[1000000])
        .unwrap();
    assert!(!doc.clean_voice());
    doc.set_clean_voice(true);
    doc.save().unwrap();
    let doc = Document::open(doc.path()).unwrap();
    assert!(doc.clean_voice());
    let (mut seq, sources) = doc.sequence().unwrap();
    let mut state = voice::Cleanup::default();
    let started = std::time::Instant::now();
    state.update(&doc, &seq, &sources);
    assert!(!state.ready());
    while !state.poll() {
        assert!(started.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(5));
    }
    let track = state.selected().unwrap();
    println!(
        "Processed in {:?}, {:.2} LUFS",
        started.elapsed(),
        track.level
    );
    fs::copy(track.path(), folder.join("clean.wav")).unwrap();
    let path = track.path();
    let expected = hound::WavReader::open(&path)
        .unwrap()
        .into_samples::<i16>()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(expected.len(), 480000);
    let mut actual = vec![];
    for frame in super::super::decode::start_with_voice(
        seq.clone(),
        sources.clone(),
        1234567,
        true,
        Some(track.clone()),
        0.,
    ) {
        actual.extend(frame.unwrap().audio);
    }
    assert_eq!(actual.len(), 480000 - samples(1234567) as usize);
    assert!(actual == expected[samples(1234567) as usize..]);
    let plan = Plan {
        seq: seq.clone(),
        sources: sources.clone(),
        preset: Preset::Compact,
        folder: folder.join("exports"),
        cpu: true,
        blur: 0.,
        clean: Some(track),
    };
    run(plan, &Progress::default()).unwrap();
    state.reset();
    assert!(!path.exists());
    seq.cut(123456, 321012);
    state.update(&doc, &seq, &sources);
    state.reset();
    while !state.poll() {
        assert!(started.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(state.selected().is_none());
    state.update(&doc, &seq, &sources);
    while !state.poll() {
        assert!(started.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(state.selected().unwrap().samples, samples(seq.duration()));
    drop(state);
    assert_eq!(fs::read_dir(folder.join("cache")).unwrap().count(), 0);
    assert!(fs::read(take.join("microphone.wav")).unwrap() == raw);
}

#[test]
#[ignore = "Uses a synthetic camera portrait, the timeline tour and portable FFmpeg"]
fn blur_demo() {
    use onetake_core::Document;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts")
        .canonicalize()
        .unwrap();
    let name = format!(
        "Blur demo {}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    );
    let mut doc = Document::create(&root, &name, Preset::Compact).unwrap();
    let folder = root.join(&name);
    println!("Demo {}", folder.display());
    let take = folder.join("media/take-001");
    fs::create_dir(&take).unwrap();
    for file in ["screen.mkv", "timing.json", "microphone.wav"] {
        fs::copy(
            root.join("OneTake timeline tour/media/take-001").join(file),
            take.join(file),
        )
        .unwrap();
    }
    fs::copy(root.join("blur-camera.mkv"), take.join("camera.mkv")).unwrap();
    doc.add_recording("take-001", 6000000, true, true, &[500000, 2500000, 4500000])
        .unwrap();
    assert!(!doc.background_blur().0);
    let mut seq = fixture().seq;
    for c in &mut seq.0 {
        c.camera.size = 0.48;
        c.camera.center_y = 0.55;
    }
    seq.0[0].camera.center_x = 0.805;
    seq.0[2].camera.center_x = 0.195;
    doc.set_sequence(&seq).unwrap();
    doc.set_background_blur(true, 0.65);
    doc.save().unwrap();
    let doc = Document::open(doc.path()).unwrap();
    assert_eq!(doc.background_blur(), (true, 0.65));
    let (seq, sources) = doc.sequence().unwrap();
    for i in 0..12 {
        let at = [0, 2_500_000, 4_000_000, 3_100_000][i % 4];
        let f = super::super::decode::start_with_voice(
            seq.clone(),
            sources.clone(),
            at,
            false,
            None,
            0.65,
        )
        .recv_timeout(Duration::from_secs(8))
        .unwrap()
        .unwrap();
        assert_eq!(f.camera.is_none(), at == 2_500_000);
    }
    let mut count = 0;
    for f in
        super::super::decode::start_with_voice(seq.clone(), sources.clone(), 0, true, None, 0.65)
    {
        let f = f.unwrap();
        assert_eq!(f.camera.is_none(), (60..90).contains(&count));
        if count == 0 {
            fs::write(folder.join("preview.rgba"), f.camera.unwrap()).unwrap();
        }
        count += 1;
    }
    assert_eq!(count, 150);
    for (preset, blur) in [
        (Preset::Compact, 0.),
        (Preset::Compact, 0.65),
        (Preset::Standard, 0.65),
    ] {
        let plan = Plan {
            seq: seq.clone(),
            sources: sources.clone(),
            preset,
            folder: folder.join("exports"),
            cpu: preset == Preset::Compact,
            clean: None,
            blur,
        };
        let now = std::time::Instant::now();
        let (_, hw) = run(plan, &Progress::default()).unwrap();
        println!(
            "{preset:?} blur={blur} hardware={hw} elapsed={:?}",
            now.elapsed()
        );
    }
    assert!(
        fs::read(take.join("camera.mkv")).unwrap()
            == fs::read(root.join("blur-camera.mkv")).unwrap()
    );
}

#[test]
#[ignore = "Uses synthetic tour, voice and camera fixtures and packaged FFmpeg"]
fn release_flow() {
    let mut doc = crate::capture::tests::release_fixture();
    assert_eq!(doc.markers().count(), 3);
    let (mut seq, _) = doc.sequence().unwrap();
    assert_eq!(seq.0.len(), 3);
    let layout = fixture().seq;
    for (clip, template) in seq.0.iter_mut().zip(layout.0) {
        clip.camera = template.camera;
        clip.camera.size = 0.36;
        clip.camera.center_x = 0.82;
        clip.camera.center_y = 0.6;
    }
    seq.cut(0, 100000);
    seq.cut(seq.duration() - 100000, seq.duration());
    doc.set_sequence(&seq).unwrap();
    doc.set_clean_voice(true);
    doc.set_background_blur(true, 0.65);
    doc.save().unwrap();
    let doc = onetake_core::Document::open(doc.path()).unwrap();
    let folder = doc.path().parent().unwrap().join("exports");
    let (seq, sources) = doc.sequence().unwrap();
    let (enabled, blur) = doc.background_blur();
    assert!(enabled && doc.clean_voice());
    let mut state = voice::Cleanup::default();
    state.update(&doc, &seq, &sources);
    let start = std::time::Instant::now();
    while !state.poll() {
        assert!(start.elapsed() < Duration::from_secs(30));
        thread::sleep(Duration::from_millis(10));
    }
    let track = state.selected().unwrap();
    let mut audio = 0;
    let mut transitions = vec![];
    for frame in super::super::decode::start_with_voice(
        seq.clone(),
        sources.clone(),
        0,
        true,
        Some(track.clone()),
        blur,
    ) {
        let f = frame.unwrap();
        audio += f.audio.len();
        if transitions.last() != Some(&f.camera.is_some()) {
            transitions.push(f.camera.is_some());
        }
    }
    assert_eq!(transitions, [true, false, true]);
    assert_eq!(audio, samples(seq.duration()) as usize);
    run(
        Plan {
            seq,
            sources,
            preset: Preset::Compact,
            folder,
            cpu: true,
            blur,
            clean: Some(track),
        },
        &Progress::default(),
    )
    .unwrap();
}
