//! Hand-off to DiscCraft for burning.
//!
//! ChimeraCraftHD makes Blu-ray-compatible files (elementary streams, the
//! tsMuxeR `.meta`, chapters and the authoring manifest) but does not burn
//! discs. DiscCraft does the burning: after a build, ChimeraCraftHD writes a
//! small `<name>.disccraft.json` hand-off sheet into the output folder that
//! lists every file and its role, then starts DiscCraft with that sheet (and
//! the folder) so it can pick up where the encoder left off.

use crate::bd::config::BdProject;
use crate::bd::pipeline::BdReport;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
struct HandoffFile<'a> {
    role: &'a str,
    path: &'a str,
    bytes: u64,
    description: &'a str,
}

#[derive(Serialize)]
struct Handoff<'a> {
    format: &'static str,
    version: u32,
    created_by: String,
    action: &'static str,
    project: &'a str,
    disc_name: &'a str,
    output_folder: &'a str,
    width: u32,
    height: u32,
    fps: f64,
    estimated_bytes_per_hour: u64,
    files: Vec<HandoffFile<'a>>,
}

/// Where DiscCraft is installed, if it can be found.
pub fn find_disccraft() -> Option<PathBuf> {
    for var in ["DISCCRAFT_PATH", "MEDIA_ENCODER_DISCCRAFT"] {
        if let Ok(v) = std::env::var(var) {
            let p = PathBuf::from(v.trim());
            if p.exists() {
                return Some(p);
            }
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    let names: &[&str] = if cfg!(windows) {
        &["DiscCraft.exe", "disccraft.exe"]
    } else {
        &["disccraft", "DiscCraft"]
    };
    // Next to this program (both apps unpacked side by side).
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        candidates.push(dir.clone());
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("DiscCraft"));
        }
    }
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                let base = PathBuf::from(base);
                candidates.push(base.join("DiscCraft"));
                candidates.push(base.join("Programs").join("DiscCraft"));
            }
        }
    } else if cfg!(target_os = "macos") {
        let app = PathBuf::from("/Applications/DiscCraft.app");
        if app.exists() {
            return Some(app);
        }
    } else {
        candidates.push(PathBuf::from("/usr/bin"));
        candidates.push(PathBuf::from("/usr/local/bin"));
        if let Ok(home) = std::env::var("HOME") {
            candidates.push(PathBuf::from(home).join(".local/bin"));
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        candidates.extend(std::env::split_paths(&path));
    }
    for dir in candidates {
        for n in names {
            let p = dir.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Write the hand-off sheet next to the built files. Returns its path.
pub fn write_handoff(project: &BdProject, report: &BdReport) -> Result<PathBuf, String> {
    let dir = project.output.output_dir.trim();
    if dir.is_empty() {
        return Err("Pick an output folder first.".into());
    }
    if report.files.is_empty() {
        return Err("Build the authoring files first - there is nothing to burn yet.".into());
    }
    let sheet = Handoff {
        format: "chimeracrafthd-disccraft-handoff",
        version: 1,
        created_by: format!("ChimeraCraftHD {}", env!("CARGO_PKG_VERSION")),
        action: "burn-bluray",
        project: &project.name,
        disc_name: &project.output.disc_name,
        output_folder: dir,
        width: project.video.width,
        height: project.video.height,
        fps: project.video.fps() as f64,
        estimated_bytes_per_hour: project.estimated_bytes_per_hour(),
        files: report
            .files
            .iter()
            .map(|f| HandoffFile {
                role: &f.role,
                path: &f.path,
                bytes: f.bytes,
                description: &f.description,
            })
            .collect(),
    };
    let json = serde_json::to_string_pretty(&sheet).map_err(|e| e.to_string())?;
    let path = Path::new(dir).join(format!("{}.disccraft.json", project.output.base_name));
    std::fs::write(&path, json).map_err(|e| format!("Could not write {}: {}", path.display(), e))?;
    Ok(path)
}

/// Start DiscCraft with the hand-off sheet.
pub fn launch(exe: &Path, handoff: &Path) -> Result<(), String> {
    let folder = handoff.parent().unwrap_or(Path::new("."));
    let result = if cfg!(target_os = "macos") && exe.extension().map(|e| e == "app").unwrap_or(false) {
        std::process::Command::new("open")
            .arg("-a")
            .arg(exe)
            .arg("--args")
            .arg(handoff)
            .spawn()
    } else {
        std::process::Command::new(exe)
            .arg(handoff)
            .current_dir(folder)
            .spawn()
    };
    result
        .map(|_| ())
        .map_err(|e| format!("Could not start DiscCraft ({}): {}", exe.display(), e))
}

/// Open the output folder in the system file browser.
pub fn open_folder(dir: &str) -> Result<(), String> {
    let cmd = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(cmd)
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bd::manifest::OutputFile;

    #[test]
    fn handoff_lists_every_file() {
        let dir = std::env::temp_dir().join(format!("cc-dc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = BdProject::demo();
        p.output.output_dir = dir.to_string_lossy().to_string();
        let report = BdReport {
            ok: true,
            files: vec![OutputFile {
                role: "video".into(),
                path: dir.join("movie.264").to_string_lossy().to_string(),
                bytes: 10,
                description: "H.264".into(),
            }],
            ..Default::default()
        };
        let path = write_handoff(&p, &report).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("burn-bluray"));
        assert!(text.contains("movie.264"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handoff_needs_built_files() {
        let mut p = BdProject::demo();
        p.output.output_dir = std::env::temp_dir().to_string_lossy().to_string();
        assert!(write_handoff(&p, &BdReport::default()).is_err());
    }
}
