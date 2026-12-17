use super::*;
use std::time::{Duration, Instant};
#[test]
#[ignore = "Uses the six-second synthetic fixture and portable FFmpeg on PATH"]
fn edited_playback() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts");
    let path = root.join("sync-6-false/media/take-001");
    let mut dir = "Timeline demo".to_owned();
    for i in 1.. {
        if !root.join(&dir).exists() {
            break;
        }
        dir = format!("Timeline demo {i}");
    }
    let mut doc = Document::create(&root, &dir, onetake_core::Preset::Standard).unwrap();
    let dest = root.join(&dir).join("media/take-001");
    std::fs::create_dir(&dest).unwrap();
    for name in ["screen.mkv", "camera.mkv", "microphone.wav", "timing.json"] {
        std::fs::copy(path.join(name), dest.join(name)).unwrap();
    }
    doc.add_recording(
        "take-001",
        6000000,
        true,
        true,
        &[500000, 1500000, 2500000, 4500000],
    )
    .unwrap();
    let mut ed = Editor::open(&doc).unwrap();
    ed.step(true);
    assert_eq!(ed.at, 33334);
    ed.step(false);
    assert_eq!(ed.at, 0);
    let mut dirty = false;
    let mut next = ed.seq.clone();
    next.cut(1000000, 2000000);
    next.split(3000000);
    next.move_clip(2, 0);
    next.0[1].camera.visible = false;
    next.0[2].camera.shape = "rounded".into();
    next.0[2].camera.center_x = 0.2;
    ed.apply(&mut doc, &mut dirty, next.clone(), 0, 0);
    assert_eq!(ed.marks, [500000, 2500000, 3500000]);
    ed.history(&mut doc, &mut dirty, true);
    assert_eq!(ed.seq.duration(), 6000000);
    ed.history(&mut doc, &mut dirty, false);
    assert_eq!(ed.seq, next);
    doc.save().unwrap();
    println!("Demo {}", doc.path().display());
    let (seq, sources) = Document::open(doc.path()).unwrap().sequence().unwrap();
    assert_eq!(
        wave::analyze(&sources["take-001"], &AtomicBool::new(true))
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::Interrupted
    );
    let waves = wave::analyze(&sources["take-001"], &AtomicBool::new(false)).unwrap();
    let gaps = wave::silences(
        &seq,
        &HashMap::from([("take-001".to_owned(), waves)]),
        -40,
        700,
    );
    assert_eq!(gaps.len(), 2);
    let started = Instant::now();
    let mut count = 0;
    let mut samples = 0;
    let mut max_wait = Duration::ZERO;
    let mut last = started;
    for item in decode::start(seq.clone(), sources.clone(), 0, true) {
        let f = item.unwrap();
        max_wait = max_wait.max(last.elapsed());
        last = Instant::now();
        let on = (12..18).contains(&(count % 30));
        assert_eq!(f.screen[0] > 128, on, "screen frame {count}");
        assert_eq!(f.camera.is_none(), (60..90).contains(&count));
        if let Some(cam) = f.camera {
            assert_eq!(cam[0] > 128, on, "camera frame {count}")
        }
        assert_eq!(
            f.audio.iter().any(|v| v.unsigned_abs() > 500),
            on,
            "sound frame {count}"
        );
        assert_eq!(f.at, (count * 1_000_000u64).div_ceil(30));
        assert!((f.aspect - 16. / 9.).abs() < 0.001);
        samples += f.audio.len();
        count += 1;
    }
    println!(
        "Decoded {count} frames and {samples} samples in {:?}, longest wait {max_wait:?}",
        started.elapsed()
    );
    assert_eq!(samples, 240000);
    assert_eq!(count, 150);
    for at in [499000, 1999999, 2450000, 4999999] {
        let f = decode::start(seq.clone(), sources.clone(), at, false)
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(f.screen[0] > 128, at % 1000000 < 600000);
    }
    let mut fractional = seq.clone();
    for cut in [2500432, 1234567, 123456, 23345] {
        assert!(fractional.cut(cut, cut + 13111));
    }
    let mut samples = 0;
    for frame in decode::start(fractional.clone(), sources.clone(), 77777, true) {
        let f = frame.unwrap();
        assert_eq!(samples, ((f.at - 77777) * 48 + 500) / 1000);
        samples += f.audio.len() as u64;
    }
    assert_eq!(samples, ((fractional.duration() - 77777) * 48 + 500) / 1000);
    let ctx = egui::Context::default();
    ed.player.muted = true;
    ed.seek(1888000);
    ed.toggle();
    let start = Instant::now();
    while ed.player.playing {
        assert!(start.elapsed() < Duration::from_secs(8));
        let _ = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(970., 620.))),
                ..Default::default()
            },
            |ui| {
                CentralPanel::default().show(ui, |ui| ed.show(ui, &mut doc, &mut dirty, false));
            },
        );
        std::thread::sleep(Duration::from_millis(12));
    }
    assert_eq!(ed.at, seq.duration(), "{}", ed.player.message);
}

#[test]
#[ignore = "Uses the generated timeline tour and portable FFmpeg"]
fn tour_preview() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts/OneTake timeline tour/project.json");
    let mut doc = Document::open(&path).unwrap();
    let mut ed = Editor::open(&doc).unwrap();
    let ctx = egui::Context::default();
    let mut dirty = false;
    for (time, cam) in [(0, true), (2_500_000, false), (3_500_000, true)] {
        let f = decode::start(ed.seq.clone(), ed.sources.clone(), time, false)
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(f.camera.is_some(), cam);
        assert!(f.screen[0] < 50);
        if cam {
            assert!(f.camera.unwrap()[0] > 200);
        }
        ed.seek(time);
        let start = Instant::now();
        for width in [670., 970.] {
            loop {
                assert!(start.elapsed() < Duration::from_secs(4));
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 800.))),
                        ..Default::default()
                    },
                    |ui| {
                        CentralPanel::default().show(ui, |ui| {
                            ed.show(ui, &mut doc, &mut dirty, false);
                            assert!(
                                ui.min_rect().width() <= width + 1.,
                                "Unexpected horizontal overflow {:?}",
                                ui.min_rect()
                            );
                        });
                    },
                );
                let uploaded = output
                    .textures_delta
                    .set
                    .iter()
                    .any(|(_, delta)| delta.image.size() == [640, 360]);
                if uploaded || width > 900. {
                    break;
                }
                std::thread::sleep(Duration::from_millis(12));
            }
        }
        assert!(!dirty);
    }
    assert_eq!(ed.gaps.len(), 2);
    let (a, b) = ed.gaps[0];
    let mut next = ed.seq.clone();
    next.cut(a, b);
    ed.apply(&mut doc, &mut dirty, next, a, 0);
    assert_eq!(ed.seq.duration(), 4200000);
    assert_eq!(ed.gaps.len(), 1);
    ed.history(&mut doc, &mut dirty, true);
    assert_eq!(ed.seq.duration(), 5000000);
}
