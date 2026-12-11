//! The Atmos encoder's parts.
use suite::joc::*;

#[test]
fn code_trees_are_complete() {
    for (q, n) in [(0u32, 96usize), (1, 192)] {
        let t = tree(q);
        let mut seen = vec![0; n];
        for x in t.iter().flatten().filter(|x| **x < 0) { seen[(-x - 1) as usize] += 1; }
        assert!(seen.iter().all(|x| *x == 1));
        let mut reached = vec![false; t.len()];
        let mut todo = vec![0usize];
        while let Some(i) = todo.pop() { assert!(!reached[i]); reached[i] = true; todo.extend(t[i].iter().filter(|x| **x > 0).map(|x| *x as usize)); }
        assert!(reached.iter().all(|x| *x));
    }
}
#[test]
fn variable_length_numbers() {
    for n in [2, 4, 8] {
        for v in (0..3000).chain([65_535, 70_000]) {
            let mut b = Bits::default();
            b.variable(n, v);
            let len = b.n;
            let mut r = Reader { v: &b.v, at: 0 };
            assert_eq!((r.variable(n), r.at), (v, len));
        }
    }
}
fn tone(hz: f64, n: usize) -> Vec<f64> { (0..n).map(|i| 0.2 * (std::f64::consts::TAU * hz * i as f64 / 48000.0).sin()).collect() }
fn noise(seed: u32, n: usize) -> Vec<f64> { let mut x = seed; (0..n).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 8) as f64 / 8_388_608.0 * 0.4 - 0.4 }).collect() }

#[test]
fn separate_channels_are_rebuilt_exactly() {
    let x: [Vec<f64>; 5] = std::array::from_fn(|i| noise(i as u32 * 77 + 5, 3584));
    // Turned down by half, as a mix that would clip is; the objects come back at full level.
    let mix = x.clone().map(|c| c.iter().map(|v| v * 0.5).collect::<Vec<_>>());
    let (m, _) = analyze(&x, &mix);
    for (o, m) in m.iter().enumerate() {
        for row in &m[1..] { for ch in 0..5 { let want = if ch == o { 2.0 } else { 0.0 }; assert!((row[ch] - want).abs() < 0.1, "{o} {ch} {}", row[ch]); } }
    }
}
#[test]
fn a_height_object_is_found_in_its_own_band() {
    // Front left plays a low tone, height left a high one; both share the left channel.
    let (low, high) = (tone(560.0, 3584), tone(9000.0, 3584));
    let h = to_five("Lh")[0];
    let left: Vec<f64> = low.iter().zip(&high).map(|(a, b)| a + b * h).collect();
    let quiet = vec![0.0; 3584];
    let (m, _) = analyze(&[low, high], &[left, quiet.clone(), quiet.clone(), quiet.clone(), quiet]);
    let (a, b) = (1, 17); // the bands holding 560 Hz and 9 kHz
    assert!((m[0][a][0] - 1.0).abs() < 0.05 && m[1][a][0].abs() < 0.05, "{:?}", (m[0][a][0], m[1][a][0]));
    assert!((m[1][b][0] - 1.0 / h).abs() < 0.05 && m[0][b][0].abs() < 0.05, "{:?}", (m[0][b][0], m[1][b][0]));
}
#[test]
fn silence_is_harmless() {
    let z = vec![0.0; 3584];
    let (m, e) = analyze(&[z.clone(), z.clone()], &std::array::from_fn(|_| z.clone()));
    assert!(m.iter().flatten().flatten().all(|v| *v == 0.0) && e.iter().all(|v| *v == 0.0));
}
/// Adding objects must not change a single sample of what ordinary players hear. This also proves that every block of
/// the E-AC-3 frames is measured correctly: one bit off, and the sound would fall apart.
#[test]
fn ordinary_players_hear_the_same() {
    if !suite::external::ffmpeg() { return; }
    let d = std::env::temp_dir().join(format!("hdsuite_joc_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let ff = |a: &[&str]| { let o = std::process::Command::new("ffmpeg").args(["-y", "-v", "error", "-xerror"]).args(a).current_dir(&d).output().unwrap(); assert!(o.status.success() && o.stderr.is_empty(), "{a:?} {}", String::from_utf8_lossy(&o.stderr)); };
    // Noise, tones that start and stop, and silence, so that every kind of frame turns up.
    let sources = ["anoisesrc=d=5:r=48000:a=0.3,pan=5.1|c0=c0|c1=0.5*c0|c2=0.1*c0|c3=0.2*c0|c4=0.7*c0|c5=-1*c0",
        r"aevalsrc='0.5*sin(3000*t*t)|0.4*sin(9000*t)*gt(mod(t\,0.3)\,0.15)|0.3*sin(200*t)|0.3*sin(300*t)|random(0)*gt(mod(t\,0.5)\,0.4)|0':s=48000:d=5:c=5.1"];
    for src in sources {
        for rate in [320usize, 384, 512, 640, 896] {
            ff(&["-f", "lavfi", "-i", src, "-c:a", "eac3", "-channel_coupling", "0", "-b:a", &format!("{rate}k"), "-f", "eac3", "core.eac3"]);
            let core = std::fs::read(d.join("core.eac3")).unwrap();
            let size = (rate + if rate > 384 { 128 } else { 64 }) * 4;
            let m: Vec<Matrix> = (0..7).map(|o| std::array::from_fn(|b| std::array::from_fn(|c| ((o * 7 + b * 3 + c) % 11) as f64 * 0.3 - 1.5))).collect();
            let out: Vec<u8> = core.chunks_exact(rate * 4).enumerate().flat_map(|(i, f)| { let x = frame(f, &[[0.0; 3]; 7], &m, &[1.0; 23], i as u64, size).unwrap(); let r = read(&x).unwrap(); assert_eq!(r.matrices.len(), 7); x }).collect();
            std::fs::write(d.join("out.eac3"), out).unwrap();
            for n in ["core", "out"] { ff(&["-err_detect", "crccheck+bitstream+explode", "-i", &format!("{n}.eac3"), "-f", "f32le", &format!("{n}.f32")]); }
            assert!(std::fs::read(d.join("core.f32")).unwrap() == std::fs::read(d.join("out.f32")).unwrap(), "{src} {rate}");
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}
