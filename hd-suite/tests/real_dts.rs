//! Checks real DTS and Dolby output with an independent decoder (FFmpeg). Skipped when FFmpeg isn't installed.
use std::path::Path;
use std::process::Command;
use suite::{external, xll};

pub fn ffmpeg_pcm(p: &Path, n: usize) -> Vec<Vec<i32>> {
    let o = Command::new("ffmpeg").args(["-v", "warning", "-f", "dts", "-i"]).arg(p).args(["-f", "s32le", "-"]).output().unwrap();
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && e.trim().is_empty(), "FFmpeg: {e}");
    let mut out = vec![vec![]; n];
    for (i, v) in o.stdout.chunks_exact(4).enumerate() { out[i % n].push(i32::from_le_bytes(v.try_into().unwrap()) >> 8); }
    out
}
fn noise(n: usize, seed: u32, bits: u32) -> Vec<i32> {
    let mut x = seed;
    (0..n).map(|i| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); let r = (x as i32) >> 12; (((i as f64 * 0.02 * seed as f64).sin() * 6e6) as i32 + r) >> (24 - bits) << (24 - bits) }).collect()
}
#[test]
fn lossless_frames_decode_in_ffmpeg() {
    if !external::ffmpeg() { return; }
    let all: [(&[&str], u32, u16); 6] = [(&["L", "R"], 48000, 24), (&["L", "R"], 96000, 24), (&["C"], 48000, 16), (&["L", "R", "C", "LFE", "Ls", "Rs"], 48000, 16),
        (&["L", "R", "C", "LFE", "Lss", "Rss", "Lsr", "Rsr"], 48000, 24), (&["L", "R", "C", "LFE", "Ls", "Rs"], 96000, 24)];
    for (k, (names, fs, bits)) in all.into_iter().enumerate() {
        let spf = 512 * (fs / 48000) as usize;
        let total = spf * 40;
        let pcm: Vec<Vec<i32>> = (0..names.len()).map(|c| noise(total, 3 + c as u32, bits as u32)).collect();
        let mut file = vec![];
        for i in 0..40 {
            let x: Vec<Vec<i32>> = pcm.iter().map(|c| c[i * spf..(i + 1) * spf].to_vec()).collect();
            let f = xll::substream(&xll::pack(names, &x, fs, bits), names, fs, bits, -31, false);
            assert!(xll::unpack(&f, names).unwrap() == x);
            file.extend(f);
        }
        let p = std::env::temp_dir().join(format!("hdsuite_xll_{}_{k}.dts", std::process::id()));
        std::fs::write(&p, file).unwrap();
        let got = ffmpeg_pcm(&p, names.len());
        let _ = std::fs::remove_file(&p);
        assert_eq!(got[0].len(), total, "case {k}");
        // FFmpeg may order the surrounds its own way, so match by content.
        for (c, want) in pcm.iter().enumerate() { assert!(got.iter().any(|g| g == want), "case {k}: {} differs", names[c]); }
    }
}

use suite::audio::{write_wav, AudioInfo};
use suite::container::Stream;
use suite::encode::{self, Control, Request};
use suite::formats::{self as f, Selection};
use suite::settings::*;
use suite::streamtools as st;

fn folder(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("hdsuite_real_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
/// A request with two seconds of noise per channel, and that audio.
fn request(d: &Path, dest: u8, stype: u8, fs: u32, layout: u8, bits: u16, name: &str) -> (Request, Vec<Vec<i32>>) {
    let mut s = EncoderSettings { folder: d.display().to_string(), name: name.into(), start: "01:00:00:00".into(), downmix: Downmix::for_layout(layout), ..Default::default() };
    s.sel = Selection { dest, stype, fs, layout, kbps: 0 };
    s.sel.normalize(false, true);
    s.premixed = f::is_matrix(layout);
    let ch = s.channels();
    let (mut inputs, mut pcm) = (Inputs::default(), vec![]);
    for (i, c) in ch.iter().enumerate() {
        let p = d.join(format!("{name}_in_{c}.wav"));
        let x: Vec<i32> = noise(fs as usize * 2 + 77, 3 + i as u32, bits as u32).iter().map(|v| v / 2 >> (24 - bits) << (24 - bits)).collect();
        write_wav(&p, fs, bits, &[x.clone()], None).unwrap();
        inputs.load(&ch, i, AudioInfo::open(&p).unwrap()).unwrap();
        pcm.push(x);
    }
    (Request { settings: s, inputs, prefs: Prefs { auto_verify: true, drive_check: false, ..Prefs::default() } }, pcm)
}
/// The frames alone, as any DTS player would get them.
fn bare(s: &Stream, to: &Path) {
    let mut rd = s.reader().unwrap();
    std::fs::write(to, (0..s.frames.len()).flat_map(|i| rd.frame(i).unwrap()).collect::<Vec<u8>>()).unwrap();
}
#[test]
fn master_audio_is_real_and_lossless() {
    if !external::ffmpeg() { return; }
    let d = folder("ma");
    for (fs, layout, bits) in [(48000, 31, 24), (48000, 30, 24), (48000, 28, 16), (48000, 25, 24), (48000, 19, 24), (48000, 23, 24), (48000, 7, 16), (48000, 13, 24), (96000, 19, 24)] {
        let name = format!("ma{fs}_{layout}");
        let (r, want) = request(&d, f::BD, f::MA, fs, layout, bits, &name);
        encode::run(&r, &Control::default()).unwrap();
        let s = Stream::open(&r.settings.output()).unwrap();
        assert_eq!(s.meta.engine, "dts");
        let (text, ok) = encode::verify(&s.path, &Control::default());
        assert!(ok, "{text}");
        let p = d.join("x.dts");
        bare(&s, &p);
        let info = external::ffprobe(&p).unwrap();
        assert!(info.label().contains("DTS-HD MA"), "{info:?}");
        let got = ffmpeg_pcm(&p, want.len());
        for (c, w) in want.iter().enumerate() {
            let w: Vec<i32> = w.clone();
            assert!(got.iter().any(|g| g[..w.len()] == w[..]), "{name}: channel {c} differs");
        }
        // The core on its own lines up with the audio.
        if fs == 48000 && layout == 19 {
            let o = Command::new("ffmpeg").args(["-v", "error", "-core_only", "1", "-i"]).arg(&p).args(["-f", "f32le", "-"]).output().unwrap();
            let core: Vec<f64> = o.stdout.chunks_exact(4).step_by(6).map(|b| f32::from_le_bytes(b.try_into().unwrap()) as f64).collect();
            let dot = |k: usize| (20000..30000).map(|i| want[0][i] as f64 * core[i + k - 600]).sum::<f64>();
            assert_eq!((0..1200).max_by(|a, b| dot(*a).total_cmp(&dot(*b))).unwrap(), 600);
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}
#[test]
fn editing_real_streams_keeps_them_lossless() {
    if !external::ffmpeg() { return; }
    let d = folder("edit");
    let (r, want) = request(&d, f::BD, f::MA, 48000, 31, 24, "src");
    encode::run(&r, &Control::default()).unwrap();
    let s = Stream::open(&r.settings.output()).unwrap();
    let (a, b, j, q) = (d.join("a.dtshd"), d.join("b.dtshd"), d.join("j.dtshd"), d.join("q.dtshd"));
    st::split(&s, s.meta.start + 48000, &a, &b).unwrap();
    let (x, y) = (Stream::open(&a).unwrap(), Stream::open(&b).unwrap());
    st::append(&[(x.clone(), x.meta.start, x.meta.end()), (y.clone(), y.meta.start, y.meta.end())], &j).unwrap();
    let p = d.join("x.dts");
    bare(&Stream::open(&j).unwrap(), &p);
    let got = ffmpeg_pcm(&p, 8);
    for w in &want { assert!(got.iter().any(|g| g[..w.len()] == w[..])); }
    st::add_silence(&s, "00:00:01:00", "00:00:00:00", None, &q).unwrap();
    let z = Stream::open(&q).unwrap();
    assert!(encode::verify(&q, &Control::default()).1);
    bare(&z, &p);
    let got = ffmpeg_pcm(&p, 8);
    let hidden = z.meta.lead as usize + (z.meta.samples - s.meta.samples) as usize;
    for w in &want { assert!(got.iter().any(|g| g[..hidden].iter().all(|v| *v == 0) && g[hidden..hidden + w.len()] == w[..])); }
    // Damage is noticed, even in the audio itself.
    let mut bytes = std::fs::read(&s.path).unwrap();
    let (o, n) = s.frames[30];
    bytes[o as usize + n as usize - 40] ^= 4;
    std::fs::write(&q, bytes).unwrap();
    assert!(encode::verify(&q, &Control::default()).0.contains("frame 30"));
    // Playing it needs no FFmpeg.
    let mut t = suite::player::Track::open(&s.path).unwrap();
    let (_, x) = suite::player::monitored(&mut t, &Default::default(), 5000, 100);
    assert!((0..100).all(|i| x[4][i] as i32 == want[4][5000 + i]));
    let _ = std::fs::remove_dir_all(&d);
}
#[test]
fn surround_streams_are_real() {
    if !external::ffmpeg() { return; }
    let d = folder("ds");
    for (dest, t, fs, layout) in [(f::DVD, f::DS, 48000, 19), (f::DVD, f::ES, 48000, 21), (f::CD, f::DS, 44100, 7), (f::CD, f::DS, 44100, 19)] {
        let (r, _) = request(&d, dest, t, fs, layout, 16, &format!("ds{dest}_{t}_{layout}"));
        encode::run(&r, &Control::default()).unwrap();
        let out = r.settings.output();
        assert!(encode::verify(&out, &Control::default()).1);
        let p = external::ffprobe(&out).unwrap();
        assert!(p.codec == "dts" && p.channels == f::coded_channels(layout).len() && p.fs == fs, "{p:?}");
        assert!(external::ffmpeg_verify(&out).is_ok());
        assert_eq!(suite::player::Track::open(&out).unwrap().names.len(), p.channels);
    }
    let _ = std::fs::remove_dir_all(&d);
}
#[test]
fn dolby_files_open_and_verify() {
    if !external::ffmpeg() { return; }
    let d = folder("dolby");
    for (ext, args) in [("eac3", vec!["-c:a", "eac3", "-b:a", "640k"]), ("thd", vec!["-c:a", "truehd", "-strict", "-2"]), ("mka", vec!["-c:a", "ac3"])] {
        let p = d.join(format!("x.{ext}"));
        assert!(Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "sine=duration=1:sample_rate=48000", "-af", "pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0"]).args(args).arg(&p).status().unwrap().success());
        let t = suite::player::Track::open(&p).unwrap();
        assert_eq!(t.names.len(), 6);
        assert!(t.kind.contains("Dolby"), "{}", t.kind);
        assert!(encode::verify(&p, &Control::default()).1);
    }
    std::fs::write(d.join("bad.eac3"), b"nothing").unwrap();
    assert!(!encode::verify(&d.join("bad.eac3"), &Control::default()).1);
    let _ = std::fs::remove_dir_all(&d);
}
#[test]
fn atmos_masters_and_files() {
    let d = folder("atmos");
    let (r, want) = request(&d, f::BD, f::MA, 48000, 30, 24, "at");
    let m = d.join("at.atmos");
    suite::atmos::save_master(&r, &m, &Control::default()).unwrap();
    let caf = std::fs::read(d.join("at.atmos.audio")).unwrap();
    let data = caf.windows(4).position(|w| w == b"data").unwrap() + 16;
    assert_eq!(caf.len() - data, want[0].len() * 8 * 3);
    // The bed (LFE) comes first, then the objects.
    let at = |i: usize, c: usize| { let o = data + (i * 8 + c) * 3; i32::from_be_bytes([caf[o], caf[o + 1], caf[o + 2], 0]) >> 8 };
    assert!((0..500).all(|i| at(i, 0) == want[3][i] && at(i, 1) == want[0][i] && at(i, 7) == want[7][i]));
    let (mut bad, _) = request(&d, f::BD, f::MA, 96000, 19, 24, "hi");
    assert!(suite::atmos::problem(&bad).is_some());
    bad.settings.sel.fs = 48000;
    assert!(suite::atmos::problem(&bad).is_some()); // the files are still 96 kHz
    if external::ffmpeg() {
        let o = d.join("at.eac3");
        assert!(suite::atmos::encode(&r, &o, 768, &Control::default()).unwrap().contains("Atmos"));
        assert!(external::ffprobe(&o).unwrap().atmos());
        assert!(encode::verify(&o, &Control::default()).1);
        assert!(suite::player::Track::open(&o).unwrap().info.contains("Dolby Atmos=yes"));
        // Every frame is whole, keeps the bit rate, and holds all seven objects where their speakers stand.
        let file = std::fs::read(&o).unwrap();
        assert_eq!(file.len() % 3072, 0);
        for (i, f) in file.chunks(3072).enumerate() {
            let x = suite::joc::read(f).unwrap();
            assert_eq!((x.complexity, x.places.len(), x.matrices.len(), x.seq), (8, 7, 7, i as u32));
            for (a, b) in x.places.iter().zip([[-1.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [-1.0, -0.5, 0.0], [1.0, -0.5, 0.0], [-1.0, 1.0, 1.0], [1.0, 1.0, 1.0]]) {
                assert!(a.iter().zip(&b).all(|(a, b): (&f32, &f32)| (a - b).abs() < 0.02), "{a:?} {b:?}");
            }
        }
        // FFmpeg checks every checksum.
        let x = std::process::Command::new("ffmpeg").args(["-v", "error", "-xerror", "-err_detect", "crccheck+bitstream+explode", "-i"]).arg(&o).args(["-f", "null", "-"]).output().unwrap();
        assert!(x.status.success() && x.stderr.is_empty(), "{}", String::from_utf8_lossy(&x.stderr));
        for kbps in [384, 448, 576, 640, 1024] { assert!(suite::atmos::encode(&r, &o, kbps, &Control::default()).is_ok(), "{kbps}"); }
        // And through the queue, next to an ordinary encode of the same name.
        use suite::queue::*;
        let mut q = Queue::default();
        let mut r = r;
        r.settings.name = "both".into();
        q.add(r.clone(), Kind::Encode, false).unwrap();
        q.add(r.clone(), Kind::Atmos(640), false).unwrap();
        assert!(q.add(r, Kind::Atmos(768), false).is_err());
        for _ in 0..1000 { q.pump(2, || {}); if !q.busy() { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
        for j in q.snapshot() { assert_eq!(j.state, State::Passed, "{}", j.log); }
        for f in ["both.dtshd", "both.eac3", "both_log.txt", "both_atmos_log.txt"] { assert!(d.join(f).exists(), "{f}"); }
    }
    let _ = std::fs::remove_dir_all(&d);
}
