use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use suite::audio::{write_wav, AudioInfo, PcmReader};
use suite::codec::{FrameCodec, FrameInfo, ReferenceCodec};
use suite::container::Stream;
use suite::encode::{self, Control, Request};
use suite::formats::{self as f, Selection};
use suite::queue::{Kind, Queue, State};
use suite::settings::*;
use suite::streamtools as st;
use suite::timecode::{self as tc, FrameRate, ALL_RATES};
use suite::{autoimport, folder, pbr};

/// A fresh folder, removed when the test ends.
struct Dir(PathBuf);
impl Dir {
    fn new() -> Dir {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("hdsuite_test_{}_{}", std::process::id(), N.fetch_add(1, Relaxed)));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn at(&self, n: &str) -> PathBuf { self.0.join(n) }
}
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn tone(fs: u32, secs: f64, hz: f64, level: f64, bits: u16) -> Vec<i32> {
    (0..(fs as f64 * secs) as usize).map(|i| {
        let t = i as f64 / fs as f64;
        let v = (t * hz * 6.283185).sin() * (0.6 + 0.4 * (t * 1.7).sin()) * level * 8_388_607.0;
        (v as i32) >> (24 - bits) << (24 - bits)
    }).collect()
}
/// Loads one tone per channel for a layout.
fn inputs(d: &Dir, ch: &[&str], fs: u32, secs: f64, bits: u16, tag: &str) -> Inputs {
    let mut inp = Inputs::default();
    inp.resize(ch.len());
    for (i, c) in ch.iter().enumerate() {
        let p = d.at(&format!("{tag}_{c}.wav"));
        write_wav(&p, fs, bits, &[tone(fs, secs, 200.0 + 110.0 * i as f64, 0.5, bits)], None).unwrap();
        inp.load(ch, i, AudioInfo::open(&p).unwrap()).unwrap();
    }
    inp
}
fn prefs() -> Prefs { Prefs { auto_verify: true, drive_check: false, real_dts: false, ..Prefs::default() } }
fn settings(d: &Dir, dest: u8, stype: u8, fs: u32, layout: u8, name: &str) -> EncoderSettings {
    let mut s = EncoderSettings { folder: d.0.display().to_string(), name: name.into(), downmix: Downmix::for_layout(layout), start: "01:00:00:00".into(), ..Default::default() };
    s.sel = Selection { dest, stype, fs, layout, kbps: 0 };
    s.sel.normalize(false, true);
    assert_eq!((s.sel.dest, s.sel.stype, s.sel.fs, s.sel.layout), (dest, stype, fs, layout));
    s.premixed = f::is_matrix(layout) && stype == f::MA;
    s
}
fn make(d: &Dir, s: EncoderSettings, inp: Inputs) -> Stream {
    let r = Request { settings: s, inputs: inp, prefs: prefs() };
    assert_eq!(validate(&r.settings, &r.inputs, &r.prefs), vec![]);
    encode::run(&r, &Control::default()).unwrap();
    let _ = d;
    Stream::open(&r.settings.output()).unwrap()
}
fn passes(p: &Path) -> bool { encode::verify(p, &Control::default()).1 }
/// Every audible sample.
fn audio(s: &Stream) -> Vec<Vec<i32>> {
    let c = ReferenceCodec::new(s.meta.frame_info(), s.meta.spf as usize);
    let mut rd = s.reader().unwrap();
    let mut out = vec![vec![]; s.meta.channels().len()];
    for i in 0..s.frames.len() { for (o, x) in out.iter_mut().zip(c.decode(&rd.frame(i).unwrap(), false).unwrap()) { o.extend(x); } }
    for o in &mut out { o.drain(..s.meta.lead as usize); o.truncate(s.meta.samples as usize); }
    out
}

// ---------- formats ----------
#[test]
fn layout_limits_follow_format() {
    let max = |d, t, fs| f::layouts(d, t, fs, true).into_iter().map(|l| f::layout(l).ch.len()).max().unwrap();
    assert_eq!(max(f::BD, f::MA, 48000), 8);
    assert_eq!(max(f::BD, f::MA, 192000), 6);
    assert_eq!(*f::layouts(f::BD, f::MA, 192000, true).first().unwrap(), 6); // 2.0 is the smallest
    for t in f::stream_types(f::DVD) { for fs in f::sample_rates(f::DVD, t) { assert!(max(f::DVD, t, fs) <= 7); } }
    assert!(f::layouts(f::DVD, f::DS, 48000, true).contains(&5)); // 1.1 exists on DVD only
    for d in [f::BD, f::CD, f::DECE] { for t in f::stream_types(d) { for fs in f::sample_rates(d, t) { assert!(!f::layouts(d, t, fs, true).contains(&5)); } } }
    assert_eq!(f::stream_types(f::BD2), vec![f::EXPRESS]);
    assert_eq!(f::sample_rates(f::BD, f::DS9624), vec![96000]);
}
#[test]
fn bit_rates_follow_format() {
    assert!(!f::bit_rates(f::BD, f::HRA, 48000, 31).contains(&5760));
    assert!(f::bit_rates(f::BD, f::HRA, 96000, 31).contains(&5760));
    assert_eq!(f::bit_rates(f::BD, f::MA, 48000, 19), vec![768, 960, 1152, 1344, 1509]);
    assert_eq!(f::bit_rates(f::DVD, f::DS, 48000, 19), vec![754, 1509]);
    assert_eq!(f::bit_rates(f::CD, f::DS, 44100, 19), vec![1234]);
    assert_eq!(f::bit_rates(f::BD2, f::EXPRESS, 48000, 3), vec![192, 256]);
    assert_eq!(*f::bit_rates(f::DECE, f::EXPRESS, 48000, 3).last().unwrap(), 510);
    assert_eq!(*f::bit_rates(f::BD, f::DS, 48000, 7).first().unwrap(), 255);
    // Every combination the menus can reach has at least one rate.
    for d in 1..=5 { for t in f::stream_types(d) { for fs in f::sample_rates(d, t) { for l in f::layouts(d, t, fs, true) { assert!(!f::bit_rates(d, t, fs, l).is_empty()); } } } }
}
#[test]
fn invalid_choices_fall_back() {
    let mut s = EncoderSettings::default();
    let before = s.sel;
    s.sel.fs = 192000;
    s.tidy(false, true, before);
    assert_eq!(s.sel.layout, 19);
    assert_eq!(s.sel.kbps, 1509);
    let before = s.sel;
    s.sel.dest = f::BD2;
    s.tidy(false, true, before);
    assert_eq!((s.sel.stype, s.sel.fs, s.sel.layout, s.sel.kbps), (f::EXPRESS, 48000, 3, 256));
}
#[test]
fn legacy_mode_limits_destinations() {
    assert_eq!(f::destinations(true), vec![f::DVD, f::CD]);
    let mut s = Selection::default();
    s.normalize(true, true);
    assert_eq!(s.dest, f::DVD);
    assert!(!s.downmix_active(true));
    let mut start = Selection::legacy_start();
    start.normalize(true, true);
    assert_eq!(start, Selection::legacy_start());
    // Choosing DVD resets the stream type.
    let mut e = EncoderSettings::default();
    (e.sel.stype, e.sel.layout) = (f::ES, 21);
    let before = e.sel;
    e.sel.dest = f::DVD;
    e.tidy(false, true, before);
    assert_eq!(e.sel.stype, f::DS);
}
#[test]
fn option_buttons_follow_rules() {
    let mut s = Selection { dest: f::BD, stype: f::MA, fs: 96000, layout: 19, kbps: 1509 };
    assert!(s.can_9624_core());
    s.kbps = 768;
    assert!(!s.can_9624_core());
    s.kbps = 1509;
    s.layout = 31;
    assert!(!s.can_9624_core());
    let ds = Selection { dest: f::DVD, stype: f::ES, fs: 48000, layout: 21, kbps: 1509 };
    assert!(ds.can_phase(false) && !ds.can_phase(true) && !ds.can_premix(true));
    assert!(ds.can_rear3(true) && !ds.can_rear3(false));
    let ma = Selection { stype: f::MA, ..ds };
    assert!(!ma.can_phase(false) && !ma.can_rear3(true));
}
#[test]
fn extra_71_layouts_are_hidden_by_default() {
    let few = f::layouts(f::BD, f::MA, 48000, false);
    assert!(few.contains(&31) && few.contains(&28) && !few.contains(&30));
}

// ---------- timecode ----------
#[test]
fn timecode_round_trips() {
    for r in ALL_RATES {
        for n in [0, 1, 29, 1799, 1800, 17981, 17982, 17983, 107_891, 2_000_000] {
            let t = tc::format(n, r);
            assert_eq!(tc::parse(&t, r), Ok(n), "{t} at {}", r.label());
        }
    }
    assert_eq!(tc::format(1800, FrameRate::F2997D), "00:01:00;02");
    assert_eq!(tc::format(17982, FrameRate::F2997D), "00:10:00;00");
}
#[test]
fn bad_timecodes_are_refused() {
    let r = FrameRate::F25;
    for t in ["00:00:00:25", "00:60:00:00", "24:00:00:00", "23:59:59:01", "1:2:3", "aa:00:00:00", "", "00:00:00:-1"] { assert!(tc::parse(t, r).is_err(), "{t}"); }
    assert!(tc::parse("23:59:59:00", r).is_ok());
    assert!(tc::parse("00:01:00;00", FrameRate::F2997D).is_err());
    assert!(tc::parse("00:01:00;01", FrameRate::F30D).is_err());
    assert!(tc::parse("00:10:00;00", FrameRate::F2997D).is_ok());
    assert_eq!(tc::mask("1234", FrameRate::F2997D), "12:34:00;00");
}
#[test]
fn timecode_to_samples() {
    assert_eq!(tc::to_samples("00:00:01:00", FrameRate::F24, 48000), Ok(48000));
    assert_eq!(tc::to_samples("00:00:01:00", FrameRate::F23976, 48000), Ok(48048));
    assert_eq!(tc::from_samples(48048, FrameRate::F23976, 48000), "00:00:01:00");
}
#[test]
fn encode_range_is_checked() {
    let d = Dir::new();
    let mut s = settings(&d, f::BD, f::DS, 48000, 7, "x");
    let inp = inputs(&d, &["L", "R"], 48000, 2.0, 16, "a");
    s.entire = false;
    let field = |s: &EncoderSettings| validate(s, &inp, &prefs()).first().map(|i| i.field);
    (s.from, s.to) = ("00:59:00:00".into(), "01:00:01:00".into());
    assert_eq!(field(&s), Some("from"));
    (s.from, s.to) = ("01:00:00:00".into(), "01:00:09:00".into());
    assert_eq!(field(&s), Some("to"));
    (s.from, s.to) = ("01:00:01:00".into(), "01:00:01:00".into());
    assert_eq!(field(&s), Some("from"));
    (s.from, s.to) = ("01:00:00:00".into(), "01:00:01:00".into());
    assert_eq!(field(&s), None);
    (s.use_ref, s.reference) = (true, "02:00:00:00".into());
    assert_eq!(field(&s), Some("ref"));
}

// ---------- input files ----------
#[test]
fn channel_names_are_read_from_files() {
    for (n, b, c) in [("Movie_L.wav", "Movie", "L"), ("Movie.Lsr.wav", "Movie", "Lsr"), ("My-Film-SW.aif", "My-Film", "LFE"), ("Mix lf.wav", "Mix", "LFE"),
        ("A_S.wav", "A", "Cs"), ("Reel 1_Rhs.wav", "Reel 1", "Rhs"), ("Lt_Song.wav", "Song", "Lt"), ("C.wav", "", "C")] {
        assert_eq!(autoimport::split_name(n), Some((b.to_string(), c)), "{n}");
    }
    for n in ["Movie.wav", "MovieL.wav", "Movie_X.wav", "Small.wav"] { assert_eq!(autoimport::split_name(n), None, "{n}"); }
}
#[test]
fn auto_import_stays_in_its_folder() {
    let d = Dir::new();
    std::fs::create_dir(d.at("sub")).unwrap();
    let w = |p: &str| write_wav(&d.at(p), 48000, 16, &[vec![0; 100]], None).unwrap();
    for p in ["m_L.wav", "m_R.wav", "m_C.wav", "other_LFE.wav", "sub/m_Ls.wav", "m_Rs.txt"] { w(p); }
    let got = autoimport::find_mates(&d.at("m_L.wav"), &["L", "R", "C", "LFE", "Ls", "Rs"]);
    assert_eq!(got.iter().map(|x| x.0).collect::<Vec<_>>(), vec![1, 2]);
}
#[test]
fn stereo_files_pair_up() {
    let d = Dir::new();
    let (m, s) = (d.at("m.wav"), d.at("s.wav"));
    write_wav(&m, 48000, 16, &[vec![1 << 8; 50]], None).unwrap();
    write_wav(&s, 48000, 16, &[vec![1 << 8; 50], vec![2 << 8; 50]], None).unwrap();
    let (m, s) = (AudioInfo::open(&m).unwrap(), AudioInfo::open(&s).unwrap());
    let ch = ["L", "R", "C", "Ls", "Rs"];
    let mut i = Inputs::default();
    i.load(&ch, 0, s.clone()).unwrap();
    assert_eq!((i.slots[0].as_ref().unwrap().side, i.slots[1].as_ref().unwrap().side), (Side::Left, Side::Right));
    assert!(i.load(&ch, 2, s).is_err()); // C has no partner here
    assert!(i.load(&ch, 1, m.clone()).is_err()); // mono can't replace half a stereo file
    i.clear(1);
    assert!(i.slots[0].is_none());
    i.load(&ch, 1, m).unwrap();
}
#[test]
fn mismatched_inputs_are_refused() {
    let d = Dir::new();
    let s = settings(&d, f::BD, f::DS, 48000, 7, "x");
    let mut inp = inputs(&d, &["L", "R"], 48000, 0.1, 16, "a");
    write_wav(&d.at("b.wav"), 48000, 24, &[vec![0; 100]], None).unwrap();
    inp.slots[1] = None;
    assert_eq!(validate(&s, &inp, &prefs())[0].field, "inputs");
    inp.load(&["L", "R"], 1, AudioInfo::open(&d.at("b.wav")).unwrap()).unwrap();
    assert!(validate(&s, &inp, &prefs())[0].text.contains("bit depth"));
}
#[test]
fn wav_round_trip_and_origin() {
    let d = Dir::new();
    let x = tone(48000, 0.1, 440.0, 0.9, 24);
    write_wav(&d.at("a.wav"), 48000, 24, &[x.clone()], Some(172_800_000)).unwrap();
    let i = AudioInfo::open(&d.at("a.wav")).unwrap();
    assert_eq!((i.origin, i.bits, i.frames), (Some(172_800_000), 24, x.len() as u64));
    assert_eq!(PcmReader::open(&i).unwrap().read(0, -5, x.len() + 10).unwrap()[5..x.len() + 5], x[..]);
}

// ---------- encoding ----------
#[test]
fn lossless_is_bit_exact() {
    let d = Dir::new();
    for (layout, fs, bits) in [(31, 48000, 24), (19, 96000, 16), (7, 192000, 24)] {
        let s = settings(&d, f::BD, f::MA, fs, layout, &format!("ll{layout}"));
        let inp = inputs(&d, &s.channels(), fs, 0.7, bits, "t");
        let want: Vec<Vec<i32>> = inp.slots.iter().map(|x| { let i = &x.as_ref().unwrap().info; PcmReader::open(i).unwrap().read(0, 0, i.frames as usize).unwrap() }).collect();
        let st = make(&d, s, inp);
        assert!(audio(&st) == want, "layout {layout}");
        assert!(passes(&st.path));
        assert_eq!(st.meta.tc_start(), "01:00:00:00");
    }
}
#[test]
fn extreme_samples_survive_lossless() {
    let c = ReferenceCodec::new(FrameInfo { dest: 1, stype: f::MA, layout: 4, bits: 24, fs: 48000, kbps: 0 }, 512);
    let x: Vec<i32> = (0..512).map(|i| match i % 5 { 0 => 8_388_607, 1 => -8_388_608, 2 => 0, 3 => 1, _ => -1 }).collect();
    assert!(c.decode(&c.encode(&[x.clone()], None), false).unwrap() == vec![x]);
}
#[test]
fn constant_rate_frames_have_the_right_size() {
    let d = Dir::new();
    let s = settings(&d, f::BD, f::DS, 48000, 19, "ds");
    let inp = inputs(&d, &s.channels(), 48000, 1.0, 24, "t");
    let st = make(&d, s, inp);
    assert!(st.frames.iter().all(|x| x.1 == 2012)); // the original's 1509 kbps core payload
    let (a, orig) = (audio(&st), tone(48000, 1.0, 200.0, 0.5, 24));
    let err: f64 = a[0].iter().zip(&orig).map(|(x, y)| ((x - y) as f64).powi(2)).sum::<f64>().sqrt();
    let sig: f64 = orig.iter().map(|x| (*x as f64).powi(2)).sum::<f64>().sqrt();
    assert!(err / sig < 0.1, "{}", err / sig);
}
#[test]
fn every_stream_type_encodes_and_verifies() {
    let d = Dir::new();
    for (k, (dest, t, fs, l)) in [(f::BD, f::HRA, 48000, 31), (f::BD, f::ES, 48000, 21), (f::BD, f::DS9624, 96000, 19), (f::BD2, f::EXPRESS, 48000, 3),
        (f::BD2, f::EXPRESS, 48000, 1), (f::DVD, f::DS, 48000, 19), (f::CD, f::DS, 44100, 7), (f::DECE, f::MA, 48000, 7), (f::BD, f::MA, 48000, 21)].into_iter().enumerate() {
        let s = settings(&d, dest, t, fs, l, &format!("n{k}"));
        let inp = inputs(&d, &s.channels(), fs, 0.4, 16, &format!("n{k}"));
        let st = make(&d, s, inp);
        assert!(passes(&st.path), "{}", st.path.display());
        assert_eq!((st.meta.stype, st.meta.layout, st.meta.fs), (t, l, fs));
        assert_eq!(st.path.extension().unwrap().to_str().unwrap(), f::dest_ext(dest));
        assert!(log_path(&st.path).exists());
    }
}
#[test]
fn short_inputs_are_padded() {
    let d = Dir::new();
    let s = settings(&d, f::BD, f::MA, 48000, 7, "pad");
    let mut inp = inputs(&d, &["L", "R"], 48000, 1.0, 16, "p");
    write_wav(&d.at("short.wav"), 48000, 16, &[vec![256; 1000]], None).unwrap();
    inp.load(&["L", "R"], 1, AudioInfo::open(&d.at("short.wav")).unwrap()).unwrap();
    let a = audio(&make(&d, s, inp));
    assert_eq!(a[1].len(), 48000);
    assert!(a[1][..1000].iter().all(|x| *x == 256) && a[1][1000..].iter().all(|x| *x == 0));
}
#[test]
fn wide_remap_renames_channels() {
    let d = Dir::new();
    let mut s = settings(&d, f::BD, f::MA, 48000, 25, "wide");
    s.remap = true;
    let inp = inputs(&d, &s.channels(), 48000, 0.2, 16, "w");
    let st = make(&d, s, inp);
    assert_eq!(st.meta.layout, 31);
    let dm = st.meta.downmix.unwrap();
    assert!(dm.to51.iter().all(|r| *r == [0.0, INF, INF]));
}
#[test]
fn matrix_mixes_cs_into_surrounds() {
    let d = Dir::new();
    let s = settings(&d, f::DVD, f::ES, 48000, 20, "mx");
    let mut inp = Inputs::default();
    let ch = s.channels();
    inp.resize(ch.len());
    for (i, c) in ch.iter().enumerate() {
        let p = d.at(&format!("q_{c}.wav"));
        write_wav(&p, 48000, 24, &[vec![if *c == "Cs" { 1_000_000 } else { 0 }; 2000]], None).unwrap();
        inp.load(&ch, i, AudioInfo::open(&p).unwrap()).unwrap();
    }
    let r = Request { settings: s, inputs: inp, prefs: prefs() };
    let x = encode::Source::new(&r).unwrap().read(0, 100).unwrap();
    assert_eq!(x.len(), 5);
    assert_eq!(x[0][50], 0);
    assert!((x[3][50] - 707_946).abs() < 10 && x[3][50] == x[4][50]);
}
#[test]
fn saturation_check_finds_overloads() {
    let d = Dir::new();
    let mut s = settings(&d, f::BD, f::MA, 48000, 31, "sat");
    s.downmix.to51 = [[0.0, 0.0, 0.0]; 6];
    let inp = {
        let ch = s.channels();
        let mut inp = Inputs::default();
        inp.resize(8);
        for (i, c) in ch.iter().enumerate() {
            let p = d.at(&format!("s_{c}.wav"));
            write_wav(&p, 48000, 24, &[vec![5_000_000; 600]], None).unwrap();
            inp.load(&ch, i, AudioInfo::open(&p).unwrap()).unwrap();
        }
        inp
    };
    let mut r = Request { settings: s, inputs: inp, prefs: prefs() };
    assert!(encode::saturation_check(&r, &Control::default()).unwrap().contains("WARNING"));
    r.settings.downmix.to51 = [[-6.0, INF, INF]; 6];
    assert!(encode::saturation_check(&r, &Control::default()).unwrap().contains("No saturation"));
    assert!(!r.settings.output().exists());
}
#[test]
fn settings_save_and_names() {
    let d = Dir::new();
    let s = EncoderSettings { program_info: "hello".into(), ..Default::default() };
    s.save(&d.at("a.dtshdsettings")).unwrap();
    assert_eq!(EncoderSettings::load(&d.at("a.dtshdsettings")).unwrap(), s);
    assert!(Downmix::load(&d.at("missing.dtshddmx")).is_err());
    // A file as the original writes it, with its own names and values.
    let t = "#Do Not Edit!\nsettingsCompatibility=2.5\nmediatype=Digital Delivery (.dtshd)\nproducttype=DTS-HD_HighResAudio.jpg\nchannellayout=7.1 - L, R, C, LFE, Ls, Rs, Lh, Rh\nsamplerate=96000\nbitrate=5760000\n\
        dialognormalization=-27 dBFS\ntcframerate=29.97 Drop\nstarttime=01\\:00\\:00;00\nencodeentirefile=true\nprograminfo=caf\\u00E9\n51_left_primary=-30.0\n51_ls_xcha=-600\n51_ls_xchb_inverted=yes\nmonoMetadataCValue=600\npaMetadataPrimaryValue=-125\n";
    std::fs::write(d.at("o.dtshdsettings"), t).unwrap();
    let o = EncoderSettings::load(&d.at("o.dtshdsettings")).unwrap();
    assert_eq!(o.sel, Selection { dest: f::DECE, stype: f::HRA, fs: 96000, layout: 30, kbps: 5760 });
    assert_eq!((o.dialnorm, o.rate.label(), o.start.as_str(), o.program_info.as_str()), (-27, "29.97 Drop", "01:00:00;00", "café"));
    assert_eq!((o.downmix.to51[4][1], o.downmix.flip51[4][1], o.secondary.map[2], o.secondary.attenuation), (INF, true, INF, -12.5));
    // What we write, the original can read back: every choice survives without our own line.
    let mut p = suite::props::read(&std::fs::read_to_string(d.at("a.dtshdsettings")).unwrap());
    p.remove(suite::props::OWN);
    let mut q = suite::props::to_settings(&p).unwrap();
    q.folder = s.folder.clone();
    assert_eq!(q, s);
    std::fs::write(d.at("old.dtshdsettings"), "settingsCompatibility=2.0\n").unwrap();
    assert!(EncoderSettings::load(&d.at("old.dtshdsettings")).unwrap_err().contains("not compatible"));
    s.downmix.save(&d.at("m.dtshddmx")).unwrap();
    assert_eq!(Downmix::load(&d.at("m.dtshddmx")).unwrap(), s.downmix);
    assert_eq!(clean_name("movie.dtshd"), "movie");
    assert_eq!(clean_name("movie.v2.WAV"), "movie.v2");
}
#[test]
fn branch_points_must_be_in_order() {
    let d = Dir::new();
    let w = |t: &str| { std::fs::write(d.at("b.csv"), t).unwrap(); read_branches(&d.at("b.csv"), FrameRate::F24) };
    assert_eq!(w("00:00:01:00\r\n00:00:02:00\n").unwrap().len(), 2);
    assert!(w("00:00:02:00\n00:00:01:00\n").is_err());
    assert!(w("00:00:01:00,x\n").is_err());
    assert!(w("").is_err());
}

// ---------- queue ----------
fn job(d: &Dir, n: &str) -> Request { Request { settings: EncoderSettings { folder: d.0.display().to_string(), name: n.into(), ..Default::default() }, inputs: Inputs::default(), prefs: prefs() } }
#[test]
fn queue_holds_99_jobs() {
    let d = Dir::new();
    let mut q = Queue::default();
    for i in 0..99 { q.add(job(&d, &format!("j{i}")), Kind::Encode, false).unwrap(); }
    assert!(q.add(job(&d, "one more"), Kind::Encode, false).is_err());
}
#[test]
fn queue_order_rules() {
    let d = Dir::new();
    let mut q = Queue::default();
    let a = q.add(job(&d, "a"), Kind::Encode, false).unwrap();
    let b = q.add(job(&d, "b"), Kind::Encode, false).unwrap();
    let c = q.add(job(&d, "c"), Kind::Encode, false).unwrap();
    let g = q.add(job(&d, "g"), Kind::Encode, true).unwrap();
    let e = q.add(job(&d, "e"), Kind::Encode, false).unwrap();
    assert!(q.add(job(&d, "a"), Kind::Encode, false).is_err()); // same file twice
    assert_eq!(q.take(1).iter().map(|j| j.id).collect::<Vec<_>>(), vec![a]); // first in, first out
    assert!(q.take(1).is_empty()); // one at a time
    assert!(!q.shift(b, true)); // not past the running job
    assert!(q.shift(c, true));
    assert_eq!(q.snapshot().iter().map(|j| j.id).collect::<Vec<_>>(), vec![a, c, b, g, e]);
    assert!(!q.shift(b, false) && !q.shift(e, true) && !q.shift(g, true)); // folder jobs stay put
    q.clear(&[a, e]); // a is running, so only e goes
    assert_eq!(q.snapshot().len(), 4);
    q.cancel(g);
    assert_eq!(q.snapshot()[3].state, State::Canceled);
    q.force(a, State::Passed);
    q.clear_complete();
    assert_eq!(q.snapshot().iter().map(|j| j.id).collect::<Vec<_>>(), vec![c, b]);
}
#[test]
fn queue_runs_jobs_to_the_end() {
    let d = Dir::new();
    let mut q = Queue::default();
    let s = settings(&d, f::BD, f::MA, 48000, 7, "run");
    let inp = inputs(&d, &["L", "R"], 48000, 0.5, 16, "t");
    q.add(Request { settings: s, inputs: inp, prefs: Prefs { auto_pbr: true, ..prefs() } }, Kind::Encode, false).unwrap();
    q.add(job(&d, "no inputs"), Kind::Encode, false).unwrap();
    for _ in 0..500 { q.pump(2, || {}); if !q.busy() { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
    let j = q.snapshot();
    assert_eq!((j[0].state, j[1].state), (State::Passed, State::Error), "{} / {}", j[0].log, j[1].log);
    assert!(d.at("run.dtspbr").exists() && j[0].log.contains("MD5"));
}
#[test]
fn folder_batch_finds_sets() {
    let d = Dir::new();
    inputs(&d, &["L", "R"], 48000, 0.1, 16, "one");
    inputs(&d, &["L", "R"], 48000, 0.1, 16, "two");
    inputs(&d, &["L"], 48000, 0.1, 16, "broken");
    let b = folder::scan(&d.0, &settings(&d, f::BD, f::DS, 48000, 7, "x"), &prefs());
    assert_eq!(b.ready.iter().map(|r| r.settings.name.as_str()).collect::<Vec<_>>(), vec!["one", "two"]);
    assert_eq!(b.problems.len(), 1);
}

// ---------- stream tools ----------
/// Five seconds of stereo lossless, encoded from a shared source between two times.
fn piece(d: &Dir, name: &str, from: &str, to: &str, reference: Option<&str>) -> Stream {
    let inp = inputs(d, &["L", "R"], 48000, 12.0, 16, "src");
    let mut s = settings(d, f::BD, f::MA, 48000, 7, name);
    s.rate = FrameRate::F25;
    s.entire = false;
    (s.from, s.to) = (from.into(), to.into());
    s.use_ref = reference.is_some();
    s.reference = reference.unwrap_or("00:00:00:00").into();
    make(d, s, inp)
}
#[test]
fn join_needs_reference_and_overlap() {
    let d = Dir::new();
    let a = piece(&d, "a", "01:00:00:00", "01:00:06:00", Some("01:00:00:00"));
    let b = piece(&d, "b", "01:00:03:07", "01:00:09:00", Some("01:00:00:00"));
    let t = |x: &str| tc::to_samples(x, FrameRate::F25, 48000).unwrap();
    st::join(&a, &b, t("01:00:05:00"), &d.at("bad.dtshd")).unwrap_err(); // under 1 s after the join... needs 1 s
    let out = d.at("ab.dtshd");
    st::join(&a, &b, t("01:00:04:15"), &out).unwrap();
    let j = Stream::open(&out).unwrap();
    assert!(passes(&out));
    assert_eq!((j.meta.tc_start().as_str(), j.meta.tc_end().as_str()), ("01:00:00:00", "01:00:09:00"));
    let whole = piece(&d, "w", "01:00:00:00", "01:00:09:00", Some("01:00:00:00"));
    assert!(audio(&j) == audio(&whole)); // the join is seamless
    let c = piece(&d, "c", "01:00:03:07", "01:00:09:00", None);
    assert!(st::join(&a, &c, t("01:00:04:15"), &out).unwrap_err().contains("reference"));
}
#[test]
fn replace_punches_in() {
    let d = Dir::new();
    let a = piece(&d, "a", "01:00:00:00", "01:00:10:00", Some("01:00:00:00"));
    let b = piece(&d, "b", "01:00:02:00", "01:00:08:00", Some("01:00:00:00"));
    let t = |x: &str| tc::to_samples(x, FrameRate::F25, 48000).unwrap();
    st::replace(&a, &b, t("01:00:04:00"), t("01:00:06:00"), &d.at("r.dtshd")).unwrap();
    assert!(audio(&Stream::open(&d.at("r.dtshd")).unwrap()) == audio(&a));
    assert!(st::replace(&a, &b, t("01:00:02:10"), t("01:00:06:00"), &d.at("r2.dtshd")).is_err());
    assert!(!d.at("r2.dtshd").exists());
}
#[test]
fn trim_split_append() {
    let d = Dir::new();
    let a = piece(&d, "a", "01:00:00:00", "01:00:06:00", None);
    let t = |x: &str| tc::to_samples(x, FrameRate::F25, 48000).unwrap();
    st::trim(&a, t("01:00:01:03"), t("01:00:02:00"), &d.at("t.dtshd")).unwrap();
    let tr = Stream::open(&d.at("t.dtshd")).unwrap();
    assert_eq!((tr.meta.tc_start().as_str(), tr.meta.tc_end().as_str()), ("01:00:01:03", "01:00:02:00"));
    let (o, n) = ((t("01:00:01:03") - t("01:00:00:00")) as usize, tr.meta.samples as usize);
    assert!(audio(&tr)[0][..] == audio(&a)[0][o..o + n]);
    assert!(st::trim(&a, t("00:59:00:00"), t("01:00:02:00"), &d.at("z.dtshd")).is_err());
    assert!(st::trim(&a, t("01:00:03:00"), t("01:00:02:00"), &d.at("z.dtshd")).is_err());

    st::split(&a, t("01:00:03:00"), &d.at("s1.dtshd"), &d.at("s2.dtshd")).unwrap();
    let (s1, s2) = (Stream::open(&d.at("s1.dtshd")).unwrap(), Stream::open(&d.at("s2.dtshd")).unwrap());
    assert_eq!(s1.meta.samples + s2.meta.samples, a.meta.samples);
    let list = vec![(s1.clone(), s1.meta.start, s1.meta.end()), (s2.clone(), s2.meta.start, s2.meta.end())];
    st::append(&list, &d.at("ap.dtshd")).unwrap();
    assert!(audio(&Stream::open(&d.at("ap.dtshd")).unwrap()) == audio(&a));
    assert!(st::append(&list[..1], &d.at("x.dtshd")).is_err());
    assert!(st::append(&vec![list[0].clone(); 9], &d.at("x.dtshd")).is_err());
}
#[test]
fn restripe_moves_timecode() {
    let d = Dir::new();
    let a = piece(&d, "a", "01:00:01:00", "01:00:05:00", Some("01:00:00:00"));
    st::restripe(&a, "02:00:00:00", FrameRate::F24, &d.at("r.dtshd")).unwrap();
    let r = Stream::open(&d.at("r.dtshd")).unwrap();
    assert_eq!((r.meta.tc_start().as_str(), r.meta.tc_end().as_str()), ("02:00:00:00", "02:00:04:00"));
    assert_eq!(r.meta.tc(r.meta.reference.unwrap()), "01:59:59:00");
    assert!(r.meta.restriped);
    assert!(st::restripe(&a, "02:00:00:24", FrameRate::F24, &d.at("q.dtshd")).is_err());
    // Over its own file.
    st::restripe(&r, "03:00:00:00", FrameRate::F24, &d.at("r.dtshd")).unwrap();
    assert!(passes(&d.at("r.dtshd")));
}
#[test]
fn silence_is_added() {
    let d = Dir::new();
    for (k, from) in ["01:00:00:00", "01:00:01:03"].iter().enumerate() {
        let a = piece(&d, &format!("a{k}"), from, "01:00:05:00", Some("01:00:00:00"));
        let out = d.at(&format!("sil{k}.dtshd"));
        st::add_silence(&a, "00:00:01:00", "00:00:00:10", None, &out).unwrap();
        let s = Stream::open(&out).unwrap();
        assert!(passes(&out));
        assert_eq!(s.meta.samples, a.meta.samples + 48000 + 19200);
        let (x, y) = (audio(&s), audio(&a));
        assert!(x[0][..48000].iter().all(|v| *v == 0));
        assert!(x[0][48000..48000 + y[0].len()] == y[0][..]);
        assert!(x[0][48000 + y[0].len()..].iter().all(|v| *v == 0));
    }
}
#[test]
fn wrong_files_are_refused() {
    let d = Dir::new();
    let s = settings(&d, f::DVD, f::DS, 48000, 7, "dvd");
    let inp = inputs(&d, &["L", "R"], 48000, 1.0, 16, "t");
    let dvd = make(&d, s, inp);
    assert!(st::editable(&dvd).unwrap_err().contains("only .dtshd"));
    let mut a = piece(&d, "a", "01:00:00:00", "01:00:03:00", None);
    assert!(pbr::analyze(&dvd).is_err());
    a.meta.smoothed = true;
    assert!(st::editable(&a).unwrap_err().contains("smoothing"));
    let mut s = settings(&d, f::BD2, f::EXPRESS, 48000, 2, "ex");
    s.sel.kbps = 192;
    let inp = inputs(&d, &["L", "R"], 48000, 1.0, 16, "t");
    let e = make(&d, s, inp);
    assert!(st::add_silence(&e, "00:00:01:00", "00:00:00:00", None, &d.at("z.dtshd")).unwrap_err().contains("primary"));
    a.meta.smoothed = false;
    assert!(st::compatible(&a, &e).unwrap_err().contains("stream type"));
}
#[test]
fn verify_catches_damage() {
    let d = Dir::new();
    let a = piece(&d, "a", "01:00:00:00", "01:00:03:00", None);
    assert!(passes(&a.path));
    let mut b = std::fs::read(&a.path).unwrap();
    let (o, n) = a.frames[20];
    b[o as usize + n as usize - 9] ^= 0x10;
    std::fs::write(d.at("bad.dtshd"), &b).unwrap();
    let (text, ok) = encode::verify(&d.at("bad.dtshd"), &Control::default());
    assert!(!ok && text.contains("frame 20"));
    std::fs::write(d.at("cut.dtshd"), &b[..b.len() / 2]).unwrap();
    assert!(!passes(&d.at("cut.dtshd")));
    std::fs::write(d.at("junk.dtshd"), b"not a stream at all").unwrap();
    assert!(!passes(&d.at("junk.dtshd")));
    assert!(a.info().contains("CORESS") && a.info().contains("Lossless"));
}
#[test]
fn bit_rate_graph() {
    let d = Dir::new();
    let a = piece(&d, "a", "01:00:00:00", "01:00:08:00", None);
    let per = a.meta.spf as f64 / a.meta.fs as f64;
    let top = a.frames[1..].iter().map(|f| f.1).max().unwrap() as f64 * 8.0 / per / 1000.0;
    let p = pbr::analyze(&a).unwrap();
    assert!(p.peak >= p.avg && p.avg > 1509);
    p.save(&d.at("g.dtspbr")).unwrap();
    let q = pbr::Pbr::load(&d.at("g.dtspbr")).unwrap();
    // One line per picture frame, after the frame rate; the peak is the largest single frame.
    assert_eq!((p.peak, p.points.len()), (top.ceil() as u32, (8.0 * a.meta.rate.fps()).round() as usize));
    assert_eq!((&q.points, &q.runs), (&p.points, &p.runs));
    assert!(!p.runs.is_empty());
    let t = std::fs::read_to_string(d.at("g.dtspbr")).unwrap();
    assert!(t.starts_with(&format!("{}\n01:00:00:00,", a.meta.rate.label())), "{}", &t[..40]);
    std::fs::write(d.at("bad.dtspbr"), "what\n").unwrap();
    assert!(pbr::Pbr::load(&d.at("bad.dtspbr")).is_err());
}
#[test]
fn player_applies_monitor_modes() {
    use suite::player::*;
    let d = Dir::new();
    let s = settings(&d, f::BD, f::MA, 48000, 31, "pl");
    let inp = inputs(&d, &s.channels(), 48000, 0.5, 16, "t");
    let st = make(&d, s, inp);
    let mut t = Track::open(&st.path).unwrap();
    let mut m = Monitor::default();
    let (n, x) = monitored(&mut t, &m, 1000, 960);
    assert_eq!(n.len(), 8);
    let want = audio(&st);
    assert!((0..960).all(|i| x[2][i] as i32 == want[2][1000 + i]));
    m.downmix = DownmixMonitor::To51;
    assert_eq!(monitored(&mut t, &m, 0, 960).0, vec!["L", "R", "C", "LFE", "Ls", "Rs"]);
    m.downmix = DownmixMonitor::To20;
    assert_eq!(monitored(&mut t, &m, 0, 960).1.len(), 2);
    m = Monitor { legacy: LegacyMonitor::Core, ..Monitor::default() };
    assert_eq!(monitored(&mut t, &m, 0, 960).0.len(), 6);
    m = Monitor { listen: Some(30), ..Monitor::default() };
    assert!(monitored(&mut t, &m, 0, 960).0.contains(&"Lh"));
}
/// Real DTS through FFmpeg, when it's installed.
#[test]
fn ffmpeg_makes_and_plays_real_dts() {
    use suite::player::*;
    if !suite::external::ffmpeg() { return; }
    let d = Dir::new();
    for (dest, layout) in [(f::DVD, 19), (f::BD, 7)] {
        let s = settings(&d, dest, f::DS, 48000, layout, &format!("real{dest}"));
        let inp = inputs(&d, &s.channels(), 48000, 1.0, 24, "t");
        let r = Request { settings: s, inputs: inp, prefs: Prefs { real_dts: true, ..prefs() } };
        encode::run(&r, &Control::default()).unwrap();
        let p = r.settings.output();
        assert!(passes(&p), "{}", encode::verify(&p, &Control::default()).0);
        let mut t = Track::open(&p).unwrap();
        let (names, x) = monitored(&mut t, &Monitor::default(), 20000, 4800);
        assert_eq!(names.len(), f::layout(layout).ch.len());
        let peak: Vec<_> = names.iter().zip(&x).map(|(n, c)| (*n, c.iter().fold(0.0f64, |a, v| a.max(v.abs())) as i64)).collect();
        // A real LFE channel filters out the 530 Hz test tone.
        assert!(peak.iter().all(|p| p.1 > 100_000 || p.0 == "LFE"), "{peak:?}");
        println!("{peak:?}");
    }
}

#[test]
fn atmos_is_an_encoder_choice() {
    let d = Dir::new();
    let mut s = settings(&d, f::CD, f::ES, 44100, 21, "at");
    s.atmos = true;
    let before = s.sel;
    s.tidy(false, false, before);
    assert_eq!((s.sel.fs, s.sel.layout), (48000, 31));
    let before = s.sel;
    s.sel.layout = 30; // heights are always on offer
    s.tidy(false, false, before);
    assert_eq!(s.sel.layout, 30);
    // DTS-only rules don't get in the way.
    let before = s.sel;
    s.sel.layout = 23;
    s.tidy(false, false, before);
    (s.downmix.legacy_matrix, s.raw_dts) = (false, true);
    let p = prefs();
    let inp = inputs(&d, &s.channels(), 48000, 0.1, 24, "t");
    assert_eq!(validate(&s, &inp, &p), vec![]);
    s.atmos = false;
    assert!(!validate(&s, &inp, &p).is_empty());
    s.atmos = true;
    let before = s.sel;
    s.tidy(true, false, before);
    assert!(!s.atmos);
}
