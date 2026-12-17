use super::*;
use std::path::PathBuf;
fn output() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../artifacts");
    std::fs::create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}
fn solid(w: usize, h: usize, white: bool) -> Frame {
    Frame {
        nv12: false,
        w,
        h,
        at: Instant::now(),
        data: Arc::new(vec![if white { 255 } else { 0 }; w * h * 4]),
    }
}
#[test]
#[ignore = "Requires FFmpeg on PATH"]
fn three_streams() {
    let seconds = std::env::var("ONETAKE_SECONDS")
        .unwrap_or("6".into())
        .parse::<usize>()
        .unwrap();
    let live = Live::default();
    let black = [solid(1280, 720, false), solid(640, 480, false)];
    let white = [solid(1280, 720, true), solid(640, 480, true)];
    *live.screen.lock().unwrap() = Some(black[0].clone());
    *live.camera.lock().unwrap() = Some(black[1].clone());
    let hw = std::env::var_os("ONETAKE_CPU").is_none() && record::hardware(1280, 720);
    let root = output().join(format!("sync-{seconds}-{hw}"));
    let time = record::Timeline::new();
    let take = thread::scope(|s| {
        let job = s.spawn(|| record::run(&root, &live, &time, true, true, hw));
        for i in 0..seconds * 100 {
            if job.is_finished() {
                break;
            }
            let due = Duration::from_millis(i as u64 * 10);
            thread::sleep(due.saturating_sub(time.start.elapsed()));
            let on = (40..60).contains(&(i % 100));
            let frames = if on { &white } else { &black };
            for (slot, source) in [&live.screen, &live.camera].iter().zip(frames) {
                let mut f = source.clone();
                f.at = Instant::now();
                *slot.lock().unwrap() = Some(f);
            }
            if let Some(tx) = live.audio.lock().unwrap().as_ref() {
                let mono = (0..480)
                    .map(|k| {
                        if on {
                            (k as f32 * std::f32::consts::TAU / 48.).sin() * 0.5
                        } else {
                            0.
                        }
                    })
                    .collect();
                tx.send(Packet {
                    captured: time.start + due,
                    rate: 48000,
                    mono,
                })
                .unwrap()
            }
        }
        time.stop();
        job.join().unwrap().unwrap()
    });
    let dir = root.join("media").join(take.id);
    println!("Recorded {}", dir.display());
    let wav = hound::WavReader::open(dir.join("microphone.wav")).unwrap();
    assert_eq!(wav.duration() as u64, ((take.duration * 48 + 500) / 1000));
    assert!(take.duration.abs_diff(seconds as u64 * 1_000_000) < 100000);
}
#[test]
#[ignore = "Requires an interactive Windows desktop and FFmpeg"]
fn capture_test_window() {
    use windows::{Win32::UI::WindowsAndMessaging::*, core::w};
    unsafe {
        let h = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN | WINDOW_STYLE(6),
            80,
            80,
            1920,
            1080,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        use windows::Win32::{Foundation::RECT, Graphics::Gdi::*};
        let target = screen::Target {
            name: "Test".into(),
            handle: h.0 as isize,
            pid: Some(std::process::id()),
        };
        let live = Arc::new(Live::default());
        live.spawn(move |l| screen::run(target, &l));
        live.spawn(move |l| {
            let mut cmd = ffmpeg();
            cmd.args([
                "-nostdin",
                "-re",
                "-f",
                "lavfi",
                "-i",
                "color=c=teal:size=1280x720:rate=15",
            ]);
            inputs::camera_pipe(cmd, &l)
        });
        let start = Instant::now();
        let pump = || {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            thread::sleep(Duration::from_millis(10));
        };
        while (live.screen.lock().unwrap().is_none() || live.camera.lock().unwrap().is_none())
            && start.elapsed() < Duration::from_secs(5)
        {
            pump()
        }
        assert!(
            live.screen.lock().unwrap().is_some(),
            "{:?}",
            live.error.lock().unwrap()
        );
        assert!(
            live.camera.lock().unwrap().is_some(),
            "Synthetic camera unavailable"
        );
        let hw = std::env::var_os("ONETAKE_CPU").is_none() && record::hardware(1920, 1080);
        let time = record::Timeline::new();
        let root = output().join("window-probe");
        let mut num = 1;
        while root.join(format!("Project-{num}")).exists() {
            num += 1
        }
        let mut doc = Document::create(
            &root,
            &format!("Project-{num}"),
            onetake_core::Preset::Standard,
        )
        .unwrap();
        let root = doc.path().parent().unwrap().to_path_buf();
        thread::scope(|s| {
            let job = s.spawn(|| record::run(&root, &live, &time, true, true, hw));
            let mut resized = false;
            let mut packets = 0;
            while time.start.elapsed() < Duration::from_secs(5) {
                let elapsed = time.start.elapsed().as_millis() as i32;
                while packets * 10 < elapsed {
                    if let Some(tx) = live.audio.lock().unwrap().as_ref() {
                        let mono = (0..441)
                            .map(|k| (std::f32::consts::TAU * k as f32 / 44.1).sin() * 0.1)
                            .collect();
                        tx.send(Packet {
                            captured: time.start + Duration::from_millis(packets as u64 * 10),
                            rate: 44100,
                            mono,
                        })
                        .unwrap();
                    }
                    packets += 1;
                }
                let dc = GetDC(Some(h));
                let x = elapsed / 4 % 520;
                FillRect(
                    dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: 1920,
                        bottom: 1080,
                    },
                    HBRUSH(GetStockObject(WHITE_BRUSH).0),
                );
                FillRect(
                    dc,
                    &RECT {
                        left: x,
                        top: 100,
                        right: x + 100,
                        bottom: 200,
                    },
                    HBRUSH(GetStockObject(BLACK_BRUSH).0),
                );
                ReleaseDC(Some(h), dc);
                if elapsed > 2400 && !resized {
                    resized = true;
                    MoveWindow(h, 80, 80, 640, 400, true).unwrap();
                }
                pump();
            }
            time.stop();
            let take = job.join().unwrap().unwrap();
            doc.add_take(&take.id, take.duration, take.camera, take.mic)
                .unwrap();
            assert_eq!(Document::open(doc.path()).unwrap().takes().count(), 1);
            println!(
                "{} {:.3}s hardware={hw}",
                take.id,
                take.duration as f64 / 1e6
            );
        });
        live.stop.store(true, Ordering::Relaxed);
        DestroyWindow(h).unwrap();
    }
}

fn fixture() -> Recorder {
    let live = Arc::new(Live::default());
    *live.screen.lock().unwrap() = Some(solid(320, 180, false));
    *live.camera.lock().unwrap() = Some(solid(640, 480, true));
    live.level.store(42, Ordering::Relaxed);
    *live.hardware.lock().unwrap() = Some(false);
    let mut r = Recorder::default();
    r.cam = 1;
    r.mic = 1;
    r.live = Some(live);
    r
}
fn tone(r: &Recorder, ms: usize) {
    let live = r.live.as_ref().unwrap();
    let start = Instant::now();
    for i in 0..ms / 10 {
        let at = start + Duration::from_millis(i as u64 * 10);
        thread::sleep(at.saturating_duration_since(Instant::now()));
        if let Some(tx) = live.audio.lock().unwrap().as_ref() {
            tx.send(Packet {
                captured: at,
                rate: 48000,
                mono: (0..480)
                    .map(|k| (std::f32::consts::TAU * k as f32 / 48.).sin() * 0.1)
                    .collect(),
            })
            .unwrap();
        }
    }
}
fn settle(r: &mut Recorder, doc: &mut Document) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while r.busy() {
        r.poll(doc, &mut false);
        assert!(Instant::now() < deadline, "{}", r.status);
        thread::sleep(Duration::from_millis(10));
    }
}
fn test_doc(label: &str) -> Document {
    let name = format!(
        "{}-{}",
        label,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    );
    let doc = Document::create(&output(), &name, onetake_core::Preset::Standard).unwrap();
    println!("{}", doc.path().display());
    doc
}
#[test]
#[ignore = "Uses packaged FFmpeg"]
fn twenty_pauses() {
    let mut doc = test_doc("pauses");
    let mut r = fixture();
    for i in 0..21 {
        r.shortcut(
            &doc,
            if i == 0 {
                Action::Record
            } else {
                Action::Pause
            },
            Instant::now(),
        );
        assert!(r.busy(), "{}", r.status);
        assert_eq!(r.bar().unwrap().mode, "REC");
        r.shortcut(&doc, Action::Scroll, Instant::now());
        assert_eq!(r.bar().unwrap().mode, "REC");
        tone(&r, 200);
        r.shortcut(&doc, Action::Mark, Instant::now());
        assert_eq!(r.bar().unwrap().marks, i + 1);
        tone(&r, 220);
        assert!(recovery::pending(&doc).is_empty());
        r.shortcut(
            &doc,
            if i == 20 {
                Action::Record
            } else {
                Action::Pause
            },
            Instant::now(),
        );
        settle(&mut r, &mut doc);
        assert_eq!(doc.takes().count(), i + 1, "{}", r.status);
        assert_eq!(r.paused, i != 20);
        if r.paused {
            assert_eq!(r.bar().unwrap().mode, "Paused");
        }
        r.shortcut(&doc, Action::Mark, Instant::now());
        thread::sleep(Duration::from_millis(70));
    }
    let doc = Document::open(doc.path()).unwrap();
    assert_eq!(doc.markers().count(), 21);
    for ((id, d), (source, t)) in doc.takes().zip(doc.markers()) {
        assert_eq!(id, source);
        assert!(t > 0 && t < d);
        let wav = hound::WavReader::open(
            doc.path()
                .parent()
                .unwrap()
                .join("media")
                .join(id)
                .join("microphone.wav"),
        )
        .unwrap();
        assert_eq!(wav.duration() as u64, (d * 48 + 500) / 1000);
    }
    assert_eq!(doc.takes().map(|(_, d)| d).sum::<u64>(), r.elapsed);
}
#[test]
#[ignore = "Uses packaged FFmpeg"]
fn device_loss() {
    let mut doc = test_doc("loss");
    let mut r = fixture();
    r.shortcut(&doc, Action::Record, Instant::now());
    tone(&r, 450);
    let live = r.live.as_ref().unwrap();
    live.lose_mic();
    let size = live.camera.lock().unwrap().as_ref().unwrap().data.len();
    live.lose_camera();
    let black = live.camera.lock().unwrap().clone().unwrap();
    assert_eq!(size, black.data.len());
    assert_eq!(black.pixel(0, 0), Color32::BLACK);
    thread::sleep(Duration::from_millis(500));
    assert!(!live.closed());
    r.shortcut(&doc, Action::Record, Instant::now());
    settle(&mut r, &mut doc);
    let dir = doc.path().parent().unwrap().join("media/take-001");
    let mut wav = hound::WavReader::open(dir.join("microphone.wav")).unwrap();
    let pcm = wav.samples::<i16>().collect::<Result<Vec<_>, _>>().unwrap();
    assert!(pcm[..15000].iter().any(|&v| v != 0));
    assert!(pcm[30000..].iter().all(|&v| v == 0));
    let duration = doc.takes().next().unwrap().1;
    assert!(duration >= 900000);
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_packets",
            "-show_entries",
            "stream=nb_read_packets",
            "-of",
            "csv=p=0",
        ])
        .arg(dir.join("camera.mkv"))
        .output()
        .unwrap();
    let frames = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u64>()
        .unwrap();
    assert_eq!(frames, (duration * 15 + 500000) / 1000000);
}
#[test]
#[ignore = "Only invoked by the recovery test"]
fn interrupted_writer() {
    let Some(path) = std::env::var_os("ONETAKE_TEST_PROJECT") else {
        return;
    };
    let doc = Document::open(std::path::Path::new(&path)).unwrap();
    let mut r = fixture();
    r.shortcut(&doc, Action::Record, Instant::now());
    tone(&r, 500);
    r.shortcut(&doc, Action::Mark, Instant::now());
    tone(&r, 2700);
    // Exit only this dedicated fixture process, without running destructors.
    std::process::exit(42);
}
#[test]
#[ignore = "Simulates an abrupt exit of a synthetic recorder"]
fn recover_crash() {
    let mut doc = test_doc("crash");
    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "capture::tests::interrupted_writer"])
        .env("ONETAKE_TEST_PROJECT", doc.path())
        .status()
        .unwrap();
    assert_eq!(result.code(), Some(42));
    thread::sleep(Duration::from_millis(700));
    let ids = recovery::pending(&doc);
    assert_eq!(ids, ["take-001"]);
    let media = doc.path().parent().unwrap().join("media");
    let screen = media.join("take-001/screen.mkv");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&screen)
        .unwrap();
    let len = file.metadata().unwrap().len() - 120;
    file.set_len(len).unwrap();
    drop(file);
    let copy = recovery::restore(&media, &ids[0]).unwrap();
    assert!(copy.take.duration > 1000000 && copy.take.camera && copy.take.mic);
    recovery::attach(&mut doc, &ids[0], copy).unwrap();
    assert_eq!(doc.markers().count(), 1);
    assert!(recovery::pending(&doc).is_empty());
    assert_eq!(std::fs::metadata(screen).unwrap().len(), len);
}
#[test]
fn disk_reserve() {
    assert!(recovery::check(recovery::RESERVE - 1).is_err());
    assert!(recovery::check(recovery::RESERVE).is_ok());
}

#[test]
#[ignore = "Uses packaged FFmpeg"]
fn low_disk_stop() {
    let mut doc = test_doc("reserve");
    let mut r = fixture();
    *r.live.as_ref().unwrap().simulated_free.lock().unwrap() = Some(recovery::RESERVE - 1);
    r.shortcut(&doc, Action::Record, Instant::now());
    tone(&r, 750);
    settle(&mut r, &mut doc);
    assert!(r.status.contains("256 MiB"), "{}", r.status);
    assert_eq!(doc.takes().count(), 1);
    assert!(r.live.is_none());
}

#[test]
fn reuse_only_after_last_reader() {
    let mut pool = Buffers::default();
    let f = solid(12, 12, true);
    let held = f.data.clone();
    let ptr = held.as_ptr();
    pool.retire(Some(f));
    assert_eq!(pool.take().capacity(), 0);
    drop(held);
    let reused = pool.take();
    assert_eq!(reused.as_ptr(), ptr);
    for _ in 0..10 {
        pool.retire(Some(solid(12, 12, false)));
    }
    assert_eq!(pool.0.len(), 2);
}

// Feed only synthetic media through the same recorder actions used by the UI.
pub(crate) fn release_fixture() -> Document {
    let mut doc = test_doc("Release");
    let mut r = fixture();
    let still = |name: &str, at: &str, w, h| {
        let result = ffmpeg()
            .args(["-ss", at, "-i"])
            .arg(output().join(name))
            .args([
                "-frames:v",
                "1",
                "-pix_fmt",
                "bgra",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout.len(), w * h * 4);
        Frame {
            nv12: false,
            w,
            h,
            data: Arc::new(result.stdout),
            at: Instant::now(),
        }
    };
    let live = r.live.as_ref().unwrap().clone();
    *live.camera.lock().unwrap() = Some(still("blur-camera.mkv", "0", 640, 480));
    let mut wav = hound::WavReader::open(output().join("voice-fixture/microphone.wav")).unwrap();
    assert_eq!(wav.spec().sample_rate, 48000);
    let mut samples = wav.samples::<i16>();
    for (i, pos) in ["4.6", "0.6", "2.6"].into_iter().enumerate() {
        *live.screen.lock().unwrap() = Some(still(
            "OneTake timeline tour/media/take-001/screen.mkv",
            pos,
            960,
            540,
        ));
        r.shortcut(
            &doc,
            if i == 0 {
                Action::Record
            } else {
                Action::Pause
            },
            Instant::now(),
        );
        assert!(r.busy(), "{}", r.status);
        let start = Instant::now();
        for n in 0..300 {
            let at = start + Duration::from_millis(n * 10);
            thread::sleep(at.saturating_duration_since(Instant::now()));
            if n == 150 {
                r.shortcut(&doc, Action::Mark, Instant::now());
            }
            let mono = (0..480)
                .map(|_| samples.next().unwrap().unwrap() as f32 / 32768.)
                .collect();
            let Some(tx) = live.audio.lock().unwrap().clone() else {
                continue;
            };
            tx.send(Packet {
                captured: at,
                rate: 48000,
                mono,
            })
            .unwrap();
        }
        r.shortcut(
            &doc,
            if i == 2 {
                Action::Record
            } else {
                Action::Pause
            },
            Instant::now(),
        );
        settle(&mut r, &mut doc);
        assert_eq!(r.can_edit(), i == 2, "{}", r.status);
    }
    r.leave();
    assert!(r.live.is_none());
    Document::open(doc.path()).unwrap()
}
