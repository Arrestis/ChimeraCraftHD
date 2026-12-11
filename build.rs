//! Windows: embed the program icon (assets/chimeracrafthd.ico) into
//! the built .exe, so Explorer, the taskbar and shortcuts show the
//! picture instead of a blank/default icon.
//!
//! The icon is compiled with the Windows SDK resource compiler
//! (rc.exe) into a .res file that is passed to the linker. In a release
//! build a missing icon stops the build, so a download can never go out
//! without its picture. In a development build, if rc.exe
//! cannot be found the build still succeeds (with a warning) and
//! only the embedded icon is skipped; the window icon set in main()
//! still applies while the program runs. On non-Windows targets
//! this script does nothing.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/chimeracrafthd.ico");

    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let out_dir = std::env::var("OUT_DIR").unwrap_or_default();
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    if out_dir.is_empty() || manifest.is_empty() {
        return;
    }
    let ico = format!(r"{}\assets\chimeracrafthd.ico", manifest);
    if !std::path::Path::new(&ico).is_file() {
        assert!(
            std::env::var("PROFILE").as_deref() != Ok("release"),
            "the program icon is missing: {ico}"
        );
        println!("cargo:warning=program icon not found at {}; skipped", ico);
        return;
    }
    let rc_file = format!(r"{}\app-icon.rc", out_dir);
    let res_file = format!(r"{}\app-icon.res", out_dir);
    // rc.exe treats backslashes in strings as escape characters
    // (\a, \p, ...), which mangles Windows paths — write the icon
    // path with forward slashes, which rc.exe accepts.
    let ico_rc = ico.replace('\\', "/");
    if std::fs::write(&rc_file, format!("1 ICON \"{}\"\r\n", ico_rc)).is_err() {
        println!("cargo:warning=could not write the icon resource script; icon skipped");
        return;
    }
    // Never release a program that silently lost its icon.
    let must_have = std::env::var("PROFILE").map(|p| p == "release").unwrap_or(false)
        && std::env::var("HOST").map(|h| h.contains("windows")).unwrap_or(false);
    let Some(rc) = find_rc() else {
        assert!(!must_have, "rc.exe (Windows SDK) was not found, so the program icon cannot be embedded");
        println!("cargo:warning=rc.exe not found; program icon not embedded");
        return;
    };
    match std::process::Command::new(&rc)
        .args(["/nologo", "/fo", &res_file, &rc_file])
        .status()
    {
        Ok(s) if s.success() && std::path::Path::new(&res_file).is_file() => {
            // Cargo wants the binary named: BIN=<linker argument>.
            let bin = std::env::var("CARGO_BIN_NAME").unwrap_or_else(|_| "chimeracrafthd".into());
            println!("cargo:rustc-link-arg-bin={}={}", bin, res_file);
        }
        _ => {
            assert!(!must_have, "rc.exe could not compile the program icon ({})", ico);
            println!("cargo:warning=rc.exe could not compile the program icon; icon skipped");
        }
    }
}

/// Locate rc.exe: on PATH first, then in the Windows SDK folders.
fn find_rc() -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(';') {
            let dir = dir.trim();
            if !dir.is_empty() {
                candidates.push(format!(r"{}\rc.exe", dir));
            }
        }
    }
    for root in [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ] {
        if let Ok(rd) = std::fs::read_dir(root) {
            let mut versions: Vec<String> = rd
                .flatten()
                .map(|e| e.path().to_string_lossy().to_string())
                .collect();
            versions.sort();
            versions.reverse(); // newest SDK first
            for v in versions {
                candidates.push(format!(r"{}\x64\rc.exe", v));
            }
        }
    }
    candidates
        .into_iter()
        .find(|c| std::path::Path::new(c).is_file())
}
