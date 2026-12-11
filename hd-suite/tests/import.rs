//! Input files of other kinds, and saving as .dts. Skipped when FFmpeg isn't installed.
use std::path::{Path, PathBuf};
use std::process::Command;
use suite::audio::{AudioInfo, PcmReader};
use suite::container::Stream;
use suite::encode::{run, verify, Control, Request};
use suite::formats::{self as f, Selection};
use suite::settings::*;
use suite::{external, import};

fn dir(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("hdsuite_imp_{n}_{}", std::process::id())); std::fs::create_dir_all(&d).unwrap(); d }
/// A file with a different tone in every channel (200, 300, 400 ... Hz).
fn sample(p: &Path, fs: u32, layout: &str, n: usize, extra: &[&str]) {
    let e: Vec<String> = (0..n).map(|i| format!("0.3*sin(2*PI*{}*t)", 200 + 100 * i)).collect();
    let ok = Command::new("ffmpeg").args(["-y", "-v", "error", "-f", "lavfi", "-i", &format!("aevalsrc='{}':s={fs}:d=2:c={layout}", e.join("|"))]).args(extra).arg(p).status().unwrap().success();
    assert!(ok, "{}", p.display());
}
/// How strong a tone is.
fn tone(i: &AudioInfo, hz: f64) -> f64 {
    let x = PcmReader::open(i).unwrap().read(0, i.fs as i64 / 2, i.fs as usize / 2).unwrap();
    let (mut a, mut b) = (0.0, 0.0);
    for (k, v) in x.iter().enumerate() { let t = k as f64 * hz * std::f64::consts::TAU / i.fs as f64; a += *v as f64 * t.cos(); b += *v as f64 * t.sin(); }
    (a * a + b * b).sqrt() * 2.0 / x.len() as f64 / 8_388_607.0
}
#[test]
fn other_formats_become_usable() {
    if !external::ffmpeg() { return; }
    let d = dir("fmt");
    let cases: [(&str, u32, &str, usize, &[&str]); 9] = [("a.flac", 44100, "stereo", 2, &[]), ("a.mp3", 44100, "stereo", 2, &[]), ("a.m4a", 48000, "5.1", 6, &["-c:a", "aac", "-b:a", "400k"]),
        ("f32.wav", 96000, "stereo", 2, &["-c:a", "pcm_f32le"]), ("six.wav", 48000, "5.1", 6, &["-c:a", "pcm_s24le"]), ("a.mkv", 48000, "5.1", 6, &["-c:a", "ac3", "-b:a", "640k"]),
        ("u8.wav", 22050, "mono", 1, &["-c:a", "pcm_u8"]), ("eight.flac", 48000, "7.1", 8, &[]), ("a.opus", 48000, "stereo", 2, &["-b:a", "160k"])];
    for (name, fs, layout, n, extra) in cases {
        let p = d.join(name);
        sample(&p, fs, layout, n, extra);
        let v = import::import(&p, 48000, false).unwrap();
        assert_eq!(v.len(), n, "{name}");
        for (k, (ch, i)) in v.iter().enumerate() {
            assert_eq!((i.fs, i.bits, i.channels), (48000, 24, 1));
            assert!((i.frames as i64 - 96000).abs() < 5000, "{name} {ch}: {}", i.frames);
            if *ch != "LFE" { let t = tone(i, 200.0 + 100.0 * k as f64); assert!((t - 0.3).abs() < 0.04, "{name} {ch}: {t}"); }
        }
    }
    assert_eq!(import::import(&d.join("a.flac"), 48000, true).unwrap().len(), 1);
    std::fs::write(d.join("bad.mp3"), b"nothing here").unwrap();
    assert!(import::import(&d.join("bad.mp3"), 48000, false).is_err());
    let _ = std::fs::remove_dir_all(&d);
}
#[test]
fn channels_find_their_rows() {
    let wide = f::layout(31).ch;
    assert_eq!(import::row_for(wide, "Ls"), Some(4)); // Lss takes a 5.1 file's Ls
    assert_eq!(import::row_for(f::layout(28).ch, "Lss"), Some(4));
    assert_eq!(import::row_for(f::layout(7).ch, "C"), None);
    assert_eq!(import::row_for(&["L", "C", "R", "S"], "Cs"), Some(3));
}
#[test]
fn rates_convert_and_channels_fill() {
    if !external::ffmpeg() { return; }
    let d = dir("fill");
    let p = d.join("s.flac");
    sample(&p, 44100, "stereo", 2, &[]);
    for fs in [48000, 96000, 192000, 44100] {
        let i = import::convert(&p, 1, fs, Some((44100, 44100))).unwrap();
        assert_eq!((i.fs, i.bits, i.origin), (fs, 24, Some(fs as u64)));
        assert!((tone(&i, 300.0) - 0.3).abs() < 0.01 && tone(&i, 200.0) < 0.01);
    }
    let have = [("L", p.clone(), 0), ("R", p.clone(), 1)];
    for l in [19u8, 31, 30, 29, 28, 27, 26, 25, 23] {
        let v = import::fill(f::layout(l).ch, &have, 48000).unwrap();
        assert_eq!(v.len(), f::layout(l).ch.len() - 2);
        for (n, i) in v { assert!(i.fs == 48000 && (n == "LFE" || tone(&i, 200.0) + tone(&i, 300.0) > 0.02), "{l} {n}"); }
    }
    // The center holds both sides; the left surround leans left.
    let v = import::fill(&["L", "R", "C", "Ls", "Rs"], &have, 48000).unwrap();
    assert!((tone(&v[0].1, 200.0) - 0.15).abs() < 0.02 && (tone(&v[0].1, 300.0) - 0.15).abs() < 0.02);
    assert!(tone(&v[1].1, 200.0) > tone(&v[1].1, 300.0) && tone(&v[2].1, 300.0) > tone(&v[2].1, 200.0));
    assert_eq!(import::fill(f::layout(19).ch, &[("C", p.clone(), 0)], 48000).unwrap().len(), 5);
    let _ = std::fs::remove_dir_all(&d);
}
#[test]
fn saves_as_dts() {
    if !external::ffmpeg() { return; }
    let d = dir("dts");
    let p = d.join("x.flac");
    sample(&p, 44100, "5.1", 6, &[]);
    for (dest, t, fs, want) in [(f::BD, f::MA, 48000, "DTS-HD MA"), (f::BD, f::MA, 96000, "DTS-HD MA"), (f::DVD, f::DS, 48000, "DTS")] {
        let mut s = EncoderSettings { folder: d.display().to_string(), name: format!("o{t}_{fs}"), raw_dts: true, downmix: Downmix::for_layout(19), ..Default::default() };
        s.sel = Selection { dest, stype: t, fs, layout: 19, kbps: 0 };
        s.sel.normalize(false, true);
        let mut inputs = Inputs::default();
        inputs.resize(6);
        for (n, i) in import::import(&p, fs, false).unwrap() { let row = import::row_for(&s.channels(), n).unwrap(); inputs.load(&s.channels(), row, i).unwrap(); }
        let r = Request { settings: s, inputs, prefs: Prefs { drive_check: false, auto_pbr: true, ..Prefs::default() } };
        assert_eq!(validate(&r.settings, &r.inputs, &r.prefs), vec![]);
        run(&r, &Control::default()).unwrap();
        let out = r.settings.output();
        assert_eq!(out.extension().unwrap(), "dts");
        let info = external::ffprobe(&out).unwrap();
        assert!(info.label().starts_with(want) && info.channels == 6 && info.fs == fs, "{info:?}");
        assert!(external::ffmpeg_verify(&out).is_ok());
        let (text, ok) = verify(&out, &Control::default());
        assert!(ok, "{text}");
        assert_eq!(suite::player::Track::open(&out).unwrap().names.len(), 6);
        // A .dtshd stream can be saved as .dts later.
        let mut r = r;
        r.settings.raw_dts = false;
        if dest == f::BD {
            run(&r, &Control::default()).unwrap();
            let again = d.join("again.dts");
            Stream::open(&r.settings.output()).unwrap().save_dts(&again).unwrap();
            assert!(std::fs::read(&again).unwrap() == std::fs::read(&out).unwrap());
        }
        // The stand-in engine's streams aren't DTS.
        r.settings.raw_dts = true;
        r.prefs.real_dts = false;
        assert!(validate(&r.settings, &r.inputs, &r.prefs).iter().any(|i| i.text.contains("real DTS")));
    }
    let _ = std::fs::remove_dir_all(&d);
}
