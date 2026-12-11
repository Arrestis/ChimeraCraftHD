// A normal window program on Windows. Without this it was a console program:
// a terminal window (with its own taskbar icon) opened next to it, which is
// one reason the program picture seemed to get lost.
#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

use clap::Parser;
use eframe::egui;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2};
use std::collections::HashSet;
use std::sync::mpsc;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Blu-ray authoring engine (typed config, lacing, chapters, PGS,
// manifest/meta, runtime-loaded codec libraries). Additive to the
// existing queue/preset workflow.
mod bd;
mod i18n;
mod bench;
mod dock;
mod panels;
mod muxer;
mod preview;
mod launch;
mod hd_tab;

/// Milliseconds since 1970, for unique temporary file names.
fn unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

// ---------- argument ----------
#[derive(Parser, Debug)]
#[command(name = "ChimeraCraftHD", version)]
struct Args {
    /// Save a picture of the window to this PNG after about 120 frames, then exit.
    #[arg(long)]
    screenshot: Option<PathBuf>,

    /// Open the traditional folder-browser window on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_browse: bool,

    /// Open Export Settings for the first job on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_settings: bool,

    /// Expand the Blu-ray and DVD preset groups on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_presets: bool,

    /// Open Export Settings with Dolby Atmos streaming chosen (for screenshots/tests).
    #[arg(long, hide = true)]
    test_atmos: bool,

    /// Open Export Settings as a DiscCraft disc-split export (for screenshots/tests).
    #[arg(long, hide = true)]
    test_disc: bool,

    /// Open the Splitter / Muxer window on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_splitter: bool,

    /// Open the Splitter / Muxer window in Demux mode on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_demux: bool,

    /// Open the About window on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_about: bool,

    /// Open the Blu-ray Authoring window on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_bd: bool,

    /// Open the Install FFmpeg window on start (for screenshots/tests).
    #[arg(long, hide = true)]
    test_ffmpeg_install: bool,

    /// Start encoding a job on launch to show the live preview (for
    /// screenshots/tests). MEDIA_ENCODER_PREVIEW_SOURCE picks the video;
    /// MEDIA_ENCODER_PREVIEW_WINDOW=1 also opens the larger preview window.
    #[arg(long, hide = true)]
    test_preview: bool,

    /// Speed test: draw for this many seconds in a visible window that
    /// doesn't take focus, print how smooth it was, and exit.
    #[arg(long, hide = true)]
    bench: Option<f32>,

    /// Open on the HD Audio tab, at this screen: encoder, bitstream,
    /// downmix, atmos, player or tool0..tool8 (for screenshots/tests).
    #[arg(long, hide = true)]
    hd: Option<String>,

    /// Files to load into that screen (for screenshots/tests).
    #[arg(long = "hd-file", hide = true)]
    hd_files: Vec<PathBuf>,
}

// ---------- colours ----------
// The person asked for the blue look back, so the whole screen is
// blue in both operating-system modes: dark mode uses the deep
// navy-blue palette of the person's picture (dark blue menu strip
// with pale text, gold focus border), light mode the pale blue
// palette — both fully opaque (see UI_ALPHA), so nothing from behind
// the window shows through. Text stays fully opaque in both.
#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    bg: Color32,
    panel: Color32,
    panel_bright: Color32,
    header_bg: Color32,
    tab_bg: Color32,
    tab_active: Color32,
    border: Color32,
    focus_border: Color32,
    text: Color32,
    muted: Color32,
    faint_line: Color32,
    link: Color32,
    selected_bg: Color32,
    green: Color32,
    pill_bg: Color32,
    title_bg: Color32,
    title_text: Color32,
    title_button_hover: Color32,
    title_button_active: Color32,
    title_border: Color32,
    menubar_text: Color32,
    /// Button fills (darker than the panels they sit on).
    button_bg: Color32,
    button_hover: Color32,
    button_active: Color32,
}

/// Every fill is fully opaque (255): on the retry the person showed a
/// picture where the old 80% see-through panels let writing from
/// behind the window ghost through the interface, so the panels are
/// solid again, like the original window.
const UI_ALPHA: u8 = 255;

/// Kept as the single scaling knob `darkened_blue` applies to fills;
/// the blue palettes below are already the exact on-screen values, so
/// the factor is 1.0 (no further darkening).
const BLUE_AFTER_DARKENING: f32 = 1.0;

fn darkened_blue(c: Color32) -> Color32 {
    let scaled = |v: u8| (v as f32 * BLUE_AFTER_DARKENING).round() as u8;
    Color32::from_rgba_unmultiplied(scaled(c.r()), scaled(c.g()), scaled(c.b()), c.a())
}

fn translucent(c: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), UI_ALPHA)
}

/// Apply the single `BLUE_AFTER_DARKENING` factor (now 1.0) and the
/// UI opacity (now fully opaque) to the dark blue palette's fills: large-area
/// fills (panels, headers, tabs, buttons, title bar, lines) go
/// through this helper; text colours stay unchanged and solid.
fn with_ui_transparency(mut pal: Palette) -> Palette {
    pal.bg = translucent(darkened_blue(pal.bg));
    pal.panel = translucent(darkened_blue(pal.panel));
    pal.panel_bright = translucent(darkened_blue(pal.panel_bright));
    pal.header_bg = translucent(darkened_blue(pal.header_bg));
    pal.tab_bg = translucent(darkened_blue(pal.tab_bg));
    pal.tab_active = translucent(darkened_blue(pal.tab_active));
    pal.border = darkened_blue(pal.border);
    pal.faint_line = darkened_blue(pal.faint_line);
    pal.selected_bg = translucent(darkened_blue(pal.selected_bg));
    pal.pill_bg = translucent(darkened_blue(pal.pill_bg));
    pal.title_bg = translucent(darkened_blue(pal.title_bg));
    pal.title_button_hover = translucent(darkened_blue(pal.title_button_hover));
    pal.title_button_active = translucent(darkened_blue(pal.title_button_active));
    pal.title_border = darkened_blue(pal.title_border);
    pal.button_bg = translucent(darkened_blue(pal.button_bg));
    pal.button_hover = translucent(darkened_blue(pal.button_hover));
    pal.button_active = translucent(darkened_blue(pal.button_active));
    pal
}

/// Apply only the UI opacity (now fully opaque, no darkening) to a
/// palette's fills: the OS light look is already pale. Text colours
/// stay solid.
fn at_ui_alpha(mut pal: Palette) -> Palette {
    pal.bg = translucent(pal.bg);
    pal.panel = translucent(pal.panel);
    pal.panel_bright = translucent(pal.panel_bright);
    pal.header_bg = translucent(pal.header_bg);
    pal.tab_bg = translucent(pal.tab_bg);
    pal.tab_active = translucent(pal.tab_active);
    pal.selected_bg = translucent(pal.selected_bg);
    pal.pill_bg = translucent(pal.pill_bg);
    pal.title_bg = translucent(pal.title_bg);
    pal.title_button_hover = translucent(pal.title_button_hover);
    pal.title_button_active = translucent(pal.title_button_active);
    pal.button_bg = translucent(pal.button_bg);
    pal.button_hover = translucent(pal.button_hover);
    pal.button_active = translucent(pal.button_active);
    pal
}

fn dark_palette() -> Palette {
    // The person's blue look (their attached picture): deep navy
    // panels (#001c36 body, near-black-blue headers and menu strip,
    // pale blue-white text). Every fill is fully opaque (see
    // UI_ALPHA) so nothing shows through from behind the window.
    // The focused panel keeps the original's gold border and the
    // queue links their gold colour, so they stand out on the blue.
    with_ui_transparency(Palette {
        dark: true,
        bg: Color32::from_rgb(0x00, 0x18, 0x2e),
        panel: Color32::from_rgb(0x00, 0x1c, 0x36),
        panel_bright: Color32::from_rgb(0x03, 0x2a, 0x47),
        header_bg: Color32::from_rgb(0x00, 0x12, 0x24),
        tab_bg: Color32::from_rgb(0x00, 0x0d, 0x1c),
        tab_active: Color32::from_rgb(0x03, 0x2f, 0x52),
        border: Color32::from_rgb(0x00, 0x08, 0x14),
        // The gold border around the focused panel in the capture.
        focus_border: Color32::from_rgb(0xb8, 0x8a, 0x1e),
        text: Color32::from_rgb(0xd9, 0xe8, 0xf4),
        muted: Color32::from_rgb(0x8f, 0xad, 0xc4),
        faint_line: Color32::from_rgb(0x05, 0x30, 0x4e),
        // Gold queue links, as in the capture.
        link: Color32::from_rgb(0xd9, 0xa4, 0x41),
        selected_bg: Color32::from_rgb(0x06, 0x40, 0x6b),
        green: Color32::from_rgb(0x3f, 0xa8, 0x4e),
        pill_bg: Color32::from_rgb(0x05, 0x30, 0x4e),
        // Dark blue menu strip with pale text, like the blue picture.
        title_bg: Color32::from_rgb(0x00, 0x0d, 0x1c),
        title_text: Color32::from_rgb(0xe8, 0xf2, 0xfa),
        title_button_hover: Color32::from_rgb(0x06, 0x30, 0x4e),
        title_button_active: Color32::from_rgb(0x0a, 0x44, 0x68),
        title_border: Color32::from_rgb(0x06, 0x30, 0x4e),
        menubar_text: Color32::from_rgb(0xe8, 0xf2, 0xfa),
        // Buttons darker than the panels, lighter on hover/press.
        button_bg: Color32::from_rgb(0x00, 0x14, 0x28),
        button_hover: Color32::from_rgb(0x05, 0x35, 0x59),
        button_active: Color32::from_rgb(0x08, 0x47, 0x73),
    })
}

fn light_palette() -> Palette {
    // The operating system's light scheme, still blue: pale blue
    // panels, dark blue text, and a pale blue menu bar, so the whole
    // screen follows a light Windows/macOS setting while staying in
    // the blue family. Every fill is fully opaque (see
    // `at_ui_alpha`); text stays solid. The focused-panel border and
    // links keep the original's gold, darkened enough to read on
    // pale panels.
    at_ui_alpha(Palette {
        dark: false,
        bg: Color32::from_rgb(0xdc, 0xeb, 0xf5),
        panel: Color32::from_rgb(0xea, 0xf3, 0xfa),
        panel_bright: Color32::from_rgb(0xf7, 0xfb, 0xff),
        header_bg: Color32::from_rgb(0xcb, 0xdf, 0xf0),
        tab_bg: Color32::from_rgb(0xbf, 0xd8, 0xec),
        tab_active: Color32::from_rgb(0xa9, 0xca, 0xe2),
        border: Color32::from_rgb(0x6e, 0x93, 0xb4),
        focus_border: Color32::from_rgb(0xa6, 0x7c, 0x00),
        text: Color32::from_rgb(0x10, 0x2a, 0x3f),
        muted: Color32::from_rgb(0x4a, 0x68, 0x82),
        faint_line: Color32::from_rgb(0xb9, 0xd2, 0xe6),
        link: Color32::from_rgb(0x7a, 0x52, 0x00),
        selected_bg: Color32::from_rgb(0xa9, 0xcc, 0xe8),
        green: Color32::from_rgb(0x0f, 0x7a, 0x3d),
        pill_bg: Color32::from_rgb(0xc7, 0xdd, 0xf0),
        // Pale blue menu bar with dark blue text.
        title_bg: Color32::from_rgb(0xd6, 0xe8, 0xf5),
        title_text: Color32::from_rgb(0x10, 0x2a, 0x3f),
        title_button_hover: Color32::from_rgb(0xbf, 0xd8, 0xec),
        title_button_active: Color32::from_rgb(0x9f, 0xc2, 0xde),
        title_border: Color32::from_rgb(0x6e, 0x93, 0xb4),
        menubar_text: Color32::from_rgb(0x10, 0x2a, 0x3f),
        // Buttons darker than the pale panels in light mode too.
        button_bg: Color32::from_rgb(0xb9, 0xd4, 0xea),
        button_hover: Color32::from_rgb(0x9f, 0xc2, 0xde),
        button_active: Color32::from_rgb(0x7f, 0xaf, 0xdb),
    })
}

/// egui visuals matching the TARDIS-blue palette, so dialogs, popups,
/// combo boxes and scrollbars are blue too — not just the custom panels.
fn tardis_visuals(pal: &Palette) -> egui::Visuals {
    let mut v = if pal.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = pal.bg;
    v.window_fill = pal.panel;
    v.faint_bg_color = pal.panel_bright;
    v.extreme_bg_color = pal.tab_bg;
    v.code_bg_color = pal.tab_bg;
    v.hyperlink_color = pal.link;
    v.selection.bg_fill = pal.selected_bg;
    v.selection.stroke = Stroke::new(1.0, pal.focus_border);
    v.widgets.inactive.bg_fill = pal.button_bg;
    v.widgets.inactive.weak_bg_fill = pal.button_bg;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
    v.widgets.hovered.bg_fill = pal.button_hover;
    v.widgets.hovered.weak_bg_fill = pal.button_hover;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.focus_border);
    v.widgets.active.bg_fill = pal.button_active;
    v.widgets.active.weak_bg_fill = pal.button_active;
    v.widgets.active.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal.focus_border);
    v.widgets.open.bg_fill = pal.button_hover;
    v.widgets.open.weak_bg_fill = pal.button_bg;
    v.widgets.open.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.open.bg_stroke = Stroke::new(1.0, pal.focus_border);
    v.widgets.noninteractive.bg_fill = pal.tab_bg;
    v.widgets.noninteractive.weak_bg_fill = pal.tab_bg;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
    v.override_text_color = Some(pal.text);
    v.window_stroke = Stroke::new(1.0, pal.focus_border);
    v
}

fn palette_for_dark(dark: bool) -> Palette {
    if dark {
        dark_palette()
    } else {
        light_palette()
    }
}

/// Windows app theme, read live from the registry the person asked the
/// app to follow: `AppsUseLightTheme` under the Personalize key
/// (1 = light apps, 0 = dark apps), falling back to the Windows
/// system theme value. Cached for half a second so the many palette
/// lookups in a frame do not thrash the registry, but a flip in
/// Windows Settings is picked up almost immediately (update() also
/// asks for a repaint every half second while idle).
#[cfg(target_os = "windows")]
fn windows_apps_use_light_theme() -> Option<bool> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: std::sync::OnceLock<Mutex<(Instant, Option<bool>)>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        Mutex::new((Instant::now() - Duration::from_secs(60), None))
    });
    let mut cached = cache.lock().ok()?;
    if cached.0.elapsed() < Duration::from_millis(500) {
        return cached.1;
    }
    let value = windows_theme_value("AppsUseLightTheme")
        .or_else(|| windows_theme_value("SystemUsesLightTheme"));
    *cached = (Instant::now(), value);
    value
}

/// One DWORD from HKCU\Software\Microsoft\Windows\CurrentVersion\
/// Themes\Personalize, via advapi32 (no extra crate needed).
#[cfg(target_os = "windows")]
fn windows_theme_value(name: &str) -> Option<bool> {
    unsafe {
        type Hkey = *mut std::ffi::c_void;
        extern "system" {
            fn RegOpenKeyExW(
                h_key: Hkey,
                sub_key: *const u16,
                options: u32,
                sam_desired: u32,
                result: *mut Hkey,
            ) -> i32;
            fn RegQueryValueExW(
                h_key: Hkey,
                value_name: *const u16,
                reserved: *const u16,
                kind: *mut u32,
                data: *mut u8,
                size: *mut u32,
            ) -> i32;
            fn RegCloseKey(h_key: Hkey) -> i32;
        }
        const HKEY_CURRENT_USER: Hkey = 0x8000_0001_usize as Hkey;
        const KEY_QUERY_VALUE: u32 = 0x0001;
        const ERROR_SUCCESS: i32 = 0;
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let value_name = wide(name);
        let mut h_key: Hkey = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut h_key,
        ) != ERROR_SUCCESS
            || h_key.is_null()
        {
            return None;
        }
        let mut data = [0u8; 4];
        let mut size: u32 = 4;
        let mut kind: u32 = 0;
        let status = RegQueryValueExW(
            h_key,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            data.as_mut_ptr(),
            &mut size,
        );
        let _ = RegCloseKey(h_key);
        if status != ERROR_SUCCESS || size < 4 {
            return None;
        }
        Some(u32::from_le_bytes(data) != 0)
    }
}

// The palette follows the operating system's light/dark setting, live:
// on Windows that is the app theme in the registry (the setting the
// person asked the app to adjust with); elsewhere it is eframe's
// system theme (follow_system_theme in main(), which also puts the
// choice into the visuals' dark_mode before the first frame and on
// every Windows theme change).
fn active_palette(ctx: &egui::Context) -> Palette {
    // Optional override for previews: MEDIA_ENCODER_THEME=light|dark.
    // Unset (the normal case) follows the operating system / Windows.
    if let Ok(v) = std::env::var("MEDIA_ENCODER_THEME") {
        match v.trim().to_ascii_lowercase().as_str() {
            "light" => return light_palette(),
            "dark" => return dark_palette(),
            _ => {}
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(light) = windows_apps_use_light_theme() {
        return palette_for_dark(!light);
    }
    palette_for_dark(ctx.style().visuals.dark_mode)
}

// ---------- data ----------
#[derive(Clone, Debug)]
struct Job {
    source: String,
    format: String,
    preset: String,
    output: String,
    status: String,
    width: u32,
    height: u32,
    fps: String,
    bitrate_kbps: u32,
    export_video: bool,
    export_audio: bool,
    /// Video quality mode: Highest/High/Medium/Low Quality (VBR), Match Source,
    /// Target Bitrate (1-Pass) or Target Bitrate (2-Pass).
    quality: String,
    /// Audio codec label, e.g. "AAC", "AC-3 (Dolby Digital)", "FLAC Lossless".
    audio_codec: String,
    /// Audio channels label: "Mono", "Stereo (2.0)", "5.1 Surround", "7.1 Surround".
    audio_channels: String,
    audio_bitrate_kbps: u32,
    audio_sample_rate: u32,
    /// Splitting: "Single file (no split)", "Split to fit disc size" or
    /// "Split into equal parts".
    split_mode: String,
    /// Disc capacity label used by "Split to fit disc size" (see
    /// DISC_TARGETS, e.g. "DVD-9 (8.5 GB)").
    split_disc: String,
    /// Number of parts used by "Split into equal parts".
    split_parts: u32,
    /// Segment length in seconds, worked out when encoding starts from
    /// split_mode/split_disc/split_parts and the probed duration.
    /// 0 = no split (single output file).
    split_seconds: f32,
    /// Authoring export: "None", "Adobe Encore" or "DiscCraft". When set,
    /// video and audio are encoded as separate matching files (plus a
    /// notes/manifest text file) for import into an authoring program.
    authoring_export: String,
    /// Encode the picture on the graphics card (GPU) when the installed
    /// ffmpeg offers a hardware encoder for this job's format; the
    /// regular processor is used automatically when it does not, or if
    /// the graphics-card encode fails for any reason.
    use_gpu: bool,
    /// Which graphics-card family to prefer: "Auto", "NVIDIA (NVENC)",
    /// "Intel (Quick Sync)", "AMD (AMF)", "Apple (VideoToolbox)" or
    /// "Linux (VAAPI)" (see GPU_ENGINES).
    gpu_engine: String,
}

/// Graphics-card choices offered in Export Settings and applied to new
/// jobs from the Queue toolbar's "Use GPU" tick-box.
const GPU_ENGINES: [&str; 6] = [
    "Auto",
    "NVIDIA (NVENC)",
    "Intel (Quick Sync)",
    "AMD (AMF)",
    "Apple (VideoToolbox)",
    "Linux (VAAPI)",
];

/// Every hardware video encoder name this app knows how to drive.
/// Detection is by name in `ffmpeg -encoders`, so a build of ffmpeg
/// without a given accelerator simply never offers it.
const HW_ENCODER_NAMES: [&str; 17] = [
    "h264_nvenc",
    "hevc_nvenc",
    "av1_nvenc",
    "h264_qsv",
    "hevc_qsv",
    "av1_qsv",
    "vp9_qsv",
    "h264_amf",
    "hevc_amf",
    "av1_amf",
    "h264_videotoolbox",
    "hevc_videotoolbox",
    "av1_videotoolbox",
    "prores_videotoolbox",
    "h264_vaapi",
    "hevc_vaapi",
    "av1_vaapi",
];

/// What the app found on this PC at start-up: hardware encoders the
/// installed ffmpeg lists, and a friendly name for the graphics card
/// (best effort; falls back to the encoder family name).
#[derive(Clone, Debug, Default)]
struct GpuInfo {
    name: String,
    encoders: Vec<String>,
}

impl GpuInfo {
    fn has(&self, encoder: &str) -> bool {
        self.encoders.iter().any(|e| e == encoder)
    }

    /// Short family label for an encoder name, e.g. "NVIDIA NVENC".
    fn family_label(encoder: &str) -> &'static str {
        if encoder.ends_with("_nvenc") {
            "NVIDIA NVENC"
        } else if encoder.ends_with("_qsv") {
            "Intel Quick Sync"
        } else if encoder.ends_with("_amf") {
            "AMD AMF"
        } else if encoder.ends_with("_videotoolbox") {
            "Apple VideoToolbox"
        } else if encoder.ends_with("_vaapi") {
            "Linux VAAPI"
        } else {
            "graphics card"
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
enum RowKind {
    Group,
    Preset,
    Leaf,
}

#[derive(Clone, Debug)]
struct PresetRow {
    name: String,
    format: String,
    frame_size: String,
    frame_rate: String,
    bitrate: String,
    level: u8,
    kind: RowKind,
    expanded: bool,
    user_owned: bool,
    /// Quality / audio settings carried by this preset (empty/0 = none set).
    quality: String,
    audio_codec: String,
    audio_channels: String,
    audio_bitrate_kbps: u32,
    audio_sample_rate: u32,
    /// Splitting/authoring carried by disc presets (see Job).
    split_mode: String,
    split_disc: String,
    split_parts: u32,
    authoring_export: String,
}

#[derive(Clone, Debug)]
struct WatchFolder {
    folder: String,
    format: String,
    preset: String,
    output_folder: String,
}

/// One path-mapping rule: paths starting with `from` are rewritten to
/// start with `to` instead. `scope` is one of PATH_SCOPES.
#[derive(Clone, Debug)]
struct PathMapping {
    from: String,
    to: String,
    scope: String,
    enabled: bool,
}

const PATH_SCOPES: [&str; 3] = [
    "Source and output",
    "Source files only",
    "Output files only",
];

/// Rewrite `path` with the longest matching enabled rule for its kind
/// (source files when `for_output` is false, output files when true).
/// Matching is case-insensitive and must end at a folder boundary, so
/// `D:\Videos` does not rewrite `D:\VideosOld\clip.mp4`.
fn map_path_with_rules(path: &str, mappings: &[PathMapping], for_output: bool) -> String {
    let norm = path.trim().replace('/', "\\");
    let lower = norm.to_lowercase();
    let mut best: Option<(usize, &PathMapping)> = None;
    for rule in mappings.iter().filter(|r| r.enabled) {
        let scope_ok = rule.scope == "Source and output"
            || (for_output && rule.scope == "Output files only")
            || (!for_output && rule.scope == "Source files only");
        if !scope_ok {
            continue;
        }
        let from = rule.from.trim().replace('/', "\\");
        let from_key = from.trim_end_matches('\\').to_lowercase();
        if from_key.is_empty() {
            continue;
        }
        let hits = lower == from_key || lower.starts_with(&format!("{}\\", from_key));
        if hits {
            let len = from_key.len();
            if best.map(|(l, _)| len > l).unwrap_or(true) {
                best = Some((len, rule));
            }
        }
    }
    match best {
        None => path.to_string(),
        Some((len, rule)) => {
            let to = rule.to.trim().replace('/', "\\");
            let to = to.trim_end_matches('\\').to_string();
            if to.is_empty() {
                return path.to_string();
            }
            // remainder keeps its original case and leading separator
            let rest = if norm.len() > len { &norm[len..] } else { "" };
            format!("{}{}", to, rest)
        }
    }
}

enum EncodeMsg {
    Progress(f32),
    /// A plain-English note for the Encoding panel (e.g. that the
    /// graphics card could not be used, so the regular processor is
    /// finishing this file instead).
    Note(String),
    Finished(bool),
}

/// Messages from a Splitter/Muxer run: progress plus a plain-English
/// result (the parts written, or why it could not be done).
enum SplitMsg {
    Progress(f32),
    Done(bool, String),
}

#[derive(Clone, Debug)]
struct FoundFile {
    path: PathBuf,
    name: String,
    folder: String,
    size: u64,
    modified: String,
}

enum SearchMsg {
    Batch(Vec<FoundFile>),
    Done { truncated: bool },
    Failed(String),
}

/// One finished Browse-window folder scan, sent back from the
/// background thread. `gen` identifies the request it belongs to so a
/// slow scan of a folder the person has already left can be ignored.
struct BrowseMsg {
    gen: u64,
    folders: Vec<PathBuf>,
    files: Vec<FoundFile>,
    error: String,
    truncated: bool,
}

/// Most entries the Browse scan will look at in one folder. Folders
/// with more than this (a drive root, a downloads dump) still open
/// instantly — the scan just stops and says so in the window.
const MAX_BROWSE_SCAN: usize = 10_000;

/// Scan one folder for the Browse window. Runs on a background thread
/// (see `refresh_browse_listing`), so a slow, huge or network folder
/// can never freeze the screen. The name filter is deliberately NOT
/// applied here — the window filters by name itself each frame, so
/// typing in the filter box never triggers another disk scan.
fn scan_browse_folder(current: String, kind: usize, gen: u64) -> BrowseMsg {
    let done = |folders, files, error, truncated| BrowseMsg {
        gen,
        folders,
        files,
        error,
        truncated,
    };
    if current.trim().is_empty() {
        // "This PC" drives view.
        return done(list_drives(), Vec::new(), String::new(), false);
    }
    let root = PathBuf::from(current.trim());
    if !root.is_dir() {
        return done(
            Vec::new(),
            Vec::new(),
            format!(
                "That folder does not exist or can't be opened: {}",
                root.to_string_lossy()
            ),
            false,
        );
    }
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        Err(err) => {
            return done(
                Vec::new(),
                Vec::new(),
                format!("Couldn't open that folder: {}", err),
                false,
            );
        }
    };
    let mut folders: Vec<PathBuf> = Vec::new();
    let mut files: Vec<FoundFile> = Vec::new();
    let mut scanned = 0usize;
    let mut truncated = false;
    for entry in entries.flatten() {
        scanned += 1;
        if scanned > MAX_BROWSE_SCAN {
            truncated = true;
            break;
        }
        let path = entry.path();
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        // DirEntry::file_type comes from the directory listing itself,
        // so classifying an entry costs no extra disk access. The old
        // code called path.is_dir()/is_file() per entry, one stat()
        // each (following links), which is what made big folders lag.
        // Only links need the follow-up check.
        let ft = entry.file_type().ok();
        let is_dir = match ft {
            Some(ft) if ft.is_dir() => true,
            Some(ft) if ft.is_file() => false,
            _ => path.is_dir(),
        };
        if is_dir {
            folders.push(path);
        } else if kind_matches(&path, kind) {
            let (size, modified) = match entry.metadata() {
                Ok(md) => (
                    md.len(),
                    md.modified().map(fmt_modified).unwrap_or_default(),
                ),
                Err(_) => (0, String::new()),
            };
            files.push(FoundFile {
                folder: root.to_string_lossy().to_string(),
                path,
                name,
                size,
                modified,
            });
        }
    }
    let by_name = |a: &PathBuf, b: &PathBuf| {
        a.file_name()
            .map(|s| s.to_string_lossy().to_lowercase())
            .cmp(&b.file_name().map(|s| s.to_string_lossy().to_lowercase()))
    };
    folders.sort_by(by_name);
    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    done(folders, files, String::new(), truncated)
}

const SEARCH_KINDS: [&str; 5] = [
    "All media files",
    "Video only",
    "Audio only",
    "Images only",
    "All files",
];

fn home_dir() -> PathBuf {
    if let Ok(p) = std::env::var("USERPROFILE") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    if let Ok(p) = std::env::var("HOME") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    PathBuf::from(".")
}

fn special_folder(name: &str) -> PathBuf {
    home_dir().join(name)
}

fn default_search_folder() -> String {
    for name in ["Videos", "Documents", "Downloads", "Desktop"] {
        let p = special_folder(name);
        if p.is_dir() {
            return p.to_string_lossy().to_string();
        }
    }
    home_dir().to_string_lossy().to_string()
}

/// 0 = video, 1 = audio, 2 = image, 3 = other
fn extension_category(path: &Path) -> u8 {
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let video = [
        "mp4", "mov", "mkv", "avi", "wmv", "flv", "f4v", "mpg", "mpeg", "m2ts", "mts", "m4v",
        "m2v", "webm", "3gp", "ts", "vob", "rmvb",
    ];
    let audio = [
        "mp3", "wav", "aac", "m4a", "flac", "ogg", "opus", "aif", "aiff", "wma", "mid", "midi",
    ];
    let image = [
        "png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "dpx", "tga", "webp", "svg",
    ];
    if video.contains(&ext.as_str()) {
        0
    } else if audio.contains(&ext.as_str()) {
        1
    } else if image.contains(&ext.as_str()) {
        2
    } else {
        3
    }
}

fn kind_matches(path: &Path, kind: usize) -> bool {
    let cat = extension_category(path);
    match kind {
        1 => cat == 0,
        2 => cat == 1,
        3 => cat == 2,
        4 => true,
        _ => cat != 3,
    }
}

fn fmt_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn fmt_modified(t: SystemTime) -> String {
    let Ok(dur) = t.duration_since(UNIX_EPOCH) else {
        return String::new();
    };
    let secs = dur.as_secs() as i64;
    let days = secs.div_euclid(86400);
    let tod = secs.rem_euclid(86400);
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        y,
        m,
        d,
        tod / 3600,
        (tod % 3600) / 60
    )
}

// Windows logical-drive bitmask, answered by the OS from its own
// table without touching any drive.
#[cfg(target_os = "windows")]
extern "system" {
    fn GetLogicalDrives() -> u32;
}

/// Drives on this computer (Windows: C:\, D:\, ...), for the "This PC" view.
///
/// Uses the `GetLogicalDrives` bitmask on Windows. The old version
/// probed every letter A:..Z: with `exists()` — touching an empty
/// card reader, a floppy drive or a disconnected network drive that
/// way can stall for many seconds, and because the Browse window
/// called this on every frame the whole app looked frozen.
fn list_drives() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mask = unsafe { GetLogicalDrives() };
        let mut drives = Vec::new();
        for (i, letter) in (b'A'..=b'Z').enumerate() {
            if mask & (1u32 << i) != 0 {
                drives.push(PathBuf::from(format!("{}:\\", letter as char)));
            }
        }
        if drives.is_empty() {
            drives.push(home_dir());
        }
        return drives;
    }
    #[allow(unreachable_code)]
    vec![home_dir()]
}

/// Quick folders offered in the Browse window, computed once when the
/// window opens (the old code re-checked each folder with `is_dir()`
/// on every frame).
fn browse_quick_folders() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in ["Home", "Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"] {
        let path = if name == "Home" {
            home_dir()
        } else {
            special_folder(name)
        };
        if path.is_dir() {
            out.push((name.to_string(), path.to_string_lossy().to_string()));
        }
    }
    out
}

/// Ancestor chain of a folder, root first, e.g. [C:\, C:\Videos, C:\Videos\Clips].
fn path_ancestors_list(current: &str) -> Vec<PathBuf> {
    if current.trim().is_empty() {
        return Vec::new();
    }
    let p = PathBuf::from(current);
    let mut chain: Vec<PathBuf> = Vec::new();
    let mut cur: Option<&Path> = Some(p.as_path());
    while let Some(c) = cur {
        if c.as_os_str().is_empty() {
            break;
        }
        chain.push(c.to_path_buf());
        cur = c.parent();
    }
    chain.reverse();
    chain
}

fn draw_folder_icon(painter: &egui::Painter, center: egui::Pos2) {
    let body = Rect::from_min_size(
        egui::pos2(center.x - 9.0, center.y - 5.0),
        Vec2::new(19.0, 13.0),
    );
    let tab = Rect::from_min_size(egui::pos2(center.x - 9.0, center.y - 9.0), Vec2::new(9.0, 5.0));
    let fill = Color32::from_rgb(0xdc, 0xb1, 0x4a);
    painter.rect_filled(tab, 1.0, fill);
    painter.rect_filled(body, 1.5, fill);
    // Folder outline was brown-yellow; yellow outlines are black now.
    painter.rect_stroke(body, 1.5, Stroke::new(1.0, Color32::BLACK));
}

fn draw_file_icon(painter: &egui::Painter, center: egui::Pos2, path: &Path, pal: &Palette) {
    let page = Rect::from_min_size(
        egui::pos2(center.x - 6.5, center.y - 8.0),
        Vec2::new(13.0, 16.0),
    );
    let page_fill = if pal.dark {
        Color32::from_rgb(0xd8, 0xd8, 0xd8)
    } else {
        Color32::from_rgb(0xff, 0xff, 0xff)
    };
    painter.rect_filled(page, 1.5, page_fill);
    painter.rect_stroke(page, 1.5, Stroke::new(1.0, pal.muted));
    let band = match extension_category(path) {
        0 => Color32::from_rgb(0x5b, 0x8d, 0xd9), // video = blue
        1 => pal.green, // audio = green
        2 => Color32::from_rgb(0xb0, 0x7a, 0xc8), // image = purple
        _ => Color32::from_rgb(0x8a, 0x8a, 0x8a),
    };
    painter.rect_filled(
        Rect::from_min_size(page.min, Vec2::new(13.0, 4.5)),
        1.5,
        band,
    );
}

fn run_file_search(
    root: PathBuf,
    query: String,
    kind: usize,
    recursive: bool,
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<SearchMsg>,
) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    if !root.exists() {
        let _ = tx.send(SearchMsg::Failed(format!(
            "That folder does not exist: {}",
            root.to_string_lossy()
        )));
        return;
    }
    let q = query.trim().to_lowercase();
    let mut batch: Vec<FoundFile> = Vec::new();
    let mut found: usize = 0;
    let mut truncated = false;
    let mut check_file = |path: &Path, batch: &mut Vec<FoundFile>, found: &mut usize| {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if !q.is_empty() && !name.to_lowercase().contains(&q) {
            return;
        }
        if !kind_matches(path, kind) {
            return;
        }
        let (size, modified) = match std::fs::metadata(path) {
            Ok(md) => (
                md.len(),
                md.modified().map(fmt_modified).unwrap_or_default(),
            ),
            Err(_) => (0, String::new()),
        };
        let folder = path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        batch.push(FoundFile {
            path: path.to_path_buf(),
            name,
            folder,
            size,
            modified,
        });
        *found += 1;
    };

    if root.is_file() {
        check_file(&root, &mut batch, &mut found);
    } else {
        let mut stack: Vec<PathBuf> = vec![root];
        'outer: while let Some(dir) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let entries = match std::fs::read_dir(&dir) {
                Ok(e) => e,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if recursive {
                        stack.push(path);
                    }
                } else if path.is_file() {
                    check_file(&path, &mut batch, &mut found);
                    if batch.len() >= 200 {
                        let to_send = std::mem::take(&mut batch);
                        if tx.send(SearchMsg::Batch(to_send)).is_err() {
                            return;
                        }
                    }
                    if found >= 5000 {
                        truncated = true;
                        break 'outer;
                    }
                }
            }
        }
    }
    if !batch.is_empty() {
        let _ = tx.send(SearchMsg::Batch(batch));
    }
    if !cancel.load(Ordering::Relaxed) {
        let _ = tx.send(SearchMsg::Done { truncated });
    }
}

const FORMATS: [&str; 34] = [
    "H.264 (Legacy)",
    "H.264",
    "Atmos MP4 (E-AC-3 JOC)",
    "Atmos MKV (TrueHD)",
    "H.265 (HEVC)",
    "H.265 (HEVC) in MKV",
    "MKV (Matroska)",
    "AV1",
    "WebM (VP9)",
    "MPEG-4",
    "Apple ProRes",
    "DNxHR (MOV)",
    "MPEG-2 DVD",
    "MPEG-2 Broadcast",
    "M2V (MPEG-2 Video)",
    "Blu-ray",
    "Blu-ray UHD 4K",
    "AVCHD",
    "MTS (AVCHD)",
    "M2TS Transport Stream",
    "MP3 Audio",
    "AAC Audio",
    "FLAC Audio (Lossless)",
    "WAV Audio",
    "AIFF Audio",
    "Ogg Vorbis Audio",
    "Opus Audio",
    "AC-3 Audio",
    "DTS Audio",
    "GIF",
    "PNG Sequence",
    "JPEG Sequence",
    "TIFF Sequence",
    "DPX Sequence",
];

const QUALITY_MODES: [&str; 8] = [
    "Highest Quality (VBR)",
    "High Quality (VBR)",
    "Medium Quality (VBR)",
    "Low Quality (VBR)",
    "Match Source",
    "Target Bitrate (1-Pass)",
    "Target Bitrate (2-Pass)",
    // Keep the sound and picture exactly as they are — only the
    // container changes (e.g. remux a camera .mts to .mkv/.mp4).
    "Stream Copy (No Re-encode)",
];

/// True when this quality choice copies the source streams unchanged
/// (a remux), instead of encoding them again.
fn is_stream_copy_quality(quality: &str) -> bool {
    let q = quality.to_lowercase();
    q.contains("stream copy") || q.contains("no re-encode")
}

const AUDIO_CODECS: [&str; 18] = [
    "Copy from source (unchanged)",
    "AAC",
    "Dolby Atmos (E-AC-3 JOC)",
    "Dolby Atmos (TrueHD, copy from source)",
    "Dolby Atmos (AC-3 core, copy from source)",
    "MP3",
    "AC-3 (Dolby Digital)",
    "DTS",
    "DTS-HD Master Audio (copy from source)",
    "TrueHD Lossless (copy from source)",
    "LPCM Lossless (Blu-ray)",
    "FLAC Lossless",
    "WAV PCM 24-bit",
    "WAV PCM 16-bit",
    "AIFF PCM",
    "Ogg Vorbis",
    "Opus",
    "MPEG Audio (MP2)",
];

const AUDIO_CHANNEL_CHOICES: [&str; 8] = [
    "Mono",
    "Stereo (2.0)",
    "5.1 Surround",
    "7.1 Surround",
    "Atmos 5.1.2",
    "Atmos 5.1.4",
    "Atmos 7.1.4",
    "Atmos 9.1.6",
];

/// ffmpeg channel-layout name for an Atmos choice, e.g. "5.1.4"
/// (bed channels first, then the height channels).
fn atmos_layout(channels: &str) -> Option<&'static str> {
    if channels.contains("9.1.6") {
        Some("9.1.6")
    } else if channels.contains("7.1.4") {
        Some("7.1.4")
    } else if channels.contains("7.1.2") {
        Some("7.1.2")
    } else if channels.contains("5.1.4") {
        Some("5.1.4")
    } else if channels.contains("5.1.2") {
        Some("5.1.2")
    } else {
        None
    }
}

fn is_dolby_atmos_codec(codec: &str) -> bool {
    codec.to_lowercase().contains("dolby atmos")
}

fn is_atmos_joc_codec(codec: &str) -> bool {
    let c = codec.to_lowercase();
    c.contains("dolby atmos") && (c.contains("e-ac-3") || c.contains("joc"))
}

const AUDIO_RATES: [u32; 4] = [44100, 48000, 96000, 192000];

fn channel_count(channels: &str) -> u32 {
    // For Atmos choices this is the bed channel count (the encoded
    // channels); the height objects travel as metadata on top of the bed.
    if let Some(layout) = atmos_layout(channels) {
        return match layout {
            "9.1.6" => 10,
            "7.1.4" | "7.1.2" => 8,
            _ => 6,
        };
    }
    if channels.contains("7.1") {
        8
    } else if channels.contains("5.1") {
        6
    } else if channels.contains("Mono") {
        1
    } else {
        2
    }
}

/// Sensible default audio for a format, used when a job is created from the
/// format list (presets carry their own audio and override this).
fn default_audio_for_format(format: &str) -> (String, String, u32, u32) {
    let f = format.to_lowercase();
    if f.contains("atmos") && f.contains("mkv") {
        ("Dolby Atmos (TrueHD, copy from source)".into(), "Atmos 7.1.4".into(), 0, 48000)
    } else if f.contains("atmos") {
        ("Dolby Atmos (E-AC-3 JOC)".into(), "Atmos 5.1.4".into(), 768, 48000)
    } else if f.contains("blu-ray uhd") || f.contains("uhd") {
        ("TrueHD Lossless (copy from source)".into(), "5.1 Surround".into(), 0, 48000)
    } else if f.contains("m2v") {
        // .m2v is a video-only MPEG-2 elementary stream: it has no
        // sound track at all. The returned values are only placeholders
        // for the (dropped) audio controls; encodes always pass -an.
        ("AAC".into(), "Stereo (2.0)".into(), 0, 48000)
    } else if f.contains("m2ts") {
        // Blu-ray-style transport stream files (.m2ts).
        ("AC-3 (Dolby Digital)".into(), "5.1 Surround".into(), 640, 48000)
    } else if f.contains("mts") {
        // Camera AVCHD files (.mts): AC-3 surround is what players and
        // cameras most commonly carry in this container.
        ("AC-3 (Dolby Digital)".into(), "5.1 Surround".into(), 384, 48000)
    } else if f.contains("blu-ray") || f.contains("avchd") {
        ("LPCM Lossless (Blu-ray)".into(), "5.1 Surround".into(), 0, 48000)
    } else if f.contains("dvd") {
        ("AC-3 (Dolby Digital)".into(), "5.1 Surround".into(), 448, 48000)
    } else if f.contains("mp3") {
        ("MP3".into(), "Stereo (2.0)".into(), 320, 48000)
    } else if f.contains("aac") {
        ("AAC".into(), "Stereo (2.0)".into(), 320, 48000)
    } else if f.contains("flac") {
        ("FLAC Lossless".into(), "Stereo (2.0)".into(), 0, 48000)
    } else if f.contains("wav") {
        ("WAV PCM 24-bit".into(), "Stereo (2.0)".into(), 0, 48000)
    } else if f.contains("aiff") {
        ("AIFF PCM".into(), "Stereo (2.0)".into(), 0, 48000)
    } else if f.contains("ogg") {
        ("Ogg Vorbis".into(), "Stereo (2.0)".into(), 256, 48000)
    } else if f.contains("opus") {
        ("Opus".into(), "Stereo (2.0)".into(), 256, 48000)
    } else if f.contains("ac-3") || f.contains("ac3") {
        ("AC-3 (Dolby Digital)".into(), "5.1 Surround".into(), 640, 48000)
    } else if f.contains("dts") && !f.contains("dts-hd") {
        ("DTS".into(), "5.1 Surround".into(), 1536, 48000)
    } else if f.contains("gif") || f.contains("sequence") || f.contains("png") || f.contains("jpeg") || f.contains("tiff") || f.contains("dpx") {
        ("AAC".into(), "Stereo (2.0)".into(), 192, 48000)
    } else {
        ("AAC".into(), "Stereo (2.0)".into(), 256, 48000)
    }
}

fn is_audio_only_format(format: &str) -> bool {
    let f = format.to_lowercase();
    f.contains("mp3 audio")
        || f.contains("aac audio")
        || f.contains("flac")
        || f.contains("wav audio")
        || f.contains("aiff")
        || f.contains("ogg vorbis audio")
        || f.contains("opus audio")
        || f.contains("ac-3 audio")
        || f.contains("dts audio")
}

fn is_image_sequence_format(format: &str) -> bool {
    let f = format.to_lowercase();
    f.contains("sequence") || f.contains("bitmap") || f.contains("targa")
}

fn is_disc_format(format: &str) -> bool {
    let f = format.to_lowercase();
    f.contains("blu-ray") || f.contains("dvd") || f.contains("avchd") || f.contains("m2ts") || f.contains("mts")
}

/// True for MPEG transport-stream outputs (.mts/.m2ts): camera AVCHD
/// files and Blu-ray transport streams. These always use the mpegts
/// muxer with H.264 High profile settings.
fn is_ts_format(format: &str) -> bool {
    let f = format.to_lowercase();
    f.contains("mts") || f.contains("m2ts") || f.contains("avchd") || f.contains("blu-ray")
}

/// True for .m2v outputs: a raw MPEG-2 video elementary stream (used
/// for DVD/Blu-ray authoring, where the sound is supplied as a separate
/// file). There is nowhere in an .m2v file to store sound, so encodes
/// for this format are video-only.
fn is_m2v_format(format: &str) -> bool {
    format.to_lowercase().contains("m2v")
}

/// Short plain-English note about the limits players (and discs) impose,
/// shown in Export Settings for disc formats. Uses standard published
/// DVD / Blu-ray constraints, not values copied from the original.
fn disc_limit_note(format: &str) -> Option<&'static str> {
    let f = format.to_lowercase();
    if f.contains("m2v") {
        Some("M2V is a video-only MPEG-2 elementary stream (.m2v), the picture file disc authoring programs (such as Encore) expect, with the sound supplied as a separate file. No sound is stored in an .m2v file, so the sound controls are ignored here - choose MPEG-2 DVD or MPG instead if you want picture and sound in one file.")
    } else if f.contains("uhd") {
        Some("UHD Blu-ray spec: 3840x2160 HEVC Main10 (10-bit), video up to 82,000 kbps, video+sound up to about 128,000 kbps, files end in .m2ts (BD-50/66/100). Sound is usually TrueHD or DTS-HD copied from the source. These limits are applied for you.")
    } else if f.contains("blu-ray") || f.contains("m2ts transport") {
        Some("Blu-ray spec: H.264 up to 40,000 kbps video, video+sound up to 48,000 kbps, at 1920x1080 / 1280x720 / 720x576 / 720x480, files end in .m2ts. These limits are applied for you.")
    } else if f.contains("avchd") || f.contains("mts (") {
        Some("AVCHD spec: H.264 video up to 24,000 kbps at 1920x1080 or 1280x720, files end in .mts (camera cards) or .m2ts. This limit is applied for you.")
    } else if f.contains("dvd") {
        Some("DVD spec: MPEG-2 video, video+sound together up to 9,800 kbps. Video is capped here at 8,000 kbps for player/Encore safety (spec allows 9,800 for video alone; AC-3 sound is capped at 448 kbps, MP2 at 912), 720x480 (NTSC) or 720x576 (PAL), sound at 48 kHz. These limits are applied for you.")
    } else {
        None
    }
}

fn format_ext(format: &str) -> &'static str {
    let f = format.to_lowercase();
    // Order matters: specific audio/disc names before the video fallthrough,
    // and "blu-ray" before "dvd" checks that also appear in preset names.
    if f.contains("atmos") {
        if f.contains("mkv") {
            "mkv"
        } else {
            "mp4"
        }
    } else if f.contains("mp3") {
        "mp3"
    } else if f.contains("flac") {
        "flac"
    } else if f.contains("aac") || f.contains("m4a") {
        "m4a"
    } else if f.contains("ogg") {
        "ogg"
    } else if f.contains("opus") {
        "opus"
    } else if f.contains("ac-3 audio") || f == "ac-3" {
        "ac3"
    } else if f.contains("dts audio") {
        "dts"
    } else if f.contains("wav") {
        "wav"
    } else if f.contains("aiff") {
        "aif"
    } else if f.contains("gif") {
        "gif"
    } else if f.contains("dpx") {
        "dpx"
    } else if f.contains("tiff") {
        "tif"
    } else if f.contains("jpeg") || f.contains("jpg") {
        "jpg"
    } else if f.contains("png") || f.contains("bitmap") || f.contains("targa") {
        "png"
    } else if f.contains("prores") {
        "mov"
    } else if f.contains("dnx") {
        "mov"
    } else if f.contains("webm") || f.contains("vp9") {
        "webm"
    } else if f.contains("mkv") {
        "mkv"
    } else if f.contains("av1") {
        "mp4"
    } else if f.contains("m2v") {
        // MPEG-2 elementary video streams keep their .m2v ending (the
        // same picture in a programme stream would be .mpg instead).
        "m2v"
    } else if f.contains("m2ts transport") {
        "m2ts"
    } else if f.contains("mts (") || f == "mts" {
        // Camera AVCHD files keep their .mts ending (not .m2ts).
        "mts"
    } else if f.contains("blu-ray") || f.contains("avchd") {
        "m2ts"
    } else if f.contains("mpeg-2") || f.contains("dvd") {
        "mpg"
    } else if f.contains("flv") {
        "flv"
    } else if f.contains("f4v") {
        "f4v"
    } else {
        "mp4"
    }
}

/// Chop a label to `max` characters (with an ellipsis) for narrow columns.
fn short_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else if max >= 2 {
        let cut: String = text.chars().take(max - 1).collect();
        format!("{}…", cut)
    } else {
        "…".to_string()
    }
}

fn file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn make_output(source: &str, format: &str) -> String {
    let p = Path::new(source);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let ext = format_ext(format);
    let name = format!("{}_1.{}", stem, ext);
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(name).to_string_lossy().to_string()
        }
        _ => name,
    }
}

fn fmt_time(secs: f32) -> String {
    let s = secs.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn parse_frame_size(s: &str) -> Option<(u32, u32)> {
    let mut it = s.split('x');
    let w: u32 = it.next()?.trim().parse().ok()?;
    let h: u32 = it.next()?.trim().parse().ok()?;
    Some((w, h))
}

fn default_preset_rows() -> Vec<PresetRow> {
    let g = |name: &str, level: u8, expanded: bool| PresetRow {
        name: name.into(),
        format: String::new(),
        frame_size: String::new(),
        frame_rate: String::new(),
        bitrate: String::new(),
        level,
        kind: RowKind::Group,
        expanded,
        user_owned: false,
        quality: String::new(),
        audio_codec: String::new(),
        audio_channels: String::new(),
        audio_bitrate_kbps: 0,
        audio_sample_rate: 0,
        split_mode: "Single file (no split)".into(),
        split_disc: "DVD-9 (8.5 GB)".into(),
        split_parts: 0,
        authoring_export: "None".into(),
    };
    // Preset with an explicit quality mode and audio settings. `br` is the
    // value shown in the Bitrate column (video bitrate, or the audio bitrate
    // for audio-only rows where size is "-").
    #[allow(clippy::too_many_arguments)]
    let pf = |name: &str,
              level: u8,
              format: &str,
              size: &str,
              fps: &str,
              br: &str,
              quality: &str,
              acodec: &str,
              ach: &str,
              abr: u32,
              asr: u32| PresetRow {
        name: name.into(),
        format: format.into(),
        frame_size: size.into(),
        frame_rate: fps.into(),
        bitrate: br.into(),
        level,
        kind: RowKind::Preset,
        expanded: false,
        user_owned: false,
        quality: quality.into(),
        audio_codec: acodec.into(),
        audio_channels: ach.into(),
        audio_bitrate_kbps: abr,
        audio_sample_rate: asr,
        split_mode: "Single file (no split)".into(),
        split_disc: "DVD-9 (8.5 GB)".into(),
        split_parts: 0,
        authoring_export: "None".into(),
    };
    // Like `pf`, plus splitting/authoring choices for Encore/DiscCraft
    // disc presets.
    #[allow(clippy::too_many_arguments)]
    let pfa = |name: &str,
               level: u8,
               format: &str,
               size: &str,
               fps: &str,
               br: &str,
               quality: &str,
               acodec: &str,
               ach: &str,
               abr: u32,
               asr: u32,
               split_mode: &str,
               split_disc: &str,
               split_parts: u32,
               authoring: &str| {
        let mut row = pf(name, level, format, size, fps, br, quality, acodec, ach, abr, asr);
        row.split_mode = split_mode.into();
        row.split_disc = split_disc.into();
        row.split_parts = split_parts;
        row.authoring_export = authoring.into();
        row
    };
    let p = |name: &str, level: u8, format: &str, size: &str, fps: &str, br: &str| {
        let (ac, ach, abr, asr) = default_audio_for_format(format);
        pf(name, level, format, size, fps, br, "Target Bitrate (1-Pass)", &ac, &ach, abr, asr)
    };
    let leaf = |name: &str, level: u8, format: &str| PresetRow {
        name: name.into(),
        format: format.into(),
        frame_size: String::new(),
        frame_rate: String::new(),
        bitrate: String::new(),
        level,
        kind: RowKind::Leaf,
        expanded: false,
        user_owned: false,
        quality: String::new(),
        audio_codec: String::new(),
        audio_channels: String::new(),
        audio_bitrate_kbps: 0,
        audio_sample_rate: 0,
        split_mode: "Single file (no split)".into(),
        split_disc: "DVD-9 (8.5 GB)".into(),
        split_parts: 0,
        authoring_export: "None".into(),
    };
    const VBR_HI: &str = "High Quality (VBR)";
    const VBR_MAX: &str = "Highest Quality (VBR)";
    const TGT: &str = "Target Bitrate (1-Pass)";
    const TGT2: &str = "Target Bitrate (2-Pass)";
    vec![
        g("User Presets & Groups", 0, true),
        // Starts closed: the arrow beside it opens it.
        g("System Presets", 0, false),
        // ---- Audio Only (collapsed in the captured window) ----
        g("Audio Only", 1, false),
        pf("MP3 Audio 320 kbps", 2, "MP3 Audio", "-", "-", "320 kbps", VBR_HI, "MP3", "Stereo (2.0)", 320, 48000),
        pf("MP3 Audio", 2, "MP3 Audio", "-", "-", "192 kbps", VBR_HI, "MP3", "Stereo (2.0)", 192, 44100),
        pf("AAC Audio 320 kbps", 2, "AAC Audio", "-", "-", "320 kbps", VBR_HI, "AAC", "Stereo (2.0)", 320, 48000),
        pf("AAC Audio", 2, "AAC Audio", "-", "-", "256 kbps", VBR_HI, "AAC", "Stereo (2.0)", 256, 48000),
        pf("AAC 5.1 Surround 384 kbps", 2, "AAC Audio", "-", "-", "384 kbps", VBR_HI, "AAC", "5.1 Surround", 384, 48000),
        pf("Opus 5.1 Surround 256 kbps", 2, "Opus Audio", "-", "-", "256 kbps", VBR_HI, "Opus", "5.1 Surround", 256, 48000),
        pf("Ogg Vorbis 5.1 Surround", 2, "Ogg Vorbis Audio", "-", "-", "256 kbps", VBR_HI, "Ogg Vorbis", "5.1 Surround", 256, 48000),
        pf("AC-3 5.1 Surround 640 kbps", 2, "AC-3 Audio", "-", "-", "640 kbps", VBR_HI, "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000),
        pf("DTS 5.1 Surround 1536 kbps", 2, "DTS Audio", "-", "-", "1536 kbps", VBR_HI, "DTS", "5.1 Surround", 1536, 48000),
        pf("DTS-HD Master Audio 5.1 (Lossless)", 2, "DTS Audio", "-", "-", "Lossless", VBR_MAX, "DTS-HD Master Audio (copy from source)", "5.1 Surround", 0, 48000),
        pf("TrueHD 7.1 Lossless", 2, "AAC Audio", "-", "-", "Lossless", VBR_MAX, "TrueHD Lossless (copy from source)", "7.1 Surround", 0, 48000),
        pf("FLAC Lossless Stereo 48 kHz", 2, "FLAC Audio (Lossless)", "-", "-", "Lossless", VBR_MAX, "FLAC Lossless", "Stereo (2.0)", 0, 48000),
        pf("FLAC Lossless 5.1 Surround 96 kHz", 2, "FLAC Audio (Lossless)", "-", "-", "Lossless", VBR_MAX, "FLAC Lossless", "5.1 Surround", 0, 96000),
        pf("WAV 24-bit Stereo 96 kHz", 2, "WAV Audio", "-", "-", "4608 kbps", VBR_MAX, "WAV PCM 24-bit", "Stereo (2.0)", 0, 96000),
        pf("WAV 24-bit 5.1 Surround 48 kHz", 2, "WAV Audio", "-", "-", "6912 kbps", VBR_MAX, "WAV PCM 24-bit", "5.1 Surround", 0, 48000),
        pf("LPCM 7.1 Surround 24-bit 96 kHz", 2, "WAV Audio", "-", "-", "18432 kbps", VBR_MAX, "LPCM Lossless (Blu-ray)", "7.1 Surround", 0, 96000),
        pf("WAV Audio", 2, "WAV Audio", "-", "-", "1536 kbps", VBR_HI, "WAV PCM 16-bit", "Stereo (2.0)", 0, 48000),
        pf("AIFF 24-bit Stereo", 2, "AIFF Audio", "-", "-", "2304 kbps", VBR_MAX, "AIFF PCM", "Stereo (2.0)", 0, 48000),
        // ---- Dolby Atmos: height-object sound, second in the
        // browser as in the person's attached picture. ----
        g("Dolby Atmos", 1, false),
        pf("Dolby Atmos Streaming MP4 (5.1.4)", 2, "Atmos MP4 (E-AC-3 JOC)", "1920x1080", "25 fps", "12000 kbps", TGT, "Dolby Atmos (E-AC-3 JOC)", "Atmos 5.1.4", 768, 48000),
        pf("Dolby Atmos Streaming MP4 (7.1.4)", 2, "Atmos MP4 (E-AC-3 JOC)", "3840x2160", "23.976 fps", "20000 kbps", TGT, "Dolby Atmos (E-AC-3 JOC)", "Atmos 7.1.4", 768, 48000),
        pf("Dolby Atmos Music MP4", 2, "Atmos MP4 (E-AC-3 JOC)", "1920x1080", "25 fps", "12000 kbps", TGT, "Dolby Atmos (E-AC-3 JOC)", "Atmos 5.1.4", 768, 48000),
        pf("Dolby Atmos MKV TrueHD (7.1.4)", 2, "Atmos MKV (TrueHD)", "1920x1080", "23.976 fps", "25000 kbps", TGT2, "Dolby Atmos (TrueHD, copy from source)", "Atmos 7.1.4", 0, 48000),
        pf("Dolby Atmos MKV TrueHD (9.1.6)", 2, "Atmos MKV (TrueHD)", "3840x2160", "23.976 fps", "45000 kbps", TGT2, "Dolby Atmos (TrueHD, copy from source)", "Atmos 9.1.6", 0, 48000),
        pf("Blu-ray UHD Dolby Atmos TrueHD", 2, "Blu-ray UHD 4K", "3840x2160", "23.976 fps", "60000 kbps", TGT2, "Dolby Atmos (TrueHD, copy from source)", "Atmos 7.1.4", 0, 48000),
        g("Broadcast", 1, false),
        pf("H.264 Broadcast HD 1080p", 2, "H.264", "1920x1080", "25 fps", "20000 kbps", TGT, "AAC", "Stereo (2.0)", 256, 48000),
        pf("H.264 Broadcast HD 1080i", 2, "H.264", "1920x1080", "25 fps", "20000 kbps", TGT2, "AAC", "5.1 Surround", 384, 48000),
        p("H.264 Broadcast SD", 2, "H.264", "720x576", "25 fps", "8000 kbps"),
        p("MPEG-2 Broadcast", 2, "MPEG-2 Broadcast", "720x576", "25 fps", "12000 kbps"),
        pf("Apple ProRes HQ Broadcast", 2, "Apple ProRes", "1920x1080", "25 fps", "-", VBR_HI, "WAV PCM 24-bit", "Stereo (2.0)", 0, 48000),
        g("Camera", 1, false),
        p("AVCHD 1080p", 2, "AVCHD", "1920x1080", "25 fps", "16000 kbps"),
        p("DV NTSC", 2, "MPEG-2 DVD", "720x480", "29.97 fps", "8000 kbps"),
        pf("Apple ProRes 422 HQ", 2, "Apple ProRes", "1920x1080", "25 fps", "-", VBR_HI, "WAV PCM 24-bit", "Stereo (2.0)", 0, 48000),
        pf("DNxHR HQ", 2, "DNxHR (MOV)", "1920x1080", "25 fps", "-", VBR_HI, "WAV PCM 24-bit", "Stereo (2.0)", 0, 48000),
        pf("H.265 Camera 4K", 2, "H.265 (HEVC)", "3840x2160", "25 fps", "45000 kbps", TGT, "AAC", "Stereo (2.0)", 320, 48000),
        // ---- MTS / AVCHD camera files (.mts) and transport streams,
        // fifth in the browser as in the person's attached picture. ----
        g("MTS & AVCHD", 1, false),
        pf("MTS AVCHD 1080p50 (AC-3)", 2, "MTS (AVCHD)", "1920x1080", "50 fps", "24000 kbps", TGT, "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000),
        pf("MTS AVCHD 1080i60 (AC-3)", 2, "MTS (AVCHD)", "1920x1080", "29.97 fps", "24000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000),
        pf("MTS AVCHD 720p (AC-3 stereo)", 2, "MTS (AVCHD)", "1280x720", "50 fps", "16000 kbps", TGT, "AC-3 (Dolby Digital)", "Stereo (2.0)", 256, 48000),
        pf("M2TS Transport Stream 1080p", 2, "M2TS Transport Stream", "1920x1080", "23.976 fps", "40000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000),
        pf("MTS AVCHD 1080p25 (AC-3)", 2, "MTS (AVCHD)", "1920x1080", "25 fps", "20000 kbps", TGT, "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000),
        pf("MTS AVCHD 1080p Match Source (AC-3)", 2, "MTS (AVCHD)", "1920x1080", "var. fps", "-", "Match Source", "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000),
        pf("Remux MTS to MKV (stream copy)", 2, "MKV (Matroska)", "1920x1080", "25 fps", "-", "Stream Copy (No Re-encode)", "Copy from source (unchanged)", "5.1 Surround", 0, 48000),
        pf("Remux MTS to MP4 (stream copy)", 2, "H.264", "1920x1080", "25 fps", "-", "Stream Copy (No Re-encode)", "Copy from source (unchanged)", "5.1 Surround", 0, 48000),
        g("Devices", 1, false),
        p("Apple iPhone 1080p", 2, "H.264", "1920x1080", "25 fps", "10000 kbps"),
        pf("Apple iPhone 4K HEVC", 2, "H.265 (HEVC)", "3840x2160", "25 fps", "22000 kbps", TGT, "AAC", "Stereo (2.0)", 256, 48000),
        p("Android Phone 720p", 2, "H.264", "1280x720", "25 fps", "6000 kbps"),
        pf("H.265 Phone 1080p", 2, "H.265 (HEVC)", "1920x1080", "25 fps", "8000 kbps", TGT, "AAC", "Stereo (2.0)", 256, 48000),
        // ---- DVD & Blu-ray: visible rows stay "Blu-ray" / "DVD" like the
        // captured window; the quality tiers live inside those groups. ----
        g("DVD & Blu-ray", 1, false),
        g("Blu-ray", 2, false),
        pf("Blu-ray 1080p Highest Quality", 3, "Blu-ray", "1920x1080", "23.976 fps", "40000 kbps", TGT2, "LPCM Lossless (Blu-ray)", "5.1 Surround", 0, 48000),
        pf("Blu-ray 1080p High Quality", 3, "Blu-ray", "1920x1080", "25 fps", "25000 kbps", TGT, "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000),
        pf("Blu-ray 1080p DTS-HD Master Audio", 3, "Blu-ray", "1920x1080", "23.976 fps", "35000 kbps", TGT2, "DTS-HD Master Audio (copy from source)", "5.1 Surround", 0, 48000),
        pf("Blu-ray 1080p TrueHD 7.1 Lossless", 3, "Blu-ray", "1920x1080", "23.976 fps", "35000 kbps", TGT2, "TrueHD Lossless (copy from source)", "7.1 Surround", 0, 48000),
        pf("Blu-ray 1080p Match Source", 3, "Blu-ray", "1920x1080", "var. fps", "-", "Match Source", "LPCM Lossless (Blu-ray)", "Stereo (2.0)", 0, 48000),
        pf("Blu-ray 720p High Quality", 3, "Blu-ray", "1280x720", "25 fps", "18000 kbps", TGT, "DTS", "5.1 Surround", 1536, 48000),
        pf("Blu-ray 720p Medium Quality", 3, "Blu-ray", "1280x720", "25 fps", "12000 kbps", VBR_HI, "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000),
        pf("Blu-ray UHD 4K Highest Quality", 3, "Blu-ray UHD 4K", "3840x2160", "23.976 fps", "80000 kbps", TGT2, "TrueHD Lossless (copy from source)", "5.1 Surround", 0, 48000),
        pf("Blu-ray UHD 4K High Quality", 3, "Blu-ray UHD 4K", "3840x2160", "25 fps", "60000 kbps", TGT, "DTS-HD Master Audio (copy from source)", "7.1 Surround", 0, 48000),
        pf("Blu-ray UHD 4K with AC-3 5.1", 3, "Blu-ray UHD 4K", "3840x2160", "23.976 fps", "60000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000),
        g("DVD", 2, false),
        pf("DVD NTSC Highest Quality", 3, "MPEG-2 DVD", "720x480", "29.97 fps", "8000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000),
        pf("DVD NTSC High Quality", 3, "MPEG-2 DVD", "720x480", "29.97 fps", "7000 kbps", TGT, "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000),
        pf("DVD NTSC with LPCM Stereo", 3, "MPEG-2 DVD", "720x480", "29.97 fps", "6500 kbps", TGT2, "WAV PCM 16-bit", "Stereo (2.0)", 0, 48000),
        pf("DVD PAL Highest Quality", 3, "MPEG-2 DVD", "720x576", "25 fps", "8000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000),
        pf("DVD PAL High Quality", 3, "MPEG-2 DVD", "720x576", "25 fps", "7000 kbps", TGT, "AC-3 (Dolby Digital)", "Stereo (2.0)", 224, 48000),
        pf("DVD PAL with MP2 Audio", 3, "MPEG-2 DVD", "720x576", "25 fps", "7000 kbps", TGT, "MPEG Audio (MP2)", "Stereo (2.0)", 224, 48000),
        pf("DVD 16:9 Widescreen NTSC", 3, "MPEG-2 DVD", "720x480", "29.97 fps", "8000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000),
        pf("DVD 16:9 Widescreen PAL", 3, "MPEG-2 DVD", "720x576", "25 fps", "8000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000),
        pf("DVD Medium Quality (more fits on a disc)", 3, "MPEG-2 DVD", "720x576", "25 fps", "5000 kbps", TGT, "AC-3 (Dolby Digital)", "Stereo (2.0)", 192, 48000),
        // ---- Authoring exports: separate video+audio (+ notes sheet)
        // for Adobe Encore / DiscCraft, split to fit one disc per part.
        pfa("DVD NTSC for Adobe Encore", 3, "MPEG-2 DVD", "720x480", "29.97 fps", "7000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000, "Single file (no split)", "DVD-9 (8.5 GB)", 0, "Adobe Encore"),
        pfa("DVD PAL for Adobe Encore", 3, "MPEG-2 DVD", "720x576", "25 fps", "7000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000, "Single file (no split)", "DVD-9 (8.5 GB)", 0, "Adobe Encore"),
        pfa("Blu-ray 1080p for Adobe Encore", 3, "Blu-ray", "1920x1080", "23.976 fps", "25000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000, "Single file (no split)", "BD-50 (50 GB)", 0, "Adobe Encore"),
        pfa("DVD PAL for DiscCraft (split to fit DVD-9)", 3, "MPEG-2 DVD", "720x576", "25 fps", "7000 kbps", TGT2, "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000, "Split to fit disc size", "DVD-9 (8.5 GB)", 0, "DiscCraft"),
        pfa("Blu-ray 1080p for DiscCraft (split to fit BD-50)", 3, "Blu-ray", "1920x1080", "23.976 fps", "25000 kbps", TGT2, "LPCM Lossless (Blu-ray)", "5.1 Surround", 0, 48000, "Split to fit disc size", "BD-50 (50 GB)", 0, "DiscCraft"),
        pfa("UHD Blu-ray for DiscCraft (split to fit BD-100)", 3, "Blu-ray UHD 4K", "3840x2160", "23.976 fps", "60000 kbps", TGT2, "TrueHD Lossless (copy from source)", "5.1 Surround", 0, 48000, "Split to fit disc size", "UHD BD-100 (100 GB)", 0, "DiscCraft"),
        g("Image Sequence", 1, false),
        leaf("Bitmap", 2, "PNG Sequence"),
        leaf("DPX", 2, "DPX Sequence"),
        leaf("GIF", 2, "GIF"),
        leaf("JPEG", 2, "JPEG Sequence"),
        leaf("PNG", 2, "PNG Sequence"),
        leaf("Targa", 2, "PNG Sequence"),
        leaf("TIFF", 2, "TIFF Sequence"),
        g("Other", 1, false),
        p("MPEG-4", 2, "MPEG-4", "1024x768", "25 fps", "4000 kbps"),
        pf("H.265 (HEVC) in MKV Highest Quality", 2, "H.265 (HEVC) in MKV", "1920x1080", "25 fps", "-", VBR_MAX, "FLAC Lossless", "5.1 Surround", 0, 48000),
        pf("H.265 (HEVC) in MKV with DTS Audio", 2, "H.265 (HEVC) in MKV", "1920x1080", "25 fps", "16000 kbps", TGT, "DTS", "5.1 Surround", 1536, 48000),
        pf("AV1 High Quality", 2, "AV1", "1920x1080", "25 fps", "-", VBR_HI, "Opus", "Stereo (2.0)", 192, 48000),
        pf("AV1 4K Highest Quality", 2, "AV1", "3840x2160", "25 fps", "-", VBR_MAX, "Opus", "5.1 Surround", 256, 48000),
        pf("WebM VP9 High Quality", 2, "WebM (VP9)", "1920x1080", "25 fps", "-", VBR_HI, "Ogg Vorbis", "Stereo (2.0)", 192, 48000),
        pf("WebM VP9 4K Highest Quality", 2, "WebM (VP9)", "3840x2160", "25 fps", "-", VBR_MAX, "Opus", "5.1 Surround", 256, 48000),
        pf("Apple ProRes Master", 2, "Apple ProRes", "1920x1080", "25 fps", "-", VBR_MAX, "WAV PCM 24-bit", "Stereo (2.0)", 0, 48000),
        pf("DNxHR Master", 2, "DNxHR (MOV)", "1920x1080", "25 fps", "-", VBR_MAX, "WAV PCM 24-bit", "Stereo (2.0)", 0, 48000),
        g("Web Video", 1, false),
        leaf("DG Fast Channel", 2, "H.264"),
        g("Flash", 1, false),
        p("Match Source Attributes (High Quality)", 2, "F4V", "1024x768", "var. fps", "3000 kbps"),
        p("Match Source Attributes (High Quality)", 2, "FLV", "1024x768", "var. fps", "-"),
        p("Match Source Attributes (Medium Quality)", 2, "F4V", "1024x768", "var. fps", "1500 kbps"),
        // ---- M2V elementary video, after the groups shown in the
        // captured window, still one click away in the same browser. ----
        g("M2V (MPEG-2 Video)", 1, false),
        pf("M2V DVD PAL 720x576", 2, "M2V (MPEG-2 Video)", "720x576", "25 fps", "8000 kbps", TGT2, "AAC", "Stereo (2.0)", 0, 48000),
        pf("M2V DVD NTSC 720x480", 2, "M2V (MPEG-2 Video)", "720x480", "29.97 fps", "8000 kbps", TGT2, "AAC", "Stereo (2.0)", 0, 48000),
        pf("M2V Broadcast SD PAL", 2, "M2V (MPEG-2 Video)", "720x576", "25 fps", "12000 kbps", TGT2, "AAC", "Stereo (2.0)", 0, 48000),
        pf("M2V Broadcast HD 1080i", 2, "M2V (MPEG-2 Video)", "1920x1080", "29.97 fps", "20000 kbps", TGT2, "AAC", "Stereo (2.0)", 0, 48000),
        pf("M2V Highest Quality (VBR)", 2, "M2V (MPEG-2 Video)", "1920x1080", "25 fps", "-", VBR_MAX, "AAC", "Stereo (2.0)", 0, 48000),
    ]
}

// ---------- app ----------
struct App {
    frame_count: u32,
    screenshot_path: Option<PathBuf>,
    shot_requested: bool,
    /// Start-up splash (the cat turning into the dog): seconds shown so far,
    /// and whether it is over (always true when taking a screenshot).
    splash_time: f32,
    splash_done: bool,
    /// The HD Audio tab: made when first opened, and whether it is showing.
    hd: Option<Box<suite::ui::App>>,
    hd_showing: bool,
    /// The person's attached picture, loaded once and shown in About.
    logo_texture: Option<egui::TextureHandle>,
    /// The picture shown on the start-up splash (loaded once).
    splash_texture: Option<egui::TextureHandle>,

    jobs: Vec<Job>,
    selected_job: Option<usize>,
    auto_encode: bool,
    /// True only between the person pressing Start and the queue
    /// emptying or being stopped. Encoding (including moving on to
    /// the next file) may only happen while this is set, so loading
    /// a file into the queue can never start an encode by itself.
    queue_running: bool,

    // encoding state
    current: Option<usize>,
    progress: f32,
    elapsed: f32,
    paused: bool,
    simulated: bool,
    rx: Option<mpsc::Receiver<EncodeMsg>>,
    /// Live picture of the video while it encodes (Encoding panel and
    /// the larger Encoding Preview window).
    preview: EncodePreview,
    /// Hidden speed test (--bench), None in normal use.
    bench: Option<bench::Bench>,
    pending_finish: Option<bool>,
    ffmpeg_available: bool,
    /// Full path (or PATH name) of the ffmpeg/ffprobe found at startup,
    /// so real conversion works even when ffmpeg is not on PATH (for
    /// example a WinGet install in the user's local Packages folder).
    ffmpeg_path: Option<String>,
    ffprobe_path: Option<String>,
    /// Graphics-card encoding: the Queue toolbar's master switch and
    /// preferred family, what start-up detection found on this PC, and
    /// the note shown in the Encoding panel for the running job.
    gpu_enabled: bool,
    gpu_engine: String,
    gpu_info: GpuInfo,
    encode_note: String,

    preset_rows: Vec<PresetRow>,
    selected_preset: Option<usize>,
    preset_search: String,

    watch_folders: Vec<WatchFolder>,
    selected_watch: Option<usize>,

    // path mapping rules + the "add a rule" boxes
    path_mappings: Vec<PathMapping>,
    path_from_input: String,
    path_to_input: String,
    path_scope_input: String,
    path_error: String,

    /// Where every panel is (see dock.rs).
    dock: dock::Dock,

    // dialogs
    add_source_open: bool,
    dlg_source: String,
    dlg_format: String,
    dlg_output: String,
    dlg_error: String,

    settings_job: Option<usize>,
    set_format: String,
    set_preset: String,
    set_output: String,
    set_width: u32,
    set_height: u32,
    set_fps: String,
    set_bitrate: u32,
    set_video: bool,
    set_audio: bool,
    set_quality: String,
    set_audio_codec: String,
    set_audio_channels: String,
    set_audio_bitrate: u32,
    set_audio_rate: u32,
    set_split_mode: String,
    set_split_disc: String,
    set_split_parts: u32,
    set_authoring: String,
    set_use_gpu: bool,
    set_gpu_engine: String,

    add_folder_open: bool,
    wf_path: String,
    wf_format: String,
    wf_preset: String,
    wf_output: String,
    wf_error: String,

    about_open: bool,

    // "Install FFmpeg" window (Help menu): install status + the
    // one-click installer thread's result channel.
    ffmpeg_install_open: bool,
    ffmpeg_install_status: String,
    ffmpeg_install_running: bool,
    ffmpeg_install_rx: Option<mpsc::Receiver<String>>,

    // file search (find files on the computer to encode)
    search_open: bool,
    search_folder: String,
    search_text: String,
    search_kind: usize,
    search_recursive: bool,
    search_hide_queued: bool,
    search_format: String,
    search_results: Vec<FoundFile>,
    search_selected: HashSet<String>,
    search_searching: bool,
    search_truncated: bool,
    search_error: String,
    search_has_searched: bool,
    search_rx: Option<mpsc::Receiver<SearchMsg>>,
    search_cancel: Option<Arc<AtomicBool>>,
    queue_filter: String,

    // traditional open-folder browser (click folders/files to navigate and pick)
    browse_open: bool,
    browse_mode: u8, // 0 = add files to queue, 1 = fill Add Source, 2 = choose watch folder, 3 = choose search folder
    browse_current: String, // empty = "This PC" drives view
    browse_folders: Vec<PathBuf>,
    browse_files: Vec<FoundFile>,
    browse_selected: HashSet<String>,
    browse_selected_folder: String,
    browse_kind: usize,
    browse_filter: String,
    browse_format: String,
    browse_error: String,
    browse_back: Vec<String>,
    browse_forward: Vec<String>,
    // Folder scans run on a background thread and land here; the
    // screen thread never reads a folder itself (that was the freeze:
    // clicking Browse read the folder synchronously, and a slow or
    // network folder stalled the whole window).
    browse_rx: Option<mpsc::Receiver<BrowseMsg>>,
    browse_gen: u64,
    browse_loading: bool,
    browse_truncated: bool,
    // Drives and quick folders, worked out once when Browse opens
    // instead of probing the disk on every frame.
    browse_drives: Vec<PathBuf>,
    browse_quick: Vec<(String, String)>,

    // splitter / muxer (stream-copy tools for existing files)
    splitter_open: bool,
    sp_mode: String, // "split" | "join" | "combine" | "demux"
    sp_source: String,
    sp_audio: String,
    sp_subtitle: String,
    sp_output: String,
    sp_split_by: String, // "time" | "parts" | "size"
    sp_minutes: u32,
    sp_seconds: u32,
    sp_parts: u32,
    sp_size_mb: u32,
    sp_join_files: Vec<String>,
    sp_join_input: String,
    sp_status: String,
    sp_progress: f32,
    sp_running: bool,
    sp_outputs: Vec<String>,
    sp_streams: Vec<MediaStream>,
    sp_streams_source: String,
    sp_demux_dir: String,
    // tsMuxer-style mux input list
    sp_mux_inputs: Vec<MuxInput>,
    sp_mux_input: String,
    sp_mux_split: String, // "none" | "time" | "parts" | "size"
    sp_chapters: String,
    sp_rx: Option<mpsc::Receiver<SplitMsg>>,
    /// Muxer inputs being read in the background.
    sp_probe_tx: mpsc::Sender<MuxProbe>,
    sp_probe_rx: mpsc::Receiver<MuxProbe>,
    sp_probe_pending: usize,
    /// Graphics-card detection still running in the background.
    gpu_rx: Option<mpsc::Receiver<GpuInfo>>,
    /// When the previous frame was drawn (real time, for clocks).
    last_frame: Option<std::time::Instant>,
    /// The progress bar as drawn: glides towards the real progress.
    bar_shown: f32,

    // Blu-ray authoring window (see the bd module)
    bd: bd::ui::BdDialogState,
    /// The tsMuxeR-style Muxer window (tabs, output, meta file, queue).
    mx: muxer::MuxerUi,
    gui_lang: String,
    gui_lang_search: String,

    /// Interface & text size (1.0 = 100%, the size in the pictures).
    /// Applied with egui's zoom factor, so panels, controls, spacing
    /// AND every font grow/shrink together. Remembered in
    /// `gui-scale.txt` next to the program (see `initial_ui_scale`).
    ui_scale: f32,
}

const LANGUAGES_KNOWN: &[&str] = &["aa","ab","ae","af","ak","am","an","ar","as","av","ay","az","ba","be","bg","bh","bi","bm","bn","bo","br","bs","ca","ce","ch","co","cr","cs","cu","cv","cy","da","de","dv","dz","ee","el","en","eo","es","et","eu","fa","ff","fi","fj","fo","fr","fy","ga","gd","gl","gn","gu","gv","ha","he","hi","ho","hr","ht","hu","hy","hz","ia","id","ie","ig","ii","ik","io","is","it","iu","ja","jv","ka","kg","ki","kj","kk","kl","km","kn","ko","kr","ks","ku","kv","kw","ky","la","lb","lg","li","ln","lo","lt","lu","lv","mg","mh","mi","mk","ml","mn","mr","ms","mt","my","na","nb","nd","ne","ng","nl","nn","no","nr","nv","ny","oc","oj","om","or","os","pa","pi","pl","ps","pt","qu","rm","rn","ro","ru","rw","sa","sc","sd","se","sg","si","sk","sl","sm","sn","so","sq","sr","ss","st","su","sv","sw","ta","te","tg","th","ti","tk","tl","tn","to","tr","ts","tt","ty","ug","uk","ur","uz","ve","vi","wa","wo","xh","yi","yo","za","zh","zu"];

impl App {
    fn t(&self, en: &'static str) -> &'static str { i18n::tr(&self.gui_lang, en) }

    /// The searchable language list, shown both in Help and in the
    /// menu-bar language picker (the drop-down at the right of the
    /// menu bar in the person's attached picture).
    fn language_picker(&mut self, ui: &mut egui::Ui) {
        let mut picked: Option<String> = None;
        let lang_hint = self.t("Search languages");
        ui.add(
            egui::TextEdit::singleline(&mut self.gui_lang_search)
                .desired_width(250.0)
                .hint_text(lang_hint),
        );
        let query = self.gui_lang_search.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for lang in i18n::LANGUAGES {
                    if !query.is_empty()
                        && !lang.english.to_lowercase().contains(&query)
                        && !lang.native.to_lowercase().contains(&query)
                        && !lang.code.contains(&query)
                    {
                        continue;
                    }
                    let label = if lang.native == lang.english {
                        format!("{} ({})", lang.english, lang.code)
                    } else {
                        format!("{} \u{2014} {} ({})", lang.native, lang.english, lang.code)
                    };
                    if ui
                        .selectable_label(self.gui_lang == lang.code, label)
                        .clicked()
                    {
                        picked = Some(lang.code.to_string());
                    }
                }
            });
        if let Some(code) = picked {
            save_setting(LANGUAGE_FILE, &code);
            self.gui_lang = code;
            self.gui_lang_search.clear();
            ui.close_menu();
        }
    }
    fn new(screenshot_path: Option<PathBuf>, test_browse: bool, test_settings: bool, test_presets: bool, test_atmos: bool, test_disc: bool, test_splitter: bool, test_demux: bool, test_about: bool, test_bd: bool, test_ffmpeg_install: bool) -> Self {
        let ffmpeg_path = find_tool("ffmpeg");
        let ffmpeg_available = ffmpeg_path.is_some();
        let ffprobe_path = find_tool("ffprobe");
        // What graphics-card encoders does the installed ffmpeg offer
        // on this PC? Asked in the background, so the window opens at
        // once instead of waiting for ffmpeg and the graphics driver.
        let gpu_info = GpuInfo::default();
        let gpu_rx = ffmpeg_path.clone().map(spawn_gpu_detection);
        let (sp_probe_tx, sp_probe_rx) = mpsc::channel();

        // The splash is a treat for the person opening the program; the
        // automatic picture check wants the main window, so it is skipped
        // whenever --screenshot is used. MEDIA_ENCODER_SHOW_SPLASH=1 keeps
        // it for a dev screenshot of the animation itself.
        let force_splash = std::env::var("MEDIA_ENCODER_SHOW_SPLASH")
            .map(|v| v == "1")
            .unwrap_or(false);
        let splash_done = screenshot_path.is_some() && !force_splash;
        let sample_source = r"D:\Videos\Episode 1.mp4".to_string();
        let job = Job {
            output: make_output(&sample_source, "H.264 (Legacy)"),
            source: sample_source,
            format: "H.264 (Legacy)".into(),
            preset: "Custom".into(),
            status: "Ready".into(),
            width: 1920,
            height: 1080,
            fps: "25 fps".into(),
            bitrate_kbps: 8000,
            export_video: true,
            export_audio: true,
            quality: "Target Bitrate (1-Pass)".into(),
            audio_codec: "AAC".into(),
            audio_channels: "Stereo (2.0)".into(),
            audio_bitrate_kbps: 256,
            audio_sample_rate: 48000,
            split_mode: "Single file (no split)".into(),
            split_disc: "DVD-9 (8.5 GB)".into(),
            split_parts: 2,
            split_seconds: 0.0,
            authoring_export: "None".into(),
            use_gpu: true,
            gpu_engine: "Auto".into(),
        };
        let is_screenshot_mode = screenshot_path.is_some();
        let mut app = Self {
            frame_count: 0,
            screenshot_path,
            shot_requested: false,
            splash_time: 0.0,
            splash_done,
            hd: None,
            hd_showing: false,
            logo_texture: None,
            splash_texture: None,
            // The queue starts empty: no file is loaded until the
            // person adds one. A sample job is only seeded for the
            // screenshot/test modes that open its settings on launch.
            jobs: if test_settings || test_atmos || test_disc {
                vec![job]
            } else {
                Vec::new()
            },
            selected_job: None,
            auto_encode: true,
            queue_running: false,
            current: None,
            progress: 0.0,
            elapsed: 0.0,
            paused: false,
            simulated: true,
            rx: None,
            preview: EncodePreview::default(),
            bench: None,
            pending_finish: None,
            ffmpeg_available,
            ffmpeg_path,
            ffprobe_path,
            gpu_enabled: true,
            gpu_engine: "Auto".into(),
            gpu_info,
            encode_note: String::new(),
            preset_rows: default_preset_rows(),
            selected_preset: None,
            preset_search: String::new(),
            watch_folders: Vec::new(),
            selected_watch: None,
            // One example rule (the folder in the captured output path),
            // so the panel shows what a rule looks like straight away.
            path_mappings: vec![PathMapping {
                from: r"D:\bbctomb".into(),
                to: r"D:\Videos".into(),
                scope: "Source and output".into(),
                enabled: true,
            }],
            path_from_input: String::new(),
            path_to_input: String::new(),
            path_scope_input: "Source and output".into(),
            path_error: String::new(),
            dock: initial_dock(is_screenshot_mode),
            add_source_open: false,
            dlg_source: String::new(),
            dlg_format: "H.264 (Legacy)".into(),
            dlg_output: String::new(),
            dlg_error: String::new(),
            settings_job: None,
            set_format: "H.264".into(),
            set_preset: String::new(),
            set_output: String::new(),
            set_width: 1920,
            set_height: 1080,
            set_fps: "25 fps".into(),
            set_bitrate: 8000,
            set_video: true,
            set_audio: true,
            set_quality: "Target Bitrate (1-Pass)".into(),
            set_audio_codec: "AAC".into(),
            set_audio_channels: "Stereo (2.0)".into(),
            set_audio_bitrate: 256,
            set_audio_rate: 48000,
            set_split_mode: "Single file (no split)".into(),
            set_split_disc: "DVD-9 (8.5 GB)".into(),
            set_split_parts: 2,
            set_authoring: "None".into(),
            set_use_gpu: true,
            set_gpu_engine: "Auto".into(),
            add_folder_open: false,
            wf_path: String::new(),
            wf_format: "H.264 (Legacy)".into(),
            wf_preset: "Custom".into(),
            wf_output: String::new(),
            wf_error: String::new(),
            about_open: false,
            ffmpeg_install_open: false,
            ffmpeg_install_status: String::new(),
            ffmpeg_install_running: false,
            ffmpeg_install_rx: None,
            search_open: false,
            search_folder: default_search_folder(),
            search_text: String::new(),
            search_kind: 0,
            search_recursive: true,
            search_hide_queued: false,
            search_format: "H.264 (Legacy)".into(),
            search_results: Vec::new(),
            search_selected: HashSet::new(),
            search_searching: false,
            search_truncated: false,
            search_error: String::new(),
            search_has_searched: false,
            search_rx: None,
            search_cancel: None,
            queue_filter: String::new(),
            browse_open: false,
            browse_mode: 0,
            browse_current: String::new(),
            browse_folders: Vec::new(),
            browse_files: Vec::new(),
            browse_selected: HashSet::new(),
            browse_selected_folder: String::new(),
            browse_kind: 0,
            browse_filter: String::new(),
            browse_format: "H.264 (Legacy)".into(),
            browse_error: String::new(),
            browse_back: Vec::new(),
            browse_forward: Vec::new(),
            browse_rx: None,
            browse_gen: 0,
            browse_loading: false,
            browse_truncated: false,
            browse_drives: Vec::new(),
            browse_quick: Vec::new(),
            splitter_open: false,
            sp_mode: "mux".into(),
            sp_source: String::new(),
            sp_audio: String::new(),
            sp_subtitle: String::new(),
            sp_output: String::new(),
            sp_split_by: "time".into(),
            sp_minutes: 10,
            sp_seconds: 0,
            sp_parts: 2,
            sp_size_mb: 700,
            sp_join_files: Vec::new(),
            sp_join_input: String::new(),
            sp_status: String::new(),
            sp_progress: 0.0,
            sp_running: false,
            sp_outputs: Vec::new(),
            sp_streams: Vec::new(),
            sp_streams_source: String::new(),
            sp_demux_dir: String::new(),
            sp_mux_inputs: Vec::new(),
            sp_mux_input: String::new(),
            sp_mux_split: "none".into(),
            sp_chapters: String::new(),
            sp_rx: None,
            sp_probe_tx,
            sp_probe_rx,
            sp_probe_pending: 0,
            gpu_rx,
            last_frame: None,
            bar_shown: 0.0,
            bd: bd::ui::BdDialogState::default(),
            mx: muxer::MuxerUi::default(),
            gui_lang: initial_gui_lang(),
            gui_lang_search: String::new(),
            ui_scale: initial_ui_scale(is_screenshot_mode),
        };
        // Opening state like the original capture: no preset row is
        // highlighted until the person clicks one.
        if test_browse {
            app.browse_mode = 0;
            app.browse_current = std::env::var("MEDIA_ENCODER_BROWSE_DIR")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(default_search_folder);
            app.browse_open = true;
            app.refresh_browse_listing();
        }
        if test_settings && !app.jobs.is_empty() {
            app.open_settings_for(0);
        }
        if test_atmos && !app.jobs.is_empty() {
            app.open_settings_for(0);
            app.set_format = "Atmos MP4 (E-AC-3 JOC)".into();
            app.set_audio_codec = "Dolby Atmos (E-AC-3 JOC)".into();
            app.set_audio_channels = "Atmos 5.1.4".into();
            app.set_audio_bitrate = 768;
            app.set_audio_rate = 48000;
            app.set_audio = true;
        }
        if test_disc && !app.jobs.is_empty() {
            app.open_settings_for(0);
            app.set_format = "MPEG-2 DVD".into();
            app.set_preset = "DVD PAL for DiscCraft (split to fit DVD-9)".into();
            app.set_output = r"D:\Videos\Episode 1_1.mpg".into();
            app.set_width = 720;
            app.set_height = 576;
            app.set_fps = "25 fps".into();
            app.set_bitrate = 7000;
            app.set_quality = "Target Bitrate (2-Pass)".into();
            app.set_audio_codec = "AC-3 (Dolby Digital)".into();
            app.set_audio_channels = "5.1 Surround".into();
            app.set_audio_bitrate = 448;
            app.set_audio_rate = 48000;
            app.set_video = true;
            app.set_audio = true;
            app.set_split_mode = "Split to fit disc size".into();
            app.set_split_disc = "DVD-9 (8.5 GB)".into();
            app.set_authoring = "DiscCraft".into();
        }
        if test_splitter {
            app.splitter_open = true;
            app.sp_mode = "mux".into();
            app.sp_source = r"D:\Videos\Holiday.mts".into();
            app.sp_output = r"D:\Videos\Holiday.mts".into();
            app.sp_split_by = "time".into();
            app.sp_minutes = 10;
            app.sp_seconds = 0;
            // Dev-only: pick which file-tool pane a screenshot shows.
            if let Ok(m) = std::env::var("MEDIA_ENCODER_SPLITTER_MODE") {
                if ["split", "join", "combine", "demux", "mux"].contains(&m.as_str()) {
                    app.sp_mode = m;
                }
            }
            if app.sp_mode == "mux" {
                app.sp_mux_inputs = vec![
                    MuxInput {
                        path: r"D:\Videos\Film_video.m2ts".into(),
                        streams: vec![
                            MediaStream {
                                index: 0,
                                kind: "video".into(),
                                codec: "h264".into(),
                                width: 1920,
                                height: 1080,
                                channels: 0,
                                language: String::new(),
                                selected: true,
                                delay_ms: 0,
                                track_id: 0,
                            },
                            MediaStream {
                                index: 1,
                                kind: "audio".into(),
                                codec: "ac3".into(),
                                width: 0,
                                height: 0,
                                channels: 6,
                                language: "eng".into(),
                                selected: true,
                                delay_ms: 0,
                                track_id: 0,
                            },
                        ],
                        duration_secs: 5400.0,
                        size_bytes: 4_200_000_000,
                        error: String::new(),
                    },
                    MuxInput {
                        path: r"D:\Videos\Film_subtitle.sup".into(),
                        streams: vec![MediaStream {
                            index: 0,
                            kind: "subtitle".into(),
                            codec: "hdmv_pgs_subtitle".into(),
                            width: 0,
                            height: 0,
                            channels: 0,
                            language: "eng".into(),
                            selected: true,
                            delay_ms: 250,
                            track_id: 0,
                        }],
                        duration_secs: 5400.0,
                        size_bytes: 12_000_000,
                        error: String::new(),
                    },
                ];
                app.sp_output = r"D:\Videos\Film_muxed.m2ts".into();
                app.mx.out_mode = muxer::OutMode::M2ts;
                app.mx.sel_input = Some(0);
                app.mx.sel_track = Some((0, 0));
            }
            // Dev-only: MEDIA_ENCODER_MUXER_TAB=0..6 picks the Muxer tab.
            if let Some(t) = std::env::var("MEDIA_ENCODER_MUXER_TAB").ok().and_then(|v| v.parse::<usize>().ok()) {
                app.mx.tab = t.min(6);
            }
        }
        if test_demux {
            app.splitter_open = true;
            app.sp_mode = "demux".into();
            app.sp_source = r"D:\Videos\Holiday.mts".into();
            app.sp_demux_dir = r"D:\Videos".into();
            app.sp_streams = vec![
                MediaStream {
                    index: 0,
                    kind: "video".into(),
                    codec: "h264".into(),
                    width: 1920,
                    height: 1080,
                    channels: 0,
                    language: String::new(),
                    selected: true,
                    delay_ms: 0,
                    track_id: 0,
                },
                MediaStream {
                    index: 1,
                    kind: "audio".into(),
                    codec: "ac3".into(),
                    width: 0,
                    height: 0,
                    channels: 6,
                    language: "eng".into(),
                    selected: true,
                    delay_ms: 0,
                    track_id: 0,
                },
                MediaStream {
                    index: 2,
                    kind: "subtitle".into(),
                    codec: "hdmv_pgs_subtitle".into(),
                    width: 0,
                    height: 0,
                    channels: 0,
                    language: "eng".into(),
                    selected: false,
                    delay_ms: 0,
                    track_id: 0,
                },
            ];
            app.sp_streams_source = app.sp_source.clone();
        }
        if test_presets {
            for row in app.preset_rows.iter_mut() {
                if row.name == "System Presets" || row.name == "Blu-ray" || row.name == "DVD" || row.name == "DVD & Blu-ray" {
                    row.expanded = true;
                }
            }
        }
        if test_about {
            app.about_open = true;
        }
        if test_bd {
            app.bd.open = true;
            // MEDIA_ENCODER_BD_TAB=3 opens the Output tab (DiscCraft hand-off).
            if let Some(t) = std::env::var("MEDIA_ENCODER_BD_TAB").ok().and_then(|v| v.parse().ok()) {
                app.bd.tab = t;
            }
        }
        if test_ffmpeg_install {
            app.ffmpeg_install_open = true;
        }
        app
    }

    fn is_encoding(&self) -> bool {
        self.current.is_some()
    }

    fn map_source_path(&self, path: &str) -> String {
        map_path_with_rules(path, &self.path_mappings, false)
    }

    fn map_output_path(&self, path: &str) -> String {
        map_path_with_rules(path, &self.path_mappings, true)
    }

    fn add_job(&mut self, source: String, format: String, preset: String) {
        // Path mapping relinks moved sources and redirects outputs as
        // the job enters the queue.
        let source = self.map_source_path(&source);
        let output = self.map_output_path(&make_output(&source, &format));
        let (audio_codec, audio_channels, audio_bitrate_kbps, audio_sample_rate) =
            default_audio_for_format(&format);
        let (width, height, bitrate_kbps) = if format.to_lowercase().contains("uhd") {
            (3840, 2160, 60000)
        } else if format.to_lowercase().contains("blu-ray") || format.to_lowercase().contains("m2ts") {
            (1920, 1080, 25000)
        } else if format.to_lowercase().contains("mts (") || format.to_lowercase().contains("avchd") {
            (1920, 1080, 24000)
        } else if is_m2v_format(&format) {
            (720, 576, 8000)
        } else if format.to_lowercase().contains("dvd") {
            (720, 576, 7000)
        } else {
            (1920, 1080, 8000)
        };
        let video_export = !is_audio_only_format(&format);
        let audio_export = !is_m2v_format(&format);
        let split_disc_default = if format.to_lowercase().contains("uhd") {
            "UHD BD-100 (100 GB)".to_string()
        } else if format.to_lowercase().contains("blu-ray") {
            "BD-50 (50 GB)".to_string()
        } else {
            "DVD-9 (8.5 GB)".to_string()
        };
        self.jobs.push(Job {
            source,
            format,
            preset,
            output,
            status: "Ready".into(),
            width,
            height,
            fps: "25 fps".into(),
            bitrate_kbps,
            export_video: video_export,
            // .m2v files are video-only elementary streams.
            export_audio: audio_export,
            quality: "Target Bitrate (1-Pass)".into(),
            audio_codec,
            audio_channels,
            audio_bitrate_kbps,
            audio_sample_rate,
            split_mode: "Single file (no split)".into(),
            split_disc: split_disc_default,
            split_parts: 2,
            split_seconds: 0.0,
            authoring_export: "None".into(),
            use_gpu: self.gpu_enabled,
            gpu_engine: self.gpu_engine.clone(),
        });
        self.selected_job = Some(self.jobs.len() - 1);
    }

    fn add_job_from_path(&mut self, path: &Path) {
        let s = path.to_string_lossy().to_string();
        // Camera transport-stream files queue up as MTS/M2TS jobs, so
        // the default output keeps their container and ending.
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let format = if ext == "mts" {
            "MTS (AVCHD)"
        } else if ext == "m2v" {
            "M2V (MPEG-2 Video)"
        } else if ext == "m2ts" || ext == "ts" {
            "M2TS Transport Stream"
        } else {
            "H.264 (Legacy)"
        };
        self.add_job(s, format.into(), "Custom".into());
    }

    fn remove_selected_job(&mut self) {
        if let Some(idx) = self.selected_job {
            if Some(idx) == self.current {
                self.stop_encoding();
            }
            if idx < self.jobs.len() {
                let removed_job = self.jobs.remove(idx);
                let _ = removed_job;
                if self.jobs.is_empty() {
                    self.selected_job = None;
                } else {
                    self.selected_job = Some(idx.min(self.jobs.len() - 1));
                }
                if let Some(c) = self.current {
                    if c > idx {
                        self.current = Some(c - 1);
                    }
                }
            }
        }
    }

    fn duplicate_selected_job(&mut self) {
        if let Some(idx) = self.selected_job {
            if let Some(job) = self.jobs.get(idx).cloned() {
                let mut copy = job;
                copy.status = "Ready".into();
                copy.output = self.unique_output(&copy.output);
                self.jobs.push(copy);
                self.selected_job = Some(self.jobs.len() - 1);
            }
        }
    }

    fn unique_output(&self, output: &str) -> String {
        let p = Path::new(output);
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = p
            .extension()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "mp4".into());
        let name = format!("{}_copy.{}", stem, ext);
        match p.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                parent.join(name).to_string_lossy().to_string()
            }
            _ => name,
        }
    }

    fn start_queue(&mut self) {
        // The queue only ever starts when the person presses Start
        // (the green play button or File > Start Queue). Loading a
        // file (Add Source, Browse, Search Files, drag-and-drop or
        // applying a preset) never starts it.
        if self.current.is_none() {
            self.queue_running = true;
            self.start_next();
        }
    }

    fn start_next(&mut self) {
        if !self.queue_running {
            return;
        }
        let next = self
            .jobs
            .iter()
            .position(|j| j.status == "Ready");
        let Some(idx) = next else {
            self.current = None;
            self.queue_running = false;
            self.rx = None;
            return;
        };
        self.jobs[idx].status = "Encoding".into();
        self.current = Some(idx);
        self.progress = 0.0;
        self.elapsed = 0.0;
        self.paused = false;
        self.pending_finish = None;
        self.encode_note.clear();

        // Re-apply path mapping (rules may have changed since the job was
        // queued): swap the source only when the mapped file exists or the
        // original is missing, and always send the output to its mapped home.
        {
            let cur_source = self.jobs[idx].source.clone();
            let cur_output = self.jobs[idx].output.clone();
            let mapped_source = self.map_source_path(&cur_source);
            let mapped_output = self.map_output_path(&cur_output);
            if mapped_source != cur_source
                && (Path::new(&mapped_source).exists() || !Path::new(&cur_source).exists())
            {
                self.jobs[idx].source = mapped_source;
            }
            self.jobs[idx].output = mapped_output;
        }

        let job = &self.jobs[idx];
        let src = job.source.clone();
        let job_snapshot = job.clone();
        if self.ffmpeg_available && Path::new(&src).is_file() {
            self.simulated = false;
            let (tx, rx) = mpsc::channel();
            let ffmpeg_exe = self.ffmpeg_path.clone().unwrap_or_else(|| "ffmpeg".into());
            let ffprobe_exe = self.ffprobe_path.clone().unwrap_or_default();
            std::thread::spawn(move || {
                run_ffmpeg_encode(job_snapshot, tx, &ffmpeg_exe, &ffprobe_exe);
            });
            self.rx = Some(rx);
        } else {
            self.simulated = true;
            self.rx = None;
        }
    }

    /// Keep the live encoding preview going: start or stop its player
    /// and show the newest picture it has ready.
    fn update_preview(&mut self, ctx: &egui::Context) {
        let window_open = self.preview.window_open;
        let visible = self.dock.is_showing(dock::Panel::Encoding) || window_open;
        let Some(idx) = self.current.filter(|_| visible) else {
            if self.preview.job.is_some() {
                self.preview = EncodePreview { window_open, ..Default::default() };
            }
            return;
        };
        if self.preview.job != Some(idx) {
            self.preview = EncodePreview { window_open, job: Some(idx), ..Default::default() };
            if let Some(job) = self.jobs.get(idx) {
                if !job.export_video {
                    self.preview.no_video = true;
                } else if !self.simulated && Path::new(&job.source).is_file() {
                    self.preview.player = Some(preview::PreviewPlayer::start(
                        self.ffmpeg_path.clone().unwrap_or_else(|| "ffmpeg".into()),
                        self.ffprobe_path.clone().unwrap_or_default(),
                        job.source.clone(),
                        ctx.clone(),
                    ));
                }
            }
        }
        let pv = &mut self.preview;
        let Some(player) = &pv.player else { return };
        player.update(self.progress, self.paused);
        let mut newest = None;
        while let Ok(msg) = player.rx.try_recv() {
            match msg {
                preview::PreviewMsg::Duration(d) => pv.duration = d,
                preview::PreviewMsg::NoVideo => pv.no_video = true,
                preview::PreviewMsg::Frame { image, at } => newest = Some((image, at)),
            }
        }
        if let Some((image, at)) = newest {
            pv.frame_secs = at;
            match &mut pv.texture {
                Some(t) => t.set(image, egui::TextureOptions::LINEAR),
                None => pv.texture = Some(ctx.load_texture("encode-preview", image, egui::TextureOptions::LINEAR)),
            }
        }
    }

    fn finish_current(&mut self, success: bool) {
        let ffprobe_exe = self.ffprobe_path.clone();
        if let Some(idx) = self.current.take() {
            if let Some(job) = self.jobs.get_mut(idx) {
                job.status = if success { "Done".into() } else { "Failed".into() };
                if success && self.simulated {
                    // Preview mode (no ffmpeg found): write a placeholder
                    // sized for these settings — a 4K job comes out much
                    // bigger than a 1080p one. Never a byte-for-byte copy
                    // of the source, which made every "conversion" the
                    // same file size as the original film.
                    let snap = job.clone();
                    let src = Path::new(&snap.source);
                    if src.is_file() {
                        let src_size = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
                        let info = probe_media(src, ffprobe_exe.as_deref());
                        let mut target = estimated_output_bytes(&snap, &info, src_size);
                        if target == src_size && target > 0 {
                            target += target / 100 + 1024;
                        }
                        if target > 0 {
                            let _ = write_preview_output(&snap, &info, target);
                        }
                    }
                }
            }
        }
        self.rx = None;
        self.progress = if success { 1.0 } else { self.progress };
        // Move on to the next Ready job, but only while the queue is
        // still running from the person's Start press.
        if self.queue_running {
            self.start_next();
        }
    }

    fn stop_encoding(&mut self) {
        self.queue_running = false;
        if let Some(idx) = self.current.take() {
            if let Some(job) = self.jobs.get_mut(idx) {
                job.status = "Ready".into();
            }
        }
        self.rx = None;
        self.paused = false;
        self.progress = 0.0;
        self.elapsed = 0.0;
    }

    fn toggle_pause(&mut self) {
        if let Some(idx) = self.current {
            self.paused = !self.paused;
            if let Some(job) = self.jobs.get_mut(idx) {
                job.status = if self.paused { "Paused".into() } else { "Encoding".into() };
            }
        }
    }

    fn tick_encoding(&mut self, dt: f32) {
        if self.current.is_none() || self.paused {
            return;
        }
        // The elapsed clock runs in real encodes too, not just in
        // preview mode: it used to stay at 00:00:00 for the whole
        // conversion (only the simulated branch advanced it), which
        // also froze the "Remaining" estimate derived from it.
        self.elapsed += dt;
        if self.simulated {
            self.progress = (self.elapsed / 9.0).clamp(0.0, 1.0);
            if self.progress >= 1.0 {
                self.finish_current(true);
            }
        } else if let Some(rx) = &self.rx {
            let mut finished: Option<bool> = None;
            loop {
                match rx.try_recv() {
                    Ok(EncodeMsg::Progress(p)) => {
                        // Never let the bar jump backwards (a new
                        // pass or a stray report must not rewind it).
                        self.progress = self.progress.max(p.clamp(0.0, 1.0));
                    }
                    Ok(EncodeMsg::Note(note)) => {
                        self.encode_note = note;
                    }
                    Ok(EncodeMsg::Finished(ok)) => {
                        finished = Some(ok);
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finished = Some(false);
                        break;
                    }
                }
            }
            if let Some(ok) = finished {
                self.pending_finish = Some(ok);
                self.finish_current(ok);
            }
        }
    }

    /// Look for ffmpeg/ffprobe again (after installing, or after the
    /// person installed it by hand while the program was open).
    fn recheck_ffmpeg(&mut self) {
        self.ffmpeg_path = find_tool("ffmpeg");
        self.ffprobe_path = find_tool("ffprobe");
        self.ffmpeg_available = self.ffmpeg_path.is_some();
        // A freshly installed ffmpeg may bring graphics-card encoders
        // with it, so look again.
        self.gpu_info = GpuInfo::default();
        self.gpu_rx = self.ffmpeg_path.clone().map(spawn_gpu_detection);
        if self.ffmpeg_available && self.current.is_none() {
            self.simulated = false;
        }
    }

    /// One plain-English line describing graphics-card encoding on
    /// this PC right now, for the Queue toolbar, the Encoding panel
    /// and Export Settings.
    fn gpu_status_line(&self) -> String {
        if !self.ffmpeg_available {
            return "Graphics-card encoding needs FFmpeg (Help > Install FFmpeg)."
                .to_string();
        }
        if self.gpu_rx.is_some() {
            return "Checking the graphics card...".to_string();
        }
        if self.gpu_info.encoders.is_empty() {
            return "No graphics-card encoder was found in FFmpeg — files encode on the regular processor."
                .to_string();
        }
        let name = if self.gpu_info.name.is_empty() {
            "graphics card".to_string()
        } else {
            self.gpu_info.name.clone()
        };
        if self.gpu_enabled {
            format!(
                "Graphics card: {} ready — GPU encoding on.",
                name
            )
        } else {
            format!(
                "Graphics card: {} found — GPU encoding is off.",
                name
            )
        }
    }

    /// Start the one-click FFmpeg install (winget / Homebrew) on a
    /// background thread; the "Install FFmpeg" window shows the result
    /// when it finishes and then re-checks for ffmpeg.
    fn start_ffmpeg_install(&mut self) {
        if self.ffmpeg_install_running {
            return;
        }
        let Some((exe, args)) = ffmpeg_install_action() else {
            self.ffmpeg_install_status =
                "There is no one-click installer for this system - follow the instructions below, then click \"Re-check for FFmpeg\".".into();
            return;
        };
        self.ffmpeg_install_running = true;
        self.ffmpeg_install_status =
            "Installing FFmpeg... this can take a few minutes.".into();
        let (tx, rx) = mpsc::channel::<String>();
        self.ffmpeg_install_rx = Some(rx);
        std::thread::spawn(move || {
            let msg = match tool_command(exe).args(&args).output() {
                Ok(out) if out.status.success() => {
                    "The installer finished. ChimeraCraftHD is checking for FFmpeg again..."
                        .to_string()
                }
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr);
                    let tail: String = err.chars().rev().take(400).collect::<String>()
                        .chars().rev().collect();
                    format!(
                        "The installer stopped with an error ({} exited with {}). {}",
                        exe,
                        out.status,
                        tail.trim()
                    )
                }
                Err(e) => format!(
                    "Could not start \"{}\": {}. Open the FFmpeg download page instead (button below).",
                    exe, e
                ),
            };
            let _ = tx.send(msg);
        });
    }

    fn open_settings_for(&mut self, idx: usize) {
        if let Some(job) = self.jobs.get(idx).cloned() {
            self.set_format = job.format.clone();
            self.set_preset = job.preset.clone();
            self.set_output = job.output.clone();
            self.set_width = job.width;
            self.set_height = job.height;
            self.set_fps = job.fps.clone();
            self.set_bitrate = job.bitrate_kbps;
            self.set_video = job.export_video;
            self.set_audio = job.export_audio;
            self.set_quality = job.quality.clone();
            self.set_audio_codec = job.audio_codec.clone();
            self.set_audio_channels = job.audio_channels.clone();
            self.set_audio_bitrate = job.audio_bitrate_kbps;
            self.set_audio_rate = job.audio_sample_rate;
            self.set_split_mode = job.split_mode.clone();
            self.set_split_disc = job.split_disc.clone();
            self.set_split_parts = job.split_parts.max(2);
            self.set_authoring = job.authoring_export.clone();
            self.set_use_gpu = job.use_gpu;
            self.set_gpu_engine = job.gpu_engine.clone();
            self.settings_job = Some(idx);
        }
    }

    fn apply_settings(&mut self) {
        if let Some(idx) = self.settings_job {
            let mapped_output = self.map_output_path(&self.set_output.clone());
            if let Some(job) = self.jobs.get_mut(idx) {
                job.format = self.set_format.clone();
                job.preset = self.set_preset.clone();
                job.output = mapped_output;
                job.width = self.set_width;
                job.height = self.set_height;
                job.fps = self.set_fps.clone();
                job.bitrate_kbps = self.set_bitrate;
                job.export_video = self.set_video;
                // .m2v stores no sound, whatever the tick-box says.
                job.export_audio = self.set_audio && !is_m2v_format(&self.set_format);
                job.quality = self.set_quality.clone();
                job.audio_codec = self.set_audio_codec.clone();
                job.audio_channels = self.set_audio_channels.clone();
                job.audio_bitrate_kbps = self.set_audio_bitrate;
                job.audio_sample_rate = self.set_audio_rate;
                job.split_mode = self.set_split_mode.clone();
                job.split_disc = self.set_split_disc.clone();
                job.split_parts = self.set_split_parts;
                job.split_seconds = 0.0;
                job.authoring_export = self.set_authoring.clone();
                job.use_gpu = self.set_use_gpu;
                job.gpu_engine = self.set_gpu_engine.clone();
                if job.status == "Done" || job.status == "Failed" {
                    job.status = "Ready".into();
                }
            }
        }
        self.settings_job = None;
    }

    fn apply_preset_to_selected_job(&mut self, preset_idx: usize) {
        let Some(preset) = self.preset_rows.get(preset_idx).cloned() else {
            return;
        };
        if preset.format.is_empty() {
            return;
        }
        let Some(job_idx) = self.selected_job else {
            return;
        };
        if Some(job_idx) == self.current {
            return;
        }
        let (mapped_source, mapped_output) = match self.jobs.get(job_idx) {
            Some(existing) => {
                let ms = self.map_source_path(&existing.source.clone());
                let mo = self.map_output_path(&make_output(&ms, &preset.format));
                (ms, mo)
            }
            None => (String::new(), String::new()),
        };
        if let Some(job) = self.jobs.get_mut(job_idx) {
            job.format = preset.format.clone();
            job.preset = preset.name.clone();
            job.source = mapped_source;
            job.output = mapped_output;
            if let Some((w, h)) = parse_frame_size(&preset.frame_size) {
                job.width = w;
                job.height = h;
            }
            if !preset.frame_rate.is_empty() && preset.frame_rate != "-" {
                job.fps = preset.frame_rate.clone();
            }
            if !preset.quality.is_empty() {
                job.quality = preset.quality.clone();
            }
            // Bitrate column: video bitrate for video presets, and (for
            // audio-only presets) the audio bitrate.
            let br_num: Option<u32> = preset
                .bitrate
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok());
            let audio_only = is_audio_only_format(&preset.format);
            if let Some(n) = br_num {
                if audio_only {
                    job.audio_bitrate_kbps = n;
                } else if n > 0 {
                    job.bitrate_kbps = n;
                }
            }
            if !preset.audio_codec.is_empty() {
                job.audio_codec = preset.audio_codec.clone();
            }
            if !preset.audio_channels.is_empty() {
                job.audio_channels = preset.audio_channels.clone();
            }
            if preset.audio_bitrate_kbps > 0 {
                job.audio_bitrate_kbps = preset.audio_bitrate_kbps;
            }
            if preset.audio_sample_rate > 0 {
                job.audio_sample_rate = preset.audio_sample_rate;
            }
            if !preset.split_mode.is_empty() {
                job.split_mode = preset.split_mode.clone();
            }
            if !preset.split_disc.is_empty() {
                job.split_disc = preset.split_disc.clone();
            }
            if preset.split_parts > 0 {
                job.split_parts = preset.split_parts;
            }
            if !preset.authoring_export.is_empty() {
                job.authoring_export = preset.authoring_export.clone();
            }
            job.split_seconds = 0.0;
            job.export_video = !audio_only;
            job.export_audio = !is_m2v_format(&preset.format);
            if job.status == "Done" || job.status == "Failed" {
                job.status = "Ready".into();
            }
        }
    }

    fn add_custom_preset(&mut self) {
        // Insert a new preset right under "User Presets & Groups" (index 0).
        let n = self
            .preset_rows
            .iter()
            .filter(|r| r.user_owned)
            .count()
            + 1;
        let base = self
            .selected_preset
            .and_then(|i| self.preset_rows.get(i).cloned())
            .filter(|r| r.kind != RowKind::Group);
        let row = match base {
            Some(b) => PresetRow {
                name: format!("My Preset {}", n),
                user_owned: true,
                level: 1,
                ..b
            },
            None => PresetRow {
                name: format!("My Preset {}", n),
                format: "H.264".into(),
                frame_size: "1920x1080".into(),
                frame_rate: "25 fps".into(),
                bitrate: "8000 kbps".into(),
                level: 1,
                kind: RowKind::Preset,
                expanded: false,
                user_owned: true,
                quality: "Target Bitrate (1-Pass)".into(),
                audio_codec: "AAC".into(),
                audio_channels: "Stereo (2.0)".into(),
                audio_bitrate_kbps: 256,
                audio_sample_rate: 48000,
                split_mode: "Single file (no split)".into(),
                split_disc: "DVD-9 (8.5 GB)".into(),
                split_parts: 0,
                authoring_export: "None".into(),
            },
        };
        self.preset_rows.insert(1, row);
        self.selected_preset = Some(1);
    }

    fn remove_selected_preset(&mut self) {
        if let Some(idx) = self.selected_preset {
            if self
                .preset_rows
                .get(idx)
                .map(|r| r.user_owned)
                .unwrap_or(false)
            {
                self.preset_rows.remove(idx);
                self.selected_preset = None;
            }
        }
    }

    // ---------- splitter / muxer ----------
    fn open_splitter(&mut self) {
        self.splitter_open = true;
        // Offer the selected queue file straight away.
        if self.sp_source.trim().is_empty() {
            if let Some(job) = self
                .selected_job
                .and_then(|i| self.jobs.get(i).cloned())
                .or_else(|| self.jobs.first().cloned())
            {
                self.sp_source = job.source.clone();
                if self.sp_output.trim().is_empty() {
                    self.sp_output = job.source.clone();
                }
            }
        }
    }

    /// Fill the mode's main file box from the selected queue row.
    fn splitter_use_selected(&mut self) {
        let Some(job) = self
            .selected_job
            .and_then(|i| self.jobs.get(i).cloned())
            .or_else(|| self.jobs.first().cloned())
        else {
            self.sp_status = "The queue is empty — add a file to the queue first, or type a file path.".into();
            return;
        };
        match self.sp_mode.as_str() {
            "mux" => {
                self.add_mux_input(job.source.clone());
            }
            "join" => {
                if !self.sp_join_files.iter().any(|f| f == &job.source) {
                    if self.sp_join_input.trim().is_empty() {
                        self.sp_join_input = job.source.clone();
                    }
                    self.sp_join_files.push(job.source.clone());
                }
                if self.sp_output.trim().is_empty() {
                    self.sp_output = joined_output_path(&job.source);
                }
            }
            "combine" => {
                self.sp_source = job.source.clone();
                if self.sp_output.trim().is_empty() {
                    self.sp_output = make_output(&job.source, "MKV (Matroska)");
                }
            }
            "demux" => {
                self.sp_source = job.source.clone();
                self.sp_streams.clear();
                self.sp_streams_source.clear();
                if self.sp_demux_dir.trim().is_empty() {
                    self.sp_demux_dir = Path::new(&job.source)
                        .parent()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default();
                }
            }
            _ => {
                self.sp_source = job.source.clone();
                self.sp_output = job.source.clone();
            }
        }
        self.sp_status.clear();
    }

    /// Read an input's length and tracks in the background (ffprobe can
    /// take a second or more; the window must not wait for it).
    fn probe_mux_input(&mut self, i: usize) {
        let Some(path) = self.sp_mux_inputs.get(i).map(|i| i.path.clone()) else {
            return;
        };
        let probe = self.ffprobe_path.clone().unwrap_or_default();
        let ff = self.ffmpeg_path.clone().unwrap_or_default();
        let tx = self.sp_probe_tx.clone();
        self.sp_probe_pending += 1;
        self.sp_status = format!("Reading the tracks in {}...", file_name(&path));
        std::thread::spawn(move || {
            let duration = probe_duration_secs(&path, &probe);
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let streams = probe_streams(&path, &probe, &ff);
            let _ = tx.send(MuxProbe { path, duration, size, streams });
        });
    }

    /// Pick up Muxer inputs that have finished being read.
    fn tick_mux_probes(&mut self) {
        while let Ok(p) = self.sp_probe_rx.try_recv() {
            self.sp_probe_pending = self.sp_probe_pending.saturating_sub(1);
            // Removed from the list in the meantime: nothing to fill in.
            let Some(inp) = self.sp_mux_inputs.iter_mut().find(|i| i.path == p.path) else {
                continue;
            };
            inp.duration_secs = p.duration;
            inp.size_bytes = p.size;
            match p.streams {
                Ok(streams) => {
                    self.sp_status = format!("Read {} track(s) from {}.", streams.len(), file_name(&p.path));
                    inp.streams = streams;
                    inp.error.clear();
                }
                Err(e) => {
                    inp.streams.clear();
                    inp.error = e.clone();
                    self.sp_status = e;
                }
            }
            // Row positions may have changed under a selected track.
            self.mx.sel_track = None;
        }
    }

    /// Add one file to the tsMuxer-style input list, reading its tracks.
    fn add_mux_input(&mut self, path: String) {
        let path = path.trim().to_string();
        if path.is_empty() {
            self.sp_status = "Type a file path first, or use Add from queue.".into();
            return;
        }
        if !Path::new(&path).is_file() {
            self.sp_status = format!("That file was not found: {}", path);
            return;
        }
        if self.sp_mux_inputs.iter().any(|i| i.path == path) {
            self.sp_status = format!("{} is already in the list.", file_name(&path));
            return;
        }
        self.sp_mux_inputs.push(MuxInput {
            path: path.clone(),
            ..Default::default()
        });
        let i = self.sp_mux_inputs.len() - 1;
        self.probe_mux_input(i);
        if self.sp_output.trim().is_empty() {
            self.sp_output = mux_output_suggestion(&path);
        }
        self.sp_mux_input.clear();
    }

    /// Add the selected queue row's file to the mux input list.
    fn add_mux_from_queue(&mut self) {
        let Some(job) = self
            .selected_job
            .and_then(|i| self.jobs.get(i).cloned())
            .or_else(|| self.jobs.first().cloned())
        else {
            self.sp_status =
                "The queue is empty — add a file to the queue first, or type a file path.".into();
            return;
        };
        self.add_mux_input(job.source);
    }

    fn tick_splitter(&mut self) {
        let Some(rx) = &self.sp_rx else { return };
        let mut finished: Option<(bool, String)> = None;
        loop {
            match rx.try_recv() {
                Ok(SplitMsg::Progress(p)) => {
                    self.sp_progress = p.clamp(0.0, 1.0);
                }
                Ok(SplitMsg::Done(ok, msg)) => {
                    finished = Some((ok, msg));
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    finished = Some((false, "The splitter/muxer stopped unexpectedly.".into()));
                    break;
                }
            }
        }
        if let Some((ok, msg)) = finished {
            self.sp_rx = None;
            self.sp_running = false;
            self.sp_progress = if ok { 1.0 } else { 0.0 };
            self.sp_status = msg;
            if self.sp_mode == "split" && ok {
                self.sp_outputs = collect_named_parts(&self.sp_output);
            }
            self.mx_after_finish(ok);
        }
    }

    fn start_splitter(&mut self) {
        if self.sp_running {
            return;
        }
        let job = SplitterJob {
            mode: self.sp_mode.clone(),
            source: self.sp_source.trim().to_string(),
            audio: self.sp_audio.trim().to_string(),
            subtitle: self.sp_subtitle.trim().to_string(),
            files: self.sp_join_files.clone(),
            output: if self.sp_mode == "demux" {
                self.sp_demux_dir.trim().to_string()
            } else {
                self.sp_output.trim().to_string()
            },
            split_by: if self.sp_mode == "mux" {
                self.sp_mux_split.clone()
            } else {
                self.sp_split_by.clone()
            },
            segment_secs: (self.sp_minutes * 60 + self.sp_seconds) as f32,
            parts: self.sp_parts.max(1),
            size_mb: self.sp_size_mb.max(1),
            streams: self.sp_streams.clone(),
            mux_inputs: self.sp_mux_inputs.clone(),
            chapters: self.sp_chapters.clone(),
            cut: None,
        };
        self.start_splitter_job(job);
    }

    /// Check a Splitter/Muxer job in plain English, then run it in the
    /// background (progress arrives through `sp_rx`).
    fn start_splitter_job(&mut self, job: SplitterJob) {
        if self.sp_running {
            return;
        }
        // Plain-English checks before anything is written.
        let problem: Option<String> = match job.mode.as_str() {
            "mux" => {
                if job.mux_inputs.is_empty() {
                    Some("Add at least one file to the input list (Add file).".into())
                } else if !job
                    .mux_inputs
                    .iter()
                    .any(|i| i.streams.iter().any(|s| s.selected))
                {
                    Some("Tick at least one track (picture, sound or subtitles) to mux.".into())
                } else if job.output.is_empty() {
                    Some("Type where the muxed file should go (Output file).".into())
                } else if let Some(input) =
                    job.mux_inputs.iter().find(|i| !Path::new(&i.path).is_file())
                {
                    Some(format!("This input file was not found: {}", input.path))
                } else if job.split_by == "time" && job.segment_secs <= 0.0 {
                    Some("Each part needs to be longer than zero — set at least 1 minute, or a few seconds.".into())
                } else {
                    None
                }
            }
            "join" => {
                if job.files.len() < 2 {
                    Some("Add at least two parts to join together.".into())
                } else if job.output.is_empty() {
                    Some("Type where the joined file should go (Output file).".into())
                } else {
                    job.files
                        .iter()
                        .find(|f| !Path::new(f.as_str()).is_file())
                        .map(|f| format!("This part was not found: {}", f))
                }
            }
            "combine" => {
                if job.source.is_empty() || job.audio.is_empty() {
                    Some("Type both files: the picture file and the sound file.".into())
                } else if job.output.is_empty() {
                    Some("Type where the combined file should go (Output file).".into())
                } else if !Path::new(&job.source).is_file() {
                    Some(format!("The video file was not found: {}", job.source))
                } else if !Path::new(&job.audio).is_file() {
                    Some(format!("The sound file was not found: {}", job.audio))
                } else if !job.subtitle.is_empty() && !Path::new(&job.subtitle).is_file() {
                    Some(format!("The subtitle file was not found: {}", job.subtitle))
                } else {
                    None
                }
            }
            "demux" => {
                if job.source.is_empty() {
                    Some("Type the file to take apart, or click “Use selected queue file”.".into())
                } else if !Path::new(&job.source).is_file() {
                    Some(format!("That file was not found: {}", job.source))
                } else if job.streams.is_empty() || self.sp_streams_source != job.source {
                    Some("Click “Read streams” first, so the tracks inside this file are listed.".into())
                } else if !job.streams.iter().any(|s| s.selected) {
                    Some("Tick at least one stream (picture, sound or subtitles) to extract.".into())
                } else {
                    None
                }
            }
            _ => {
                if job.source.is_empty() {
                    Some("Type the file to split (File to split), or click “Use selected queue file”.".into())
                } else if !Path::new(&job.source).is_file() {
                    Some(format!("That file was not found: {}", job.source))
                } else if job.split_by == "time" && job.segment_secs <= 0.0 {
                    Some("Each part needs to be longer than zero — set at least 1 minute, or a few seconds.".into())
                } else if job.output.is_empty() {
                    Some("Type the output file name — parts are numbered after it.".into())
                } else {
                    None
                }
            }
        };
        if let Some(p) = problem {
            self.sp_status = p;
            self.sp_progress = 0.0;
            return;
        }
        self.sp_running = true;
        self.sp_progress = 0.0;
        self.sp_outputs.clear();
        self.sp_status = "Working… (stream copy — nothing is re-encoded, so this is usually quick)".into();
        let ffmpeg_exe = self.ffmpeg_path.clone().unwrap_or_default();
        let ffprobe_exe = self.ffprobe_path.clone().unwrap_or_default();
        let (tx, rx) = mpsc::channel::<SplitMsg>();
        self.sp_rx = Some(rx);
        std::thread::spawn(move || {
            run_splitter_job(job, ffmpeg_exe, ffprobe_exe, tx);
        });
    }

    // ---------- file search ----------
    fn open_file_search(&mut self) {
        if self.search_folder.trim().is_empty() {
            self.search_folder = default_search_folder();
        }
        self.search_open = true;
        // First time: look in the default folder straight away so results are waiting.
        if !self.search_has_searched && !self.search_searching {
            self.start_file_search();
        }
    }

    fn stop_file_search(&mut self) {
        if let Some(flag) = &self.search_cancel {
            flag.store(true, Ordering::Relaxed);
        }
        self.search_cancel = None;
        self.search_rx = None;
        self.search_searching = false;
    }

    fn start_file_search(&mut self) {
        self.stop_file_search();
        let folder = self.search_folder.trim().to_string();
        if folder.is_empty() {
            self.search_error = "Please type or pick a folder to search in.".into();
            return;
        }
        let root = PathBuf::from(&folder);
        if !root.exists() {
            self.search_error = format!("That folder does not exist: {}", folder);
            return;
        }
        self.search_results.clear();
        self.search_selected.clear();
        self.search_error.clear();
        self.search_truncated = false;
        self.search_has_searched = true;
        self.search_searching = true;
        let (tx, rx) = mpsc::channel::<SearchMsg>();
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        self.search_rx = Some(rx);
        let query = self.search_text.clone();
        let kind = self.search_kind;
        let recursive = self.search_recursive;
        std::thread::spawn(move || {
            run_file_search(root, query, kind, recursive, cancel, tx);
        });
    }

    fn tick_file_search(&mut self) {
        let Some(rx) = &self.search_rx else { return };
        let mut done = false;
        let mut failed: Option<String> = None;
        loop {
            match rx.try_recv() {
                Ok(SearchMsg::Batch(batch)) => {
                    self.search_results.extend(batch);
                }
                Ok(SearchMsg::Done { truncated }) => {
                    self.search_truncated = truncated;
                    done = true;
                    break;
                }
                Ok(SearchMsg::Failed(msg)) => {
                    failed = Some(msg);
                    done = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if done {
            self.search_rx = None;
            self.search_cancel = None;
            self.search_searching = false;
            self.search_results.sort_by(|a, b| {
                a.name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.path.cmp(&b.path))
            });
            if let Some(msg) = failed {
                self.search_error = msg;
            }
        }
    }

    fn search_visible_indices(&self) -> Vec<usize> {
        let q = self.search_text.trim().to_lowercase();
        let queued: HashSet<String> = self
            .jobs
            .iter()
            .map(|j| j.source.trim().to_lowercase())
            .collect();
        let mut out = Vec::new();
        for (i, f) in self.search_results.iter().enumerate() {
            if !q.is_empty() && !f.name.to_lowercase().contains(&q) {
                continue;
            }
            if self.search_hide_queued
                && queued.contains(&f.path.to_string_lossy().trim().to_lowercase())
            {
                continue;
            }
            out.push(i);
        }
        out
    }

    fn search_selected_count(&self) -> usize {
        self.search_results
            .iter()
            .filter(|f| self.search_selected.contains(&f.path.to_string_lossy().to_string()))
            .count()
    }

    fn add_selected_search_results(&mut self) {
        let visible = self.search_visible_indices();
        let mut chosen: Vec<FoundFile> = visible
            .into_iter()
            .filter_map(|i| self.search_results.get(i).cloned())
            .filter(|f| self.search_selected.contains(&f.path.to_string_lossy().to_string()))
            .collect();
        chosen.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let format = self.search_format.clone();
        let mut added = 0usize;
        for f in chosen {
            let src = f.path.to_string_lossy().to_string();
            let lower = src.trim().to_lowercase();
            if self.jobs.iter().any(|j| j.source.trim().to_lowercase() == lower) {
                continue;
            }
            self.add_job(src, format.clone(), "Custom".into());
            added += 1;
        }
        self.search_selected.clear();
        if added > 0 {
            self.search_open = false;
        } else {
            self.search_error =
                "Those files are already in the queue. Unticked duplicates are skipped.".into();
        }
    }

    // ---------- traditional open-folder browser ----------
    /// Work out the drive list and quick folders once, when Browse
    /// opens. They used to be recomputed (with disk probes) on every
    /// frame while the window was up.
    fn fill_browse_caches(&mut self) {
        if self.browse_drives.is_empty() {
            self.browse_drives = list_drives();
        }
        if self.browse_quick.is_empty() {
            self.browse_quick = browse_quick_folders();
        }
    }

    /// Ask a background thread to scan the current folder. Returns
    /// immediately: the window shows "Opening folder..." and keeps
    /// responding (Cancel included) while the scan runs, however slow
    /// the folder or drive underneath it is. This replaces the old
    /// synchronous read on the screen thread, which froze the app
    /// while a folder was being listed.
    fn refresh_browse_listing(&mut self) {
        self.fill_browse_caches();
        self.browse_folders.clear();
        self.browse_files.clear();
        self.browse_error.clear();
        self.browse_truncated = false;
        self.browse_gen = self.browse_gen.wrapping_add(1);
        let gen = self.browse_gen;
        let current = self.browse_current.clone();
        let kind = self.browse_kind;
        let (tx, rx) = mpsc::channel();
        self.browse_rx = Some(rx);
        self.browse_loading = true;
        std::thread::spawn(move || {
            let msg = scan_browse_folder(current, kind, gen);
            let _ = tx.send(msg);
        });
    }

    /// Collect a finished background scan, if one has landed.
    fn tick_browse(&mut self) {
        let Some(rx) = self.browse_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(msg) => {
                self.browse_rx = None;
                if msg.gen != self.browse_gen {
                    return; // a newer scan is already on its way
                }
                self.browse_loading = false;
                self.browse_folders = msg.folders;
                self.browse_files = msg.files;
                self.browse_error = msg.error;
                self.browse_truncated = msg.truncated;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.browse_rx = None;
                self.browse_loading = false;
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }

    fn browse_set_current(&mut self, target: String) {
        self.browse_current = target;
        self.browse_selected.clear();
        self.browse_selected_folder.clear();
        self.refresh_browse_listing();
    }

    fn browse_go(&mut self, target: String) {
        let target = target.trim().to_string();
        if target == self.browse_current {
            self.refresh_browse_listing();
            return;
        }
        self.browse_back.push(self.browse_current.clone());
        self.browse_forward.clear();
        self.browse_set_current(target);
    }

    fn browse_back_click(&mut self) {
        if let Some(prev) = self.browse_back.pop() {
            self.browse_forward.push(self.browse_current.clone());
            self.browse_set_current(prev);
        }
    }

    fn browse_forward_click(&mut self) {
        if let Some(next) = self.browse_forward.pop() {
            self.browse_back.push(self.browse_current.clone());
            self.browse_set_current(next);
        }
    }

    fn browse_up_click(&mut self) {
        if self.browse_current.trim().is_empty() {
            return;
        }
        let p = PathBuf::from(self.browse_current.trim());
        let target = match p.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                parent.to_string_lossy().to_string()
            }
            _ => String::new(), // at a drive root: go up to "This PC"
        };
        self.browse_go(target);
    }

    fn open_browse(&mut self, mode: u8) {
        self.browse_mode = mode;
        self.browse_open = true;
        self.browse_selected.clear();
        self.browse_selected_folder.clear();
        self.browse_back.clear();
        self.browse_forward.clear();
        let start = match mode {
            1 => {
                let from_dlg = Path::new(&self.dlg_source)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                if !from_dlg.is_empty() && Path::new(&from_dlg).is_dir() {
                    from_dlg
                } else {
                    default_search_folder()
                }
            }
            2 if Path::new(&self.wf_path).is_dir() => self.wf_path.trim().to_string(),
            3 if Path::new(&self.search_folder).is_dir() => {
                self.search_folder.trim().to_string()
            }
            _ => default_search_folder(),
        };
        self.browse_current = start;
        self.refresh_browse_listing();
    }

    fn browse_accept_file(&mut self, path: String) {
        match self.browse_mode {
            1 => {
                self.dlg_source = path.clone();
                self.dlg_output = make_output(&path, &self.dlg_format.clone());
                self.dlg_error.clear();
                self.browse_open = false;
            }
            4 => {
                self.add_mux_input(path);
                self.mx_after_inputs_changed();
                self.browse_open = false;
            }
            6 => {
                self.mx_join_file(path);
                self.browse_open = false;
            }
            2 | 3 | 5 | 7 => {
                if let Some(parent) = Path::new(&path).parent() {
                    let p = parent.to_string_lossy().to_string();
                    self.browse_go(p);
                }
            }
            _ => {
                let lower = path.trim().to_lowercase();
                if self
                    .jobs
                    .iter()
                    .any(|j| j.source.trim().to_lowercase() == lower)
                {
                    self.browse_error =
                        "That file is already in the queue. Click another file.".to_string();
                } else {
                    let format = self.browse_format.clone();
                    self.add_job(path, format, "Custom".into());
                    self.browse_open = false;
                }
            }
        }
    }

    fn browse_confirm(&mut self) {
        match self.browse_mode {
            4 | 6 => {
                let mut chosen: Vec<String> = self.browse_selected.iter().cloned().collect();
                chosen.sort_by_key(|a| file_name(a).to_lowercase());
                if chosen.is_empty() {
                    self.browse_error = "Click a file in the list first, then click Open.".to_string();
                    return;
                }
                for path in chosen {
                    if self.browse_mode == 4 {
                        self.add_mux_input(path);
                    } else {
                        self.mx_join_file(path);
                    }
                }
                self.mx_after_inputs_changed();
                self.browse_selected.clear();
                self.browse_open = false;
            }
            5 | 7 => {
                let cur = self.browse_current.trim().to_string();
                if cur.is_empty() {
                    self.browse_error =
                        "Double-click a drive or folder first, then click Choose This Folder.".to_string();
                } else if self.browse_mode == 5 {
                    self.sp_output = match self.mx.out_mode.ext() {
                        Some(_) => {
                            let name = Path::new(self.sp_output.trim())
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "output".into());
                            Path::new(&cur).join(name).to_string_lossy().to_string()
                        }
                        None => cur,
                    };
                    self.mx_fix_output_ext();
                    self.browse_open = false;
                } else {
                    self.mx.iso.folder = cur;
                    self.browse_open = false;
                }
            }
            1 => {
                let mut chosen: Vec<String> = self.browse_selected.iter().cloned().collect();
                chosen.sort_by(|a, b| {
                    file_name(a)
                        .to_lowercase()
                        .cmp(&file_name(b).to_lowercase())
                });
                if let Some(first) = chosen.into_iter().next() {
                    self.dlg_source = first.clone();
                    self.dlg_output = make_output(&first, &self.dlg_format.clone());
                    self.dlg_error.clear();
                    self.browse_open = false;
                } else {
                    self.browse_error =
                        "Click a file in the list first, then click Open.".to_string();
                }
            }
            2 => {
                let cur = self.browse_current.trim().to_string();
                if cur.is_empty() {
                    self.browse_error =
                        "Double-click a drive or folder first, then click Choose This Folder."
                            .to_string();
                } else {
                    self.wf_path = cur.clone();
                    self.wf_output = format!("{}\\Encoded", cur.trim_end_matches(['\\', '/']));
                    self.wf_error.clear();
                    self.browse_open = false;
                }
            }
            3 => {
                let cur = self.browse_current.trim().to_string();
                if cur.is_empty() {
                    self.browse_error =
                        "Double-click a drive or folder first, then click Search in This Folder."
                            .to_string();
                } else {
                    self.search_folder = cur;
                    self.browse_open = false;
                    self.start_file_search();
                }
            }
            _ => {
                let mut chosen: Vec<String> = self.browse_selected.iter().cloned().collect();
                chosen.sort_by(|a, b| {
                    file_name(a)
                        .to_lowercase()
                        .cmp(&file_name(b).to_lowercase())
                });
                let format = self.browse_format.clone();
                let mut added = 0usize;
                for path in chosen {
                    let lower = path.trim().to_lowercase();
                    if self
                        .jobs
                        .iter()
                        .any(|j| j.source.trim().to_lowercase() == lower)
                    {
                        continue;
                    }
                    self.add_job(path, format.clone(), "Custom".into());
                    added += 1;
                }
                self.browse_selected.clear();
                if added > 0 {
                    self.browse_open = false;
                } else {
                    self.browse_error =
                        "No new files chosen. Click a file to tick it, or those files are already in the queue."
                            .to_string();
                }
            }
        }
    }
}

fn parse_fps_value(fps: &str) -> Option<String> {
    let t = fps.trim().to_lowercase();
    if t.is_empty() || t.starts_with("var") || t == "-" {
        return None;
    }
    let num = t.trim_end_matches("fps").trim();
    // keep only digits and dots (e.g. "23.976")
    let cleaned: String = num.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    if cleaned.is_empty() || cleaned == "." {
        None
    } else {
        Some(cleaned)
    }
}

fn video_encoder_for_format(format: &str) -> &'static str {
    let f = format.to_lowercase();
    if f.contains("uhd") {
        "libx265"
    } else if f.contains("prores") {
        "prores_ks"
    } else if f.contains("dnx") {
        "dnxhd"
    } else if f.contains("webm") || f.contains("vp9") {
        "libvpx-vp9"
    } else if f.contains("av1") {
        "libaom-av1"
    } else if f.contains("mpeg-2") || f.contains("dvd") || f.contains("m2v") {
        "mpeg2video"
    } else if f.contains("mpeg-4") {
        "mpeg4"
    } else if f.contains("hevc") || f.contains("h.265") {
        "libx265"
    } else if f.contains("gif") {
        "gif"
    } else {
        "libx264"
    }
}

/// Which of the known hardware encoders appear in one
/// `ffmpeg -encoders` listing. Pure text matching, so it can be
/// tested without a real ffmpeg.
fn parse_hw_encoders(listing: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in listing.lines() {
        for token in line.split_whitespace() {
            if HW_ENCODER_NAMES.contains(&token) && !found.iter().any(|e| e == token) {
                found.push(token.to_string());
            }
        }
    }
    found
}

/// Run `ffmpeg -encoders` on the given executable and return the
/// hardware encoders it offers (empty when ffmpeg cannot be run).
fn detect_hw_encoders(ffmpeg_exe: &str) -> Vec<String> {
    match tool_command(ffmpeg_exe)
        .args(["-hide_banner", "-encoders"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        Ok(out) => parse_hw_encoders(&String::from_utf8_lossy(&out.stdout)),
        Err(_) => Vec::new(),
    }
}

/// Encoder detection is cached per ffmpeg executable: an encode runs
/// on a background thread and must not re-list encoders for every job.
static HW_ENCODER_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(String, Vec<String>)>>> =
    std::sync::OnceLock::new();

fn hw_encoders_cached(ffmpeg_exe: &str) -> Vec<String> {
    let cache = HW_ENCODER_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((exe, encoders)) = guard.as_ref() {
            if exe == ffmpeg_exe {
                return encoders.clone();
            }
        }
    }
    let encoders = detect_hw_encoders(ffmpeg_exe);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((ffmpeg_exe.to_string(), encoders.clone()));
    }
    encoders
}

/// A friendly name for this PC's graphics card, best effort: NVIDIA's
/// own tool first, then the operating system's display adapter name,
/// then the encoder family that ffmpeg reported.
fn detect_gpu_name(encoders: &[String]) -> String {
    // NVIDIA: nvidia-smi ships with the driver and answers at once.
    if let Ok(out) = tool_command("nvidia-smi")
        .args([
            "--query-gpu=name",
            "--format=csv,noheader",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        if out.status.success() {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !name.is_empty() {
                return name.lines().next().unwrap_or(&name).trim().to_string();
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = tool_command("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_VideoController | Select-Object -First 1 -ExpandProperty Name)",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !name.is_empty() {
                    // The first adapter on a laptop is often the power-
                    // saving integrated one; still the honest answer
                    // for "the" display card is good enough here, and
                    // encoder choice is driven by ffmpeg's own list.
                    return name.lines().next().unwrap_or(&name).trim().to_string();
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = tool_command("system_profiler")
            .args(["SPDisplaysDataType"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let line = line.trim();
                    if let Some(rest) = line.strip_prefix("Chipset Model:") {
                        let name = rest.trim();
                        if !name.is_empty() {
                            return name.to_string();
                        }
                    }
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = tool_command("lspci")
            .args(["-nn"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let l = line.to_lowercase();
                    if l.contains("vga") || l.contains("3d controller") || l.contains("display") {
                        if let Some(idx) = line.find(':') {
                            if let Some(idx2) = line[idx + 1..].find(':') {
                                let name = line[idx + 1 + idx2 + 1..].trim();
                                // Drop the "[1002:...]" ids lspci -nn adds.
                                let name = name.split('[').next().unwrap_or(name).trim();
                                if !name.is_empty() {
                                    return name.to_string();
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Fall back to the family ffmpeg itself reported.
    for (suffix, label) in [
        ("_nvenc", "NVIDIA graphics card"),
        ("_qsv", "Intel graphics"),
        ("_amf", "AMD graphics"),
        ("_videotoolbox", "Apple graphics"),
        ("_vaapi", "Graphics card (VAAPI)"),
    ] {
        if encoders.iter().any(|e| e.ends_with(suffix)) {
            return label.to_string();
        }
    }
    String::new()
}

/// Full start-up detection for one ffmpeg executable.
fn spawn_gpu_detection(ffmpeg_exe: String) -> mpsc::Receiver<GpuInfo> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(detect_gpu(&ffmpeg_exe));
    });
    rx
}

fn detect_gpu(ffmpeg_exe: &str) -> GpuInfo {
    let encoders = hw_encoders_cached(ffmpeg_exe);
    let name = detect_gpu_name(&encoders);
    GpuInfo { name, encoders }
}

/// Pick the hardware encoder for a software encoder name, honouring
/// the chosen family (`engine`) and what ffmpeg actually offers
/// (`available`). "Auto" prefers NVIDIA, then Intel, then AMD, then
/// Apple, then Linux VAAPI. Returns None when the format has no
/// hardware encoder or none of the candidates is available — the
/// caller then uses the software encoder, so the picture is always
/// encoded one way or another.
fn pick_gpu_encoder(cpu_encoder: &str, engine: &str, available: &[String]) -> Option<String> {
    let candidates: &[&str] = match cpu_encoder {
        "libx264" => &[
            "h264_nvenc",
            "h264_qsv",
            "h264_amf",
            "h264_videotoolbox",
            "h264_vaapi",
        ],
        "libx265" => &[
            "hevc_nvenc",
            "hevc_qsv",
            "hevc_amf",
            "hevc_videotoolbox",
            "hevc_vaapi",
        ],
        "libaom-av1" => &[
            "av1_nvenc",
            "av1_qsv",
            "av1_amf",
            "av1_videotoolbox",
            "av1_vaapi",
        ],
        "libvpx-vp9" => &["vp9_qsv", "vp9_vaapi"],
        "prores_ks" => &["prores_videotoolbox"],
        _ => &[],
    };
    let wanted_suffix = if engine.to_lowercase().contains("nvidia") {
        Some("_nvenc")
    } else if engine.to_lowercase().contains("intel") {
        Some("_qsv")
    } else if engine.to_lowercase().contains("amd") {
        Some("_amf")
    } else if engine.to_lowercase().contains("apple") || engine.to_lowercase().contains("videotoolbox") {
        Some("_videotoolbox")
    } else if engine.to_lowercase().contains("vaapi") || engine.to_lowercase().contains("linux") {
        Some("_vaapi")
    } else {
        None
    };
    candidates
        .iter()
        .filter(|c| wanted_suffix.map(|s| c.ends_with(s)).unwrap_or(true))
        .find(|c| available.iter().any(|a| a == *c))
        .map(|c| c.to_string())
}

/// The hardware encoder this job should use, if any: none for stream
/// copy, image sequences, audio-only jobs and formats with no
/// hardware encoder, and none when the job (or the master switch it
/// copied) has graphics-card encoding off.
fn gpu_job_eligible(job: &Job) -> bool {
    job.use_gpu
        && job.export_video
        && !is_stream_copy_quality(&job.quality)
        && !is_audio_only_format(&job.format)
        && !is_image_sequence_format(&job.format)
        && !matches!(
            video_encoder_for_format(&job.format),
            "gif" | "mpeg2video" | "mpeg4" | "dnxhd" | "png" | "mjpeg" | "tiff" | "dpx"
        )
}

fn gpu_encoder_for_job(job: &Job, available: &[String]) -> Option<String> {
    if !gpu_job_eligible(job) {
        return None;
    }
    let cpu = video_encoder_for_format(&job.format);
    pick_gpu_encoder(cpu, &job.gpu_engine, available)
}

/// ffmpeg arguments for a hardware (GPU) encoder. Quality modes map
/// onto each family's own controls: constant-quality for VBR choices
/// (`-cq` on NVENC, `-global_quality` on Quick Sync, `-qp_i/-qp_p` on
/// AMF, `-q:v` on VideoToolbox) and the target bitrate (with its
/// caps already applied by the caller) for target-bitrate modes.
fn push_hw_encoder_args(
    args: &mut Vec<String>,
    encoder: &str,
    job: &Job,
    target_mode: bool,
    vbitrate: u32,
    crf: u32,
) {
    let quality = job.quality.to_lowercase();
    let is_uhd = job.format.to_lowercase().contains("uhd")
        || job.width >= 3800;
    let vbr = format!("{}k", vbitrate);
    let target_args = |args: &mut Vec<String>| {
        args.push("-b:v".into());
        args.push(vbr.clone());
        args.push("-maxrate".into());
        args.push(vbr.clone());
        args.push("-bufsize".into());
        args.push(format!("{}k", vbitrate * 2));
    };
    if encoder.ends_with("_nvenc") {
        args.push("-preset".into());
        args.push(
            if quality.contains("highest") {
                "p7"
            } else if quality.contains("medium") {
                "p3"
            } else if quality.contains("low") {
                "p1"
            } else if quality.contains("match source") {
                "p4"
            } else {
                "p5"
            }
            .into(),
        );
        if !quality.contains("low") {
            args.push("-tune".into());
            args.push("hq".into());
        }
        if is_uhd && encoder.starts_with("hevc") {
            args.push("-pix_fmt".into());
            args.push("yuv420p10le".into());
            args.push("-profile:v".into());
            args.push("main10".into());
            args.push("-tag:v".into());
            args.push("hvc1".into());
        } else {
            args.push("-pix_fmt".into());
            args.push("yuv420p".into());
        }
        if target_mode {
            target_args(args);
        } else {
            args.push("-b:v".into());
            args.push("0".into());
            args.push("-cq".into());
            args.push(crf.to_string());
        }
    } else if encoder.ends_with("_qsv") {
        args.push("-preset".into());
        args.push(
            if quality.contains("highest") {
                "slow"
            } else if quality.contains("medium") {
                "fast"
            } else if quality.contains("low") {
                "veryfast"
            } else {
                "medium"
            }
            .into(),
        );
        args.push("-pix_fmt".into());
        args.push("yuv420p".into());
        if target_mode {
            target_args(args);
        } else {
            args.push("-global_quality".into());
            args.push(crf.to_string());
        }
    } else if encoder.ends_with("_amf") {
        args.push("-quality".into());
        args.push(
            if quality.contains("highest") {
                "quality"
            } else if quality.contains("low") {
                "speed"
            } else {
                "balanced"
            }
            .into(),
        );
        args.push("-pix_fmt".into());
        args.push("yuv420p".into());
        if target_mode {
            args.push("-rc".into());
            args.push("vbr_peak".into());
            target_args(args);
        } else {
            args.push("-rc".into());
            args.push("cqp".into());
            args.push("-qp_i".into());
            args.push(crf.to_string());
            args.push("-qp_p".into());
            args.push(crf.to_string());
        }
    } else if encoder.ends_with("_videotoolbox") {
        args.push("-pix_fmt".into());
        args.push("yuv420p".into());
        if target_mode {
            args.push("-b:v".into());
            args.push(vbr);
        } else {
            args.push("-q:v".into());
            args.push(
                if quality.contains("highest") {
                    "85"
                } else if quality.contains("medium") {
                    "60"
                } else if quality.contains("low") {
                    "45"
                } else {
                    "70"
                }
                .into(),
            );
        }
        if encoder.starts_with("hevc") && is_uhd {
            args.push("-tag:v".into());
            args.push("hvc1".into());
        }
    } else if encoder.ends_with("_vaapi") {
        args.push("-pix_fmt".into());
        args.push("yuv420p".into());
        if target_mode {
            target_args(args);
        } else {
            args.push("-qp".into());
            args.push(crf.to_string());
        }
    }
}

fn audio_encoder_for_codec(codec: &str) -> &'static str {
    let c = codec.to_lowercase();
    // Atmos first: E-AC-3 JOC must not fall through to plain AC-3, and
    // TrueHD Atmos is copied unchanged with its object metadata.
    if c.contains("dolby atmos") && (c.contains("e-ac-3") || c.contains("joc")) {
        "eac3"
    } else if c.contains("dolby atmos") {
        "copy"
    } else if c.contains("copy") {
        "copy"
    } else if c.contains("mp3") {
        "libmp3lame"
    } else if c.contains("ac-3") || c.contains("ac3") {
        "ac3"
    } else if c.contains("dts-hd") {
        "copy"
    } else if c.contains("dts") {
        "dts"
    } else if c.contains("truehd") {
        "copy"
    } else if c.contains("lpcm") {
        "pcm_s24le"
    } else if c.contains("flac") {
        "flac"
    } else if c.contains("wav pcm 16") {
        "pcm_s16le"
    } else if c.contains("wav") {
        "pcm_s24le"
    } else if c.contains("aiff") {
        "pcm_s16be"
    } else if c.contains("vorbis") || c.contains("ogg") {
        "libvorbis"
    } else if c.contains("opus") {
        "libopus"
    } else if c.contains("mp2") {
        "mp2"
    } else {
        "aac"
    }
}

fn audio_is_lossless(codec: &str) -> bool {
    let c = codec.to_lowercase();
    // E-AC-3 JOC Atmos is a lossy streaming encode with a real bitrate.
    if c.contains("dolby atmos") && (c.contains("e-ac-3") || c.contains("joc")) {
        return false;
    }
    c.contains("lossless")
        || c.contains("copy")
        || c.contains("pcm")
        || c.contains("flac")
        || c.contains("lpcm")
        || c.contains("aiff")
}

/// Highest video bitrate (kbps) a disc format allows; 0 = no disc cap.
/// Published ceilings: DVD-Video MPEG-2 video alone may reach 9,800 kbps,
/// but 8,000 is the widely safe authoring limit (Encore's DVD maximum and
/// what nearly every player handles); Blu-ray video 40,000; Ultra HD
/// Blu-ray video about 82,000; AVCHD about 24,000.
fn disc_bitrate_cap(format: &str) -> u32 {
    let f = format.to_lowercase();
    if f.contains("uhd") {
        82000
    } else if f.contains("blu-ray") || f.contains("m2ts transport") {
        40000
    } else if f.contains("dvd") {
        8000
    } else if f.contains("avchd") || f.contains("mts (") {
        24000
    } else {
        0
    }
}

/// Highest combined video+audio bitrate (kbps) a disc format allows;
/// 0 = no disc cap. DVD-Video payload: 10,080 kbps raw, 9,800 used as the
/// safe authoring ceiling. Blu-ray transport stream: 48,000. Ultra HD
/// Blu-ray streams run up to about 128,000 on BD-66/100 (disc data rates
/// 92/123/144 Mbit/s include the container overhead).
fn disc_total_cap(format: &str) -> u32 {
    let f = format.to_lowercase();
    if f.contains("uhd") {
        128000
    } else if f.contains("blu-ray") || f.contains("m2ts transport") {
        48000
    } else if f.contains("dvd") {
        9800
    } else if f.contains("avchd") || f.contains("mts (") {
        40000
    } else {
        0
    }
}

/// Highest audio bitrate (kbps) allowed for this codec on a disc format;
/// 0 = no cap from the spec. DVD-Video: AC-3 up to 448, MP2 up to 912,
/// DTS up to about 1,536, PCM up to 6,144. Blu-ray/Ultra HD add AC-3/E-AC-3
/// up to 640/768. (Dolby Atmos E-AC-3 JOC is separately capped at 768.)
fn disc_audio_bitrate_cap(format: &str, codec: &str) -> u32 {
    let f = format.to_lowercase();
    let c = codec.to_lowercase();
    let is_disc = f.contains("dvd") || f.contains("blu-ray") || f.contains("avchd") || f.contains("mts");
    if !is_disc {
        return 0;
    }
    if c.contains("dolby atmos") && (c.contains("e-ac-3") || c.contains("joc")) {
        return 768;
    }
    if c.contains("mp2") || c.contains("mpeg audio") {
        return 912;
    }
    if c.contains("ac-3") || c.contains("ac3") || c.contains("eac3") {
        // DVD-Video AC-3 is capped at 448 kbps; Blu-ray allows 640.
        return if f.contains("dvd") && !f.contains("blu-ray") {
            448
        } else {
            640
        };
    }
    if c.contains("dts") {
        return 1536;
    }
    if c.contains("pcm") || c.contains("lpcm") {
        return if f.contains("dvd") && !f.contains("blu-ray") {
            6144
        } else {
            27648
        };
    }
    0
}

/// Estimated audio bitrate (kbps) a job will actually use: the capped
/// target when one is set, otherwise a planning estimate for lossless
/// audio (PCM from rate/bits/channels, FLAC/TrueHD/DTS-HD copy approx).
/// Returns 0 when no audio is exported.
fn job_audio_kbps_estimate(job: &Job) -> u32 {
    if !job.export_audio || is_m2v_format(&job.format) {
        return 0;
    }
    let cap = disc_audio_bitrate_cap(&job.format, &job.audio_codec);
    if job.audio_bitrate_kbps > 0 {
        let v = if cap > 0 {
            job.audio_bitrate_kbps.min(cap)
        } else {
            job.audio_bitrate_kbps
        };
        return v;
    }
    if is_atmos_joc_codec(&job.audio_codec) {
        return 768;
    }
    if !audio_is_lossless(&job.audio_codec) {
        return if channel_count(&job.audio_channels) > 2 {
            384
        } else {
            256
        };
    }
    let c = job.audio_codec.to_lowercase();
    let rate = if job.audio_sample_rate > 0 {
        job.audio_sample_rate as u32
    } else {
        48000
    };
    let channels = channel_count(&job.audio_channels).max(1);
    if c.contains("pcm") || c.contains("lpcm") || c.contains("aiff") {
        // Explicit "16-bit" stays 16; LPCM and 24-bit labels are 24-bit.
        let bits: u32 = if c.contains("16") { 16 } else { 24 };
        return (rate * bits * channels / 1000).max(256);
    }
    if c.contains("flac") {
        return 1200 * channels / 2;
    }
    // TrueHD / DTS-HD / copy: plan on a typical lossless stream share.
    3000
}

/// The video bitrate (kbps) a job will actually be encoded at: the
/// requested target, capped by the disc video ceiling and then by the
/// combined video+audio ceiling for its format.
fn effective_video_bitrate(job: &Job) -> u32 {
    let mut v = job.bitrate_kbps.max(100);
    let cap = disc_bitrate_cap(&job.format);
    if cap > 0 && v > cap {
        v = cap;
    }
    let total_cap = disc_total_cap(&job.format);
    if total_cap > 0 && job.export_audio {
        let a = job_audio_kbps_estimate(job);
        if a > 0 && v + a > total_cap {
            v = total_cap.saturating_sub(a).max(100);
        }
    }
    v
}

/// Picture sizes a disc format allows (width x height), largest first.
/// DVD-Video: 720x576 (PAL, 25 fps) or 720x480 (NTSC, 29.97 fps), plus the
/// smaller 704/352 variants (the full sizes are used here). Blu-ray:
/// 1920x1080, 1280x720, 720x576, 720x480 (1440x1080 also allowed by newer
/// profiles). Ultra HD Blu-ray adds 3840x2160. Empty = no disc rule.
fn disc_frame_sizes(format: &str) -> &'static [(u32, u32)] {
    let f = format.to_lowercase();
    if f.contains("uhd") {
        &[(3840, 2160), (1920, 1080), (1280, 720), (720, 576), (720, 480)]
    } else if f.contains("blu-ray") || f.contains("avchd") || f.contains("mts") || f.contains("m2ts") {
        &[(1920, 1080), (1280, 720), (720, 576), (720, 480)]
    } else if f.contains("dvd") {
        &[(720, 576), (720, 480)]
    } else {
        &[]
    }
}

/// Snap a requested picture size to one the disc format allows: DVD picks
/// PAL (720x576) for 25 fps sources and NTSC (720x480) otherwise; Blu-ray
/// and UHD keep an allowed size as-is, otherwise take the largest allowed
/// size that is not bigger than requested. Non-disc formats pass through.
fn spec_frame_size(format: &str, width: u32, height: u32, fps: &str) -> (u32, u32) {
    let sizes = disc_frame_sizes(format);
    if sizes.is_empty() || width < 16 || height < 16 {
        return (width, height);
    }
    let f = format.to_lowercase();
    if f.contains("dvd") && !f.contains("blu-ray") {
        let pal = fps.contains("25");
        return if pal { (720, 576) } else { (720, 480) };
    }
    if sizes.contains(&(width, height)) {
        return (width, height);
    }
    let area = width as u64 * height as u64;
    for &(w, h) in sizes {
        if (w as u64) * (h as u64) <= area {
            return (w, h);
        }
    }
    *sizes.last().unwrap()
}

const SPLIT_MODES: [&str; 3] = [
    "Single file (no split)",
    "Split to fit disc size",
    "Split into equal parts",
];

const AUTHORING_CHOICES: [&str; 3] = ["None", "Adobe Encore", "DiscCraft"];

/// Disc capacities offered for "split to fit disc size" / fit-to-disc.
/// Labels carry the marketed capacity; usable bytes below leave room for
/// filesystem/menu overhead.
const DISC_TARGETS: [&str; 7] = [
    "DVD-5 (4.7 GB)",
    "DVD-9 (8.5 GB)",
    "BD-25 (25 GB)",
    "BD-50 (50 GB)",
    "UHD BD-50 (50 GB)",
    "UHD BD-66 (66 GB)",
    "UHD BD-100 (100 GB)",
];

/// Usable payload bytes for a disc target label (about 93-95% of the
/// marketed capacity, leaving room for menus/filesystem).
fn disc_capacity_bytes(label: &str) -> u64 {
    // bytes = decimal GB * 1e9, rounded down to a usable share.
    let gb = |v: u64, share_pct: u64| v * 1_000_000_000 * share_pct / 100;
    let l = label.to_lowercase();
    if l.contains("100") {
        gb(100, 94)
    } else if l.contains("66") {
        gb(66, 94)
    } else if l.contains("50") {
        gb(50, 93)
    } else if l.contains("25") {
        gb(25, 92)
    } else if l.contains("8.5") || l.contains("dvd-9") {
        gb(8, 93) + 500_000_000 * 93 / 100
    } else if l.contains("4.7") || l.contains("dvd-5") || l.contains("dvd") {
        gb(4, 93) + 700_000_000 * 93 / 100
    } else {
        0
    }
}

/// Video bitrate (kbps) that makes `duration_secs` of this job fit the
/// disc capacity, keeping the job's audio and the disc's spec ceilings.
/// Returns 0 when the duration or capacity is unknown/too small.
fn fit_bitrate_kbps(job: &Job, duration_secs: f32, capacity_bytes: u64) -> u32 {
    if duration_secs <= 0.0 || capacity_bytes == 0 {
        return 0;
    }
    // 4% kept back for container/menu overhead inside the capacity.
    let usable_kbps = capacity_bytes as f64 * 0.96 * 8.0 / duration_secs as f64 / 1000.0;
    let audio = job_audio_kbps_estimate(job) as f64;
    let mut v = (usable_kbps - audio).floor() as i64;
    if v < 100 {
        return 0;
    }
    let cap = disc_bitrate_cap(&job.format);
    if cap > 0 && v > cap as i64 {
        v = cap as i64;
    }
    let total_cap = disc_total_cap(&job.format);
    if total_cap > 0 && v as u32 + job_audio_kbps_estimate(job) > total_cap {
        v = (total_cap - job_audio_kbps_estimate(job)) as i64;
    }
    if v < 100 {
        0
    } else {
        v as u32
    }
}

/// Segment length (seconds) for a split job, from its split mode, the
/// disc capacity (one part per disc at the planned total bitrate) or the
/// equal-parts count. 0 = no split (or duration unknown for equal parts;
/// disc-size mode can split a live encode by rate alone is not used, so
/// an unknown duration also yields 0 and the encode stays single-file).
fn split_seconds_for(job: &Job, duration_secs: f32) -> f32 {
    if job.split_mode.contains("equal parts") {
        let parts = job.split_parts.max(2) as f32;
        if duration_secs > 0.0 {
            duration_secs / parts
        } else {
            0.0
        }
    } else if job.split_mode.contains("fit disc") {
        let cap_bytes = disc_capacity_bytes(&job.split_disc);
        if cap_bytes == 0 {
            return 0.0;
        }
        let total_kbps = effective_video_bitrate(job) as f64
            + if job.export_audio {
                job_audio_kbps_estimate(job) as f64
            } else {
                0.0
            };
        if total_kbps <= 0.0 {
            return 0.0;
        }
        // One part holds about 93% of a disc (the same usable share used
        // for the capacities), so parts stay safely inside one disc.
        (cap_bytes as f64 * 8.0 / (total_kbps * 1000.0)) as f32
    } else {
        0.0
    }
}

/// Number of parts a split of this length produces (at least 1).
fn split_part_count(job: &Job, duration_secs: f32) -> u32 {
    let seg = split_seconds_for(job, duration_secs);
    if seg <= 0.0 || duration_secs <= 0.0 {
        if job.split_mode.contains("equal parts") {
            return job.split_parts.max(2);
        }
        return 1;
    }
    ((duration_secs as f64 / seg as f64).ceil() as u32).max(1)
}

/// ffmpeg segment-muxer output pattern: `Film_1.mpg` -> `Film_1_%03d.mpg`
/// (parts are Film_1_000.mpg, Film_1_001.mpg, ... in import order).
fn split_output_pattern(output: &str) -> String {
    let p = Path::new(output);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "part".to_string());
    let ext = p
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "mpg".to_string());
    let name = format!("{}_%03d.{}", stem, ext);
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(name).to_string_lossy().to_string()
        }
        _ => name,
    }
}

/// Path of split part `n` (0-based) for a plain output path.
fn split_part_path(output: &str, n: u32) -> String {
    let p = Path::new(output);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "part".to_string());
    let ext = p
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "mpg".to_string());
    let name = format!("{}_{:03}.{}", stem, n, ext);
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(name).to_string_lossy().to_string()
        }
        _ => name,
    }
}

/// File extension for the video-only authoring file of a format.
fn authoring_video_ext(format: &str) -> &'static str {
    let f = format.to_lowercase();
    if f.contains("mts (") {
        "mts"
    } else if f.contains("blu-ray") || f.contains("uhd") || f.contains("avchd") || f.contains("m2ts") {
        "m2ts"
    } else if f.contains("mpeg-2") || f.contains("dvd") {
        "mpg"
    } else {
        format_ext(format)
    }
}

/// File extension for the audio-only authoring file of a codec.
fn authoring_audio_ext(codec: &str) -> &'static str {
    let c = codec.to_lowercase();
    if c.contains("dolby atmos") && c.contains("truehd") {
        "thd"
    } else if c.contains("truehd") {
        "thd"
    } else if c.contains("dts-hd") {
        "dtshd"
    } else if c.contains("dts") {
        "dts"
    } else if c.contains("mp3") {
        "mp3"
    } else if c.contains("mp2") || c.contains("mpeg audio") {
        "mp2"
    } else if c.contains("flac") {
        "flac"
    } else if c.contains("vorbis") || c.contains("ogg") {
        "ogg"
    } else if c.contains("opus") {
        "opus"
    } else if c.contains("ac-3") || c.contains("ac3") || c.contains("e-ac-3") {
        "ac3"
    } else if c.contains("aiff") {
        "aif"
    } else if c.contains("wav") || c.contains("pcm") || c.contains("lpcm") {
        "wav"
    } else {
        "aac"
    }
}

fn authoring_path(output: &str, suffix: &str, ext: &str) -> String {
    let p = Path::new(output);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let name = format!("{}_{}.{}", stem, suffix, ext);
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(name).to_string_lossy().to_string()
        }
        _ => name,
    }
}

/// Video-only file for an authoring export (same stem, `_video` suffix).
fn authoring_video_path(output: &str, format: &str) -> String {
    authoring_path(output, "video", authoring_video_ext(format))
}

/// Audio-only file for an authoring export (same stem, `_audio` suffix).
fn authoring_audio_path(output: &str, codec: &str) -> String {
    authoring_path(output, "audio", authoring_audio_ext(codec))
}

/// Notes sheet written next to an authoring export: what each file is,
/// the disc spec it was encoded to, and how to import the pair (in
/// numbered order when split) into Adobe Encore or DiscCraft.
fn authoring_manifest_text(job: &Job, duration_secs: f32) -> String {
    let target = if job.authoring_export.is_empty() {
        "DiscCraft".to_string()
    } else {
        job.authoring_export.clone()
    };
    let video = authoring_video_path(&job.output, &job.format);
    let audio = authoring_audio_path(&job.output, &job.audio_codec);
    let (w, h) = spec_frame_size(&job.format, job.width, job.height, &job.fps);
    let parts = split_part_count(job, duration_secs);
    let mut part_lines = String::new();
    if parts > 1 {
        for n in 0..parts {
            part_lines.push_str(&format!(
                "  part {:03}: video {}  audio {}\n",
                n + 1,
                split_part_path(&video, n),
                split_part_path(&audio, n)
            ));
        }
    }
    format!(
        "ChimeraCraftHD authoring export for {target}\n\
         ======================================\n\
         Source: {src}\n\
         Video: {video}  ({fmt}, {w}x{h}, {fps}, {vbr} kbps)\n\
         Audio: {audio}  ({acodec}, {ach}, {ar} Hz{abr})\n\
         {split} \
         How to import:\n\
         - Import the video file and the audio file into {target} and place them together on the same timeline/track.\n\
         {parts} \
         - The streams already meet the disc limits for this format, so choose \"do not transcode\" / use-as-is in the authoring program when it offers that choice.\n\
         - Burn/author one disc per split part when the title was split to fit disc size.\n",
        src = job.source,
        fmt = job.format,
        w = w,
        h = h,
        fps = job.fps,
        vbr = effective_video_bitrate(job),
        audio = audio,
        acodec = job.audio_codec,
        ach = job.audio_channels,
        ar = job.audio_sample_rate,
        abr = if job.audio_bitrate_kbps > 0 {
            format!(", {} kbps", job.audio_bitrate_kbps)
        } else {
            String::new()
        },
        split = if parts > 1 {
            format!("Split into {parts} parts (numbered, in order).\n")
        } else {
            String::new()
        },
        parts = part_lines,
        target = target,
        video = video,
    )
}

fn sequence_output_path(dst: &str, format: &str) -> String {
    let f = format.to_lowercase();
    if !(f.contains("sequence") || f.contains("bitmap") || f.contains("targa")) {
        return dst.to_string();
    }
    let p = Path::new(dst);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "frame".to_string());
    let ext = format_ext(format);
    let name = format!("{}_%06d.{}", stem, ext);
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(name).to_string_lossy().to_string()
        }
        _ => name,
    }
}

/// H.264 level for a transport-stream (Blu-ray/AVCHD/M2TS) encode,
/// chosen from the output size and frame rate actually being encoded
/// so high-frame-rate pictures (e.g. a 50 fps 1080p source kept at
/// its own rate) do not break the level's macroblock-rate limit the
/// way a fixed Level 4.1 would (x264 warns "MB rate ... > level
/// limit" and strict players reject the stream).
fn ts_x264_level(job: &Job) -> &'static str {
    let (w, h) = spec_frame_size(&job.format, job.width, job.height, &job.fps);
    let fps: f32 = parse_fps_value(&job.fps)
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(25.0);
    let mb_rate = (((w + 15) / 16).max(1) as f32) * (((h + 15) / 16).max(1) as f32) * fps;
    if mb_rate > 522_240.0 {
        "5.0"
    } else if mb_rate > 245_760.0 {
        "4.2"
    } else {
        "4.1"
    }
}

/// The source video frame rate from ffprobe (e.g. "50/1" -> 50.0),
/// used to give "var. fps" (Match Source) transport-stream jobs the
/// real rate before encoding, so the H.264 level and the output
/// timing are right for high-frame-rate sources.
fn probe_source_fps(ffprobe_exe: &str, src: &str) -> Option<f32> {
    if ffprobe_exe.trim().is_empty() {
        return None;
    }
    let out = tool_command(ffprobe_exe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=avg_frame_rate",
            "-of",
            "csv=p=0",
            src,
        ])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let s = text.trim();
    if let Some((n, d)) = s.split_once('/') {
        let n: f32 = n.trim().parse().ok()?;
        let d: f32 = d.trim().parse().ok()?;
        if n > 0.0 && d > 0.0 {
            return Some(n / d);
        }
        return None;
    }
    s.parse::<f32>().ok().filter(|v| *v > 0.0)
}

/// A plain frame-rate label for a probed rate ("29.97 fps", "50 fps").
fn fps_label(fps: f32) -> String {
    let known: [(f32, &str); 9] = [
        (23.976, "23.976"),
        (24.0, "24"),
        (25.0, "25"),
        (29.97, "29.97"),
        (30.0, "30"),
        (48.0, "48"),
        (50.0, "50"),
        (59.94, "59.94"),
        (60.0, "60"),
    ];
    for (v, name) in known {
        if (fps - v).abs() < 0.15 {
            return format!("{} fps", name);
        }
    }
    format!("{} fps", fps.round())
}

/// Build the ffmpeg argument list for a job. `pass` is 0 for a normal encode,
/// 1 for the silent first pass of a two-pass encode and 2 for its second pass.
fn build_ffmpeg_args(job: &Job, output: &str, pass: u8, passlog: &str) -> Vec<String> {
    build_ffmpeg_args_gpu(job, output, pass, passlog, None)
}

/// Build the argument list, optionally using a hardware (GPU) encoder
/// instead of the software one. `gpu_encoder` comes from
/// `gpu_encoder_for_job`; None means the regular processor. Hardware
/// encoders have no libx264-style two-pass mode, so callers run them
/// in a single pass even for two-pass quality choices (the target
/// bitrate or constant quality still applies).
fn build_ffmpeg_args_gpu(
    job: &Job,
    output: &str,
    pass: u8,
    passlog: &str,
    gpu_encoder: Option<&str>,
) -> Vec<String> {
    let fmt = job.format.to_lowercase();
    let audio_only = is_audio_only_format(&job.format);
    let image_seq = is_image_sequence_format(&job.format) && !audio_only;
    let is_gif = fmt.contains("gif");
    // Stream Copy quality: a remux — picture and sound pass through
    // unchanged into the new container (no filters, no bitrates).
    let stream_copy = is_stream_copy_quality(&job.quality);
    // .m2v is a video-only elementary stream: never write sound into it.
    let is_m2v = is_m2v_format(&job.format);
    let want_video = job.export_video && !audio_only && pass != 255;
    let want_audio = job.export_audio && !image_seq && !is_gif && pass != 1 && !is_m2v;

    let mut args: Vec<String> = vec!["-y".into(), "-nostdin".into()];
    // Linux VAAPI needs its device created before the input; the
    // other hardware encoders (NVENC, Quick Sync, AMF, VideoToolbox)
    // set up their own device when the encoder is opened.
    if let Some(enc) = gpu_encoder {
        if enc.ends_with("_vaapi") {
            args.push("-init_hw_device".into());
            args.push("vaapi=hw:/dev/dri/renderD128".into());
            args.push("-filter_hw_device".into());
            args.push("hw".into());
        }
    }
    args.push("-i".into());
    args.push(job.source.clone());

    if want_video {
        let encoder: String = if stream_copy {
            "copy".into()
        } else if image_seq {
            match format_ext(&job.format) {
                "png" => "png",
                "jpg" => "mjpeg",
                "tif" => "tiff",
                "dpx" => "dpx",
                _ => "png",
            }
            .into()
        } else if let Some(hw) = gpu_encoder {
            hw.to_string()
        } else {
            video_encoder_for_format(&job.format).into()
        };
        args.push("-c:v".into());
        args.push(encoder.clone());

        // Filters: scale to the chosen size (even dimensions) and, when a
        // fixed frame rate was picked, convert to that frame rate.
        let mut filters: Vec<String> = Vec::new();
        if !stream_copy && job.width >= 16 && job.height >= 16 {
            // Disc formats snap to a size the disc spec allows (DVD:
            // 720x576 PAL / 720x480 NTSC; Blu-ray/UHD: the allowed set).
            let (sw, sh) = spec_frame_size(&job.format, job.width, job.height, &job.fps);
            let w = (sw / 2 * 2).max(16);
            let h = (sh / 2 * 2).max(16);
            filters.push(format!("scale={}:{}:flags=lanczos", w, h));
        }
        if let Some(fps) = parse_fps_value(&job.fps) {
            if !stream_copy && (is_gif || image_seq || !job.fps.to_lowercase().starts_with("var")) {
                filters.push(format!("fps={}", fps));
            }
        }
        // VAAPI encodes from device frames, so the scaled software
        // picture is uploaded to the graphics card at the end of the
        // filter chain.
        if !stream_copy && encoder.ends_with("_vaapi") {
            filters.push("format=nv12".into());
            filters.push("hwupload".into());
        }
        if !filters.is_empty() {
            args.push("-vf".into());
            args.push(filters.join(","));
        }

        let quality = job.quality.to_lowercase();
        let target_mode = quality.contains("target bitrate");
        // Disc formats never exceed their published ceilings: the video
        // cap and the combined video+audio cap for the format.
        let vbitrate = effective_video_bitrate(job);
        let crf: u32 = if quality.contains("highest") {
            12
        } else if quality.contains("medium") {
            21
        } else if quality.contains("low") {
            26
        } else if quality.contains("match source") {
            18
        } else {
            16 // High Quality (VBR) and the default
        };
        let speed = if quality.contains("highest") {
            "slow"
        } else if quality.contains("medium") {
            "fast"
        } else if quality.contains("low") {
            "veryfast"
        } else {
            "medium"
        };

        match encoder.as_str() {
            "libx264" => {
                args.push("-preset".into());
                args.push(speed.into());
                args.push("-pix_fmt".into());
                args.push("yuv420p".into());
                if is_ts_format(&job.format) {
                    args.push("-profile:v".into());
                    args.push("high".into());
                    args.push("-level".into());
                    args.push(ts_x264_level(job).into());
                }
                if target_mode {
                    args.push("-b:v".into());
                    args.push(format!("{}k", vbitrate));
                    args.push("-maxrate".into());
                    args.push(format!("{}k", vbitrate));
                    args.push("-bufsize".into());
                    args.push(format!("{}k", vbitrate * 2));
                } else {
                    args.push("-crf".into());
                    args.push(crf.to_string());
                }
            }
            "libx265" => {
                args.push("-preset".into());
                args.push(speed.into());
                if fmt.contains("uhd") {
                    args.push("-pix_fmt".into());
                    args.push("yuv420p10le".into());
                    args.push("-profile:v".into());
                    args.push("main10".into());
                    args.push("-tag:v".into());
                    args.push("hvc1".into());
                } else {
                    args.push("-pix_fmt".into());
                    args.push("yuv420p".into());
                }
                if target_mode {
                    args.push("-b:v".into());
                    args.push(format!("{}k", vbitrate));
                    args.push("-maxrate".into());
                    args.push(format!("{}k", vbitrate));
                    args.push("-bufsize".into());
                    args.push(format!("{}k", vbitrate * 2));
                } else {
                    args.push("-crf".into());
                    args.push((crf + 2).to_string());
                }
            }
            "mpeg2video" => {
                args.push("-pix_fmt".into());
                args.push("yuv420p".into());
                args.push("-flags".into());
                args.push("+ilme+ildct".into());
                if target_mode {
                    args.push("-b:v".into());
                    args.push(format!("{}k", vbitrate));
                    args.push("-maxrate".into());
                    args.push(format!("{}k", vbitrate));
                    args.push("-bufsize".into());
                    args.push(format!("{}k", vbitrate * 2));
                } else {
                    let q = if quality.contains("highest") {
                        2
                    } else if quality.contains("medium") {
                        5
                    } else if quality.contains("low") {
                        8
                    } else {
                        3
                    };
                    args.push("-qscale:v".into());
                    args.push(q.to_string());
                }
            }
            "prores_ks" => {
                args.push("-profile:v".into());
                if quality.contains("medium") {
                    args.push("2".into());
                } else if quality.contains("low") {
                    args.push("1".into());
                } else {
                    args.push("3".into());
                }
            }
            "dnxhd" => {
                args.push("-profile:v".into());
                if quality.contains("medium") {
                    args.push("dnxhr_sq".into());
                } else if quality.contains("low") {
                    args.push("dnxhr_lb".into());
                } else {
                    args.push("dnxhr_hq".into());
                }
            }
            "libvpx-vp9" => {
                args.push("-b:v".into());
                if target_mode {
                    args.push(format!("{}k", vbitrate));
                } else {
                    args.push("0".into());
                    args.push("-crf".into());
                    args.push(crf.to_string());
                }
                args.push("-cpu-used".into());
                args.push(if quality.contains("highest") { "2".into() } else { "4".into() });
            }
            "libaom-av1" => {
                if target_mode {
                    args.push("-b:v".into());
                    args.push(format!("{}k", vbitrate));
                } else {
                    args.push("-crf".into());
                    args.push(crf.to_string());
                    args.push("-b:v".into());
                    args.push("0".into());
                }
                args.push("-cpu-used".into());
                args.push("6".into());
            }
            "mpeg4" => {
                if target_mode {
                    args.push("-b:v".into());
                    args.push(format!("{}k", vbitrate));
                } else {
                    let q = if quality.contains("highest") { 2 } else if quality.contains("medium") { 5 } else if quality.contains("low") { 8 } else { 3 };
                    args.push("-qscale:v".into());
                    args.push(q.to_string());
                }
            }
            "gif" => {
                args.push("-loop".into());
                args.push("0".into());
            }
            e if e.ends_with("_nvenc")
                || e.ends_with("_qsv")
                || e.ends_with("_amf")
                || e.ends_with("_videotoolbox")
                || e.ends_with("_vaapi") =>
            {
                push_hw_encoder_args(&mut args, e, job, target_mode, vbitrate, crf);
            }
            _ => {}
        }

        // Two-pass bookkeeping is a software-encoder feature; the
        // hardware encoders run in one pass (see run_one_encode).
        if gpu_encoder.is_none() && (pass == 1 || pass == 2) {
            args.push("-pass".into());
            args.push(pass.to_string());
            args.push("-passlogfile".into());
            args.push(passlog.to_string());
        }
        if pass != 1
            && !stream_copy
            && job.split_seconds <= 0.0
            && (is_ts_format(&job.format) || fmt.contains("uhd"))
        {
            // Blu-ray transport streams want these settings. (When
            // splitting, the segment muxer wraps the same format below.)
            args.push("-f".into());
            args.push("mpegts".into());
        } else if pass != 1 && job.split_seconds <= 0.0 && is_m2v {
            // .m2v is the raw MPEG-2 video elementary stream: ask for
            // that muxer by name so the file is right even if the
            // output name was changed by hand. (With stream copy the
            // copied picture goes into the same raw stream.)
            args.push("-f".into());
            args.push("mpeg2video".into());
        }
    } else {
        args.push("-vn".into());
    }

    if want_audio {
        let mut encoder = if stream_copy {
            "copy"
        } else {
            audio_encoder_for_codec(&job.audio_codec)
        };
        // A Blu-ray/M2TS transport stream cannot carry generic PCM
        // (pcm_s16le/pcm_s24le): FFmpeg either refuses it ("not
        // currently supported by any muxer") or writes it as an
        // unplayable private stream with no sound a player can
        // decode. Blu-ray PCM must go in as pcm_bluray. This only
        // applies when the sound really lands in a transport
        // stream — authoring-export audio files (.wav/.ac3) keep
        // plain PCM.
        let out_name_l = output.to_lowercase();
        let out_is_ts = out_name_l.ends_with(".mts")
            || out_name_l.ends_with(".m2ts")
            || out_name_l.ends_with(".ts");
        if !stream_copy
            && (out_is_ts || (is_ts_format(&job.format) && job.export_video))
            && encoder.starts_with("pcm_")
        {
            encoder = "pcm_bluray";
        }
        args.push("-c:a".into());
        args.push(encoder.into());
        if encoder != "copy" {
            if is_atmos_joc_codec(&job.audio_codec) {
                // Dolby Atmos streaming: E-AC-3 JOC carries the bed channels
                // plus height objects, so name the full layout (e.g. 5.1.4)
                // and use the standard Atmos streaming bitrate/rate.
                if let Some(layout) = atmos_layout(&job.audio_channels) {
                    args.push("-channel_layout".into());
                    args.push(layout.into());
                } else {
                    args.push("-ac".into());
                    args.push(channel_count(&job.audio_channels).to_string());
                }
                args.push("-ar".into());
                args.push("48000".into());
                let abr = if job.audio_bitrate_kbps > 0 {
                    job.audio_bitrate_kbps.min(768)
                } else {
                    768
                };
                args.push("-b:a".into());
                args.push(format!("{}k", abr));
            } else {
                let mut channels = channel_count(&job.audio_channels);
                if encoder == "libmp3lame" && channels > 2 {
                    channels = 2;
                }
                if encoder == "ac3" && channels > 6 {
                    channels = 6;
                }
                if channels > 0 {
                    args.push("-ac".into());
                    args.push(channels.to_string());
                }
                let mut rate = job.audio_sample_rate;
                if fmt.contains("dvd") {
                    rate = 48000; // DVD sound is 48 kHz
                }
                if encoder == "pcm_bluray" && !matches!(rate, 48000 | 96000 | 192000) {
                    rate = 48000; // Blu-ray PCM is 48/96/192 kHz only
                }
                if rate > 0 {
                    args.push("-ar".into());
                    args.push(rate.to_string());
                }
                if !audio_is_lossless(&job.audio_codec) && job.audio_bitrate_kbps > 0 {
                    // Disc spec audio ceilings (e.g. DVD AC-3 at 448 kbps).
                    let acap = disc_audio_bitrate_cap(&job.format, &job.audio_codec);
                    let abr = if acap > 0 {
                        job.audio_bitrate_kbps.min(acap)
                    } else {
                        job.audio_bitrate_kbps
                    };
                    args.push("-b:a".into());
                    args.push(format!("{}k", abr));
                }
            }
            if encoder == "flac" {
                args.push("-compression_level".into());
                args.push(if job.quality.to_lowercase().contains("highest") { "8".into() } else { "5".into() });
            }
        }
    } else if !audio_only {
        args.push("-an".into());
    }

    if pass == 1 {
        args.push("-f".into());
        args.push("null".into());
        args.push("NUL".into());
    } else if job.split_seconds > 0.0 {
        // Split encode: the segment muxer writes a numbered part every
        // segment_time seconds (output is a %03d pattern), each part a
        // complete file that can be authored onto its own disc.
        let secs = job.split_seconds;
        let secs_s = if (secs - secs.round()).abs() < 0.01 {
            format!("{}", secs.round() as u64)
        } else {
            format!("{:.1}", secs)
        };
        let seg_fmt = if output.to_lowercase().ends_with(".m2ts")
            || output.to_lowercase().ends_with(".mts")
            || output.to_lowercase().ends_with(".ts")
        {
            "mpegts"
        } else if output.to_lowercase().ends_with(".m2v") {
            "mpeg2video"
        } else if output.to_lowercase().ends_with(".mpg") {
            "mpeg"
        } else if output.to_lowercase().ends_with(".mkv") {
            "matroska"
        } else {
            "mp4"
        };
        args.push("-f".into());
        args.push("segment".into());
        args.push("-segment_time".into());
        args.push(secs_s);
        args.push("-reset_timestamps".into());
        args.push("1".into());
        args.push("-segment_format".into());
        args.push(seg_fmt.into());
        args.push(output.to_string());
    } else {
        // MP4/MOV get their index up front so the file streams nicely;
        // a real re-encode at 4K also has a quite different size.
        let out_l = output.to_lowercase();
        if out_l.ends_with(".mp4") || out_l.ends_with(".mov") || out_l.ends_with(".m4a") {
            args.push("-movflags".into());
            args.push("+faststart".into());
        }
        args.push(output.to_string());
    }
    args
}

/// How far into the media one piece of ffmpeg output reports the
/// encode has got, in seconds. Understands both report styles:
/// the machine-readable `-progress` blocks (`out_time_us=` /
/// `out_time_ms=` — both are really microseconds despite the name)
/// and the human stats line (`... time=HH:MM:SS.ss ...`). When a
/// piece holds several `time=` values the last one wins, as it is
/// the newest.
fn ffmpeg_segment_secs(segment: &str) -> Option<f32> {
    for key in ["out_time_us=", "out_time_ms="] {
        if let Some(pos) = segment.find(key) {
            let token = segment[pos + key.len()..]
                .split_whitespace()
                .next()
                .unwrap_or("");
            if let Ok(v) = token.parse::<f64>() {
                if v >= 0.0 {
                    return Some((v / 1_000_000.0) as f32);
                }
            }
            // A negative/garbled value at the very start: keep
            // looking at the stats form below rather than guessing.
        }
    }
    let pos = segment.rfind("time=")?;
    let rest = &segment[pos + 5..];
    let token = rest.split_whitespace().next().unwrap_or("");
    parse_ffmpeg_time(token.trim_end_matches(['\r', '\n']))
}

/// The media length ffmpeg prints in its input header
/// (`Duration: HH:MM:SS.ss, ...`). Used when ffprobe/the built-in
/// probe could not tell us the length, so progress can still be
/// shown instead of sitting at 0% for the whole encode.
fn ffmpeg_segment_duration(segment: &str) -> Option<f32> {
    let pos = segment.find("Duration:")?;
    let rest = &segment[pos + "Duration:".len()..];
    let token = rest
        .trim_start()
        .split(|c: char| c == ',' || c.is_whitespace())
        .next()
        .unwrap_or("");
    parse_ffmpeg_time(token)
}

/// Feed every piece of an ffmpeg stderr stream to `on_segment` as
/// soon as it arrives.
///
/// This is the fix for the frozen progress bar: ffmpeg's stats
/// line ends with a carriage return (`\r`), not a newline, so the
/// old `BufRead::lines()` reader waited for a `\n` that rarely
/// came and reported nothing until the encode was nearly over.
/// Read raw chunks instead and split on either ending, keeping a
/// partial tail for the next chunk. Returns false only when the
/// callback asks to stop (the receiver went away).
fn pump_ffmpeg_progress<R: Read>(reader: R, on_segment: &mut dyn FnMut(&str) -> bool) -> bool {
    let mut reader = reader;
    let mut pending = String::new();
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                while let Some(idx) = pending.find(|c| c == '\r' || c == '\n') {
                    let segment: String = pending.drain(..=idx).collect();
                    let segment = segment.trim_end_matches(['\r', '\n']);
                    if !segment.is_empty() && !on_segment(segment) {
                        return false;
                    }
                }
                // ffmpeg lines are short; a very long unterminated
                // tail is handed over anyway rather than growing
                // without bound.
                if pending.len() > 8192 {
                    let segment = std::mem::take(&mut pending);
                    if !on_segment(segment.trim()) {
                        return false;
                    }
                }
            }
            Err(_) => break,
        }
    }
    let tail = pending.trim();
    if !tail.is_empty() {
        return on_segment(tail);
    }
    true
}

fn run_ffmpeg_pass(exe: &str, args: &[String], total_secs: f32, offset: f32, scale: f32, tx: &mpsc::Sender<EncodeMsg>) -> bool {
    // Ask ffmpeg for machine-readable progress blocks on stderr as
    // well as its usual stats line; both are parsed below, so the
    // bar keeps moving whichever form a given build emits.
    let mut full_args: Vec<String> = vec!["-progress".into(), "pipe:2".into()];
    full_args.extend(args.iter().cloned());
    let mut child = match tool_command(exe).args(&full_args).stdout(Stdio::null()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(_) => return false,
    };
    let _running = RunningChild::register(&mut child);
    let mut total = total_secs;
    let mut last_permille: i32 = -1;
    let keep_going = if let Some(stderr) = child.stderr.take() {
        pump_ffmpeg_progress(stderr, &mut |segment| {
            if total <= 0.0 {
                if let Some(d) = ffmpeg_segment_duration(segment) {
                    if d > 0.0 {
                        total = d;
                    }
                }
            }
            if total > 0.0 {
                if let Some(secs) = ffmpeg_segment_secs(segment) {
                    let p = (offset + scale * (secs / total)).clamp(0.0, 1.0);
                    // Report each changed tenth of a percent once;
                    // ffmpeg repeats the same time in several lines.
                    let permille = (p * 1000.0).round() as i32;
                    if permille != last_permille {
                        last_permille = permille;
                        if tx.send(EncodeMsg::Progress(p)).is_err() {
                            return false;
                        }
                    }
                }
            }
            true
        })
    } else {
        true
    };
    if !keep_going {
        let _ = child.kill();
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// One ffmpeg encode of `job` to `out_path` (honouring two-pass quality
/// and splitting), reporting progress into the [offset, offset+scale]
/// slice of the overall job.
fn run_one_encode(
    job: &Job,
    out_path: &str,
    ffmpeg_exe: &str,
    total_secs: f32,
    offset: f32,
    scale: f32,
    tx: &mpsc::Sender<EncodeMsg>,
) -> bool {
    let encoder = video_encoder_for_format(&job.format);
    let two_pass_capable = matches!(encoder, "libx264" | "libx265" | "mpeg2video" | "libvpx-vp9" | "libaom-av1" | "mpeg4");
    // Graphics-card encode when the job asks for it and this ffmpeg
    // offers a hardware encoder for the format. The encoder list is
    // detected once per ffmpeg executable and cached.
    let gpu_encoder = if gpu_job_eligible(job) {
        let available = hw_encoders_cached(ffmpeg_exe);
        gpu_encoder_for_job(job, &available)
    } else {
        None
    };
    // Hardware encoders run in a single pass, so a two-pass choice
    // becomes a one-pass graphics-card encode at the same bitrate /
    // quality instead of two slow passes.
    let two_pass = job.quality.to_lowercase().contains("2-pass")
        && two_pass_capable
        && gpu_encoder.is_none()
        && job.export_video
        && !is_audio_only_format(&job.format)
        && !is_image_sequence_format(&job.format);
    if two_pass {
        let base = out_path.replace("%03d", "").trim_end_matches('.').to_string();
        let passlog = format!("{}.passlog", base);
        let args1 = build_ffmpeg_args(job, out_path, 1, &passlog);
        if run_ffmpeg_pass(ffmpeg_exe, &args1, total_secs, offset, scale * 0.5, tx) {
            let args2 = build_ffmpeg_args(job, out_path, 2, &passlog);
            run_ffmpeg_pass(ffmpeg_exe, &args2, total_secs, offset + scale * 0.5, scale * 0.5, tx)
        } else {
            false
        }
    } else if let Some(hw) = &gpu_encoder {
        let _ = tx.send(EncodeMsg::Note(format!(
            "Encoding on the graphics card ({}).",
            GpuInfo::family_label(hw)
        )));
        let args = build_ffmpeg_args_gpu(job, out_path, 0, "", Some(hw));
        if run_ffmpeg_pass(ffmpeg_exe, &args, total_secs, offset, scale, tx) {
            true
        } else {
            // The graphics card could not do this encode (no such
            // device, an old driver, a format quirk...). Finish the
            // file on the regular processor instead of failing, and
            // say so in the Encoding panel. The output is rewritten
            // from scratch (`-y`), so no half-written GPU file remains.
            let _ = tx.send(EncodeMsg::Note(
                "The graphics card could not encode this file, so the regular processor is finishing it instead."
                    .into(),
            ));
            let args = build_ffmpeg_args(job, out_path, 0, "");
            run_ffmpeg_pass(ffmpeg_exe, &args, total_secs, offset, scale, tx)
        }
    } else {
        let args = build_ffmpeg_args(job, out_path, 0, "");
        run_ffmpeg_pass(ffmpeg_exe, &args, total_secs, offset, scale, tx)
    }
}

fn run_ffmpeg_encode(job: Job, tx: mpsc::Sender<EncodeMsg>, ffmpeg_exe: &str, ffprobe_exe: &str) {
    let src = job.source.clone();
    let dst = job.output.clone();
    // Total duration via ffprobe when available, else the built-in MP4
    // box reader (progress reporting only; the encode itself is ffmpeg's).
    let mut total_secs: f32 = 0.0;
    if !ffprobe_exe.is_empty() {
        if let Ok(out) = tool_command(ffprobe_exe)
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", &src])
            .output()
        {
            if let Ok(s) = String::from_utf8(out.stdout) {
                total_secs = s.trim().parse::<f32>().unwrap_or(0.0);
            }
        }
    }
    if total_secs <= 0.0 {
        total_secs = probe_mp4(Path::new(&src)).duration_secs;
    }
    if let Some(parent) = Path::new(&dst).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut job = job;
    // Transport-stream jobs at "var. fps" (Match Source rate) need the
    // source's real frame rate before encoding: a 50 fps source would
    // otherwise be squeezed into a Level 4.1 picture it cannot fit.
    if is_ts_format(&job.format) && job.fps.trim().to_lowercase().starts_with("var") {
        if let Some(f) = probe_source_fps(ffprobe_exe, &src) {
            job.fps = fps_label(f);
        }
    }
    // Splitting: work out the segment length now that the duration (and
    // so the disc-fit/equal-parts maths) is known.
    job.split_seconds = split_seconds_for(&job, total_secs);
    let authoring = !job.authoring_export.trim().is_empty()
        && !job.authoring_export.to_lowercase().contains("none")
        && job.export_video
        && job.export_audio
        && !is_audio_only_format(&job.format)
        && !is_image_sequence_format(&job.format);
    let ok = if authoring {
        // Encore / DiscCraft export: a video-only file and an audio-only
        // file with matching names (each split into numbered parts at
        // the same cuts when splitting is on), plus a notes sheet.
        let mut vjob = job.clone();
        vjob.export_audio = false;
        vjob.output = authoring_video_path(&job.output, &job.format);
        let vout = if job.split_seconds > 0.0 {
            split_output_pattern(&vjob.output)
        } else {
            sequence_output_path(&vjob.output, &vjob.format)
        };
        let vok = run_one_encode(&vjob, &vout, ffmpeg_exe, total_secs, 0.0, 0.5, &tx);
        let mut ajob = job.clone();
        ajob.export_video = false;
        ajob.output = authoring_audio_path(&job.output, &job.audio_codec);
        let aout = if job.split_seconds > 0.0 {
            split_output_pattern(&ajob.output)
        } else {
            ajob.output.clone()
        };
        let aok = vok && run_one_encode(&ajob, &aout, ffmpeg_exe, total_secs, 0.5, 0.5, &tx);
        if aok {
            let manifest_path = authoring_path(&job.output, "authoring", "txt");
            let _ = std::fs::write(&manifest_path, authoring_manifest_text(&job, total_secs));
        }
        vok && aok
    } else {
        let out_path = if job.split_seconds > 0.0 {
            split_output_pattern(&sequence_output_path(&dst, &job.format))
        } else {
            sequence_output_path(&dst, &job.format)
        };
        run_one_encode(&job, &out_path, ffmpeg_exe, total_secs, 0.0, 1.0, &tx)
    };
    let _ = tx.send(EncodeMsg::Finished(ok));
}

// ---------- splitter / muxer (stream-copy tools for existing files) ----------
//
// These tools never re-encode: picture and sound are copied as they
// are, so splitting a 2-hour MTS or joining its parts back together
// takes seconds and loses nothing. For plain transport-stream files
// (.mts/.m2ts/.ts) splitting and joining even work without ffmpeg, by
// copying whole TS packets (188 bytes for .mts/.ts, 192 for .m2ts).

/// One track inside a media file, as listed by ffprobe/ffmpeg for the
/// Demux mode and the tsMuxer-style input list: picture, sound or
/// subtitles, with a tick for "include it", its own delay in
/// milliseconds (tsMuxer shifts each track separately) and an editable
/// language tag written into the muxed file.
#[derive(Clone, Debug)]
struct MediaStream {
    index: u32,
    kind: String, // "video" | "audio" | "subtitle"
    codec: String,
    width: u32,
    height: u32,
    channels: u32,
    language: String,
    selected: bool,
    delay_ms: i64,
    /// The id tsMuxeR uses for this track: the PID in .ts/.m2ts/.mts
    /// files, otherwise the 1-based track number (0 = not known; index + 1
    /// is used then).
    track_id: u32,
}

/// One file in the tsMuxer-style input list, with the tracks found inside.
#[derive(Clone, Debug, Default)]
struct MuxInput {
    path: String,
    streams: Vec<MediaStream>,
    duration_secs: f32,
    size_bytes: u64,
    error: String,
}

#[derive(Clone, Debug)]
struct SplitterJob {
    mode: String, // "mux" | "split" | "join" | "combine" | "demux"
    source: String,
    audio: String,
    subtitle: String,
    files: Vec<String>,
    output: String,
    split_by: String, // "none" | "time" | "parts" | "size"
    segment_secs: f32,
    parts: u32,
    size_mb: u32,
    streams: Vec<MediaStream>,
    mux_inputs: Vec<MuxInput>,
    chapters: String,
    /// Keep only this stretch (start, end in seconds) - tsMuxeR-style cutting.
    cut: Option<(f32, f32)>,
}

/// Put a cut (`-ss start -to end`) in front of the output path, which is
/// always the last ffmpeg argument.
fn insert_cut_args(args: &mut Vec<String>, cut: Option<(f32, f32)>) {
    let Some((start, end)) = cut else { return };
    let at = args.len().saturating_sub(1);
    let mut extra = Vec::new();
    if start > 0.0 {
        extra.push("-ss".to_string());
        extra.push(format!("{:.3}", start));
    }
    if end > start {
        extra.push("-to".to_string());
        extra.push(format!("{:.3}", end));
    }
    for (i, a) in extra.into_iter().enumerate() {
        args.insert(at + i, a);
    }
}

fn path_ext_lower(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn is_ts_path(path: &str) -> bool {
    matches!(path_ext_lower(path).as_str(), "mts" | "m2ts" | "ts")
}

/// Bytes per transport-stream packet: 192 in Blu-ray .m2ts files
/// (188 bytes of TS plus a 4-byte arrival timestamp), 188 elsewhere.
fn ts_packet_size(path: &str) -> u64 {
    if path_ext_lower(path) == "m2ts" {
        192
    } else {
        188
    }
}

fn ts_align_up(n: u64, packet: u64) -> u64 {
    if packet == 0 {
        n
    } else {
        ((n + packet - 1) / packet) * packet
    }
}

/// Inner container format for the ffmpeg segment muxer, by extension.
fn container_segment_format(path: &str) -> Option<&'static str> {
    match path_ext_lower(path).as_str() {
        "mts" | "m2ts" | "ts" => Some("mpegts"),
        "m2v" => Some("mpeg2video"),
        "mkv" => Some("matroska"),
        "mpg" | "mpeg" => Some("mpeg"),
        "mp4" | "mov" | "m4v" => Some("mp4"),
        "avi" => Some("avi"),
        "webm" => Some("webm"),
        _ => None,
    }
}

/// "1:23:45" (hours only when there are any).
fn fmt_clock(secs: f32) -> String {
    let s = secs.max(0.0) as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Suggested output name for the first muxed input: same folder, `_muxed`
/// added, container chosen from the source ending.
fn mux_output_suggestion(first: &str) -> String {
    let p = Path::new(first);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let ext = match path_ext_lower(first).as_str() {
        "m2ts" | "mts" | "ts" => "m2ts",
        "mp4" | "mov" | "m4v" => "mp4",
        _ => "mkv",
    };
    let name = format!("{}_muxed.{}", stem, ext);
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(name).to_string_lossy().to_string()
        }
        _ => name,
    }
}

fn fmt_secs(secs: f32) -> String {
    if (secs - secs.round()).abs() < 0.01 {
        format!("{}", secs.round() as u64)
    } else {
        let s = format!("{:.2}", secs);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        s.to_string()
    }
}

/// ffmpeg args to split a file by stream copy into numbered parts
/// (`Holiday_%03d.mts` -> Holiday_000.mts, Holiday_001.mts, ...).
fn build_split_copy_args(source: &str, pattern: &str, segment_secs: f32) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-nostdin".into(),
        "-i".into(),
        source.into(),
        "-c".into(),
        "copy".into(),
        "-f".into(),
        "segment".into(),
        "-segment_time".into(),
        fmt_secs(segment_secs),
        "-reset_timestamps".into(),
        "1".into(),
    ];
    if let Some(fmt) = container_segment_format(pattern) {
        args.push("-segment_format".into());
        args.push(fmt.into());
    }
    args.push(pattern.into());
    args
}

/// One `file '...'` line of an ffmpeg concat-demuxer list, with single
/// quotes in the path escaped the way the demuxer expects.
fn concat_list_line(path: &str) -> String {
    format!("file '{}'\n", path.replace('\'', "'\\''"))
}

fn concat_list_text(files: &[String]) -> String {
    files.iter().map(|f| concat_list_line(f)).collect()
}

/// ffmpeg args to mux (join) the listed parts, by stream copy, into
/// one file.
fn build_join_copy_args(list_file: &str, output: &str) -> Vec<String> {
    vec![
        "-y".into(),
        "-nostdin".into(),
        "-f".into(),
        "concat".into(),
        "-safe".into(),
        "0".into(),
        "-i".into(),
        list_file.into(),
        "-c".into(),
        "copy".into(),
        output.into(),
    ]
}

/// ffmpeg args to mux a separate video file and sound file into one
/// container file, by stream copy (also how a remux would be written).
fn build_combine_copy_args(video: &str, audio: &str, output: &str) -> Vec<String> {
    build_combine_copy_args_with_subtitle(video, audio, "", output)
}

/// Like `build_combine_copy_args`, plus an optional subtitle file (a
/// .sup/.srt/.ass track), the way a tsMuxer-style combine takes picture,
/// sound and subtitles and puts them into one file.
fn build_combine_copy_args_with_subtitle(
    video: &str,
    audio: &str,
    subtitle: &str,
    output: &str,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-nostdin".into(),
        "-i".into(),
        video.into(),
        "-i".into(),
        audio.into(),
    ];
    if !subtitle.trim().is_empty() {
        args.push("-i".into());
        args.push(subtitle.trim().into());
    }
    args.push("-map".into());
    args.push("0:v:0".into());
    args.push("-map".into());
    args.push("1:a:0".into());
    if !subtitle.trim().is_empty() {
        args.push("-map".into());
        args.push("2:s:0".into());
    }
    args.push("-c".into());
    args.push("copy".into());
    let out_l = output.to_lowercase();
    if out_l.ends_with(".mp4") || out_l.ends_with(".mov") {
        args.push("-movflags".into());
        args.push("+faststart".into());
    }
    args.push(output.into());
    args
}

/// ffmpeg args shared by the tsMuxer-style mux modes: every ticked track
/// is copied into one output. Tracks that live in the same file but have
/// different delays open that file once per delay, so each track keeps its
/// own delay (ffmpeg's -itsoffset works per input). Delays are normalised
/// so the earliest track starts at zero: a negative delay then shifts the
/// other tracks later instead of producing timestamps some muxers drop,
/// and the relative sync is unchanged.
fn build_mux_core(inputs: &[MuxInput], chapters: &str) -> Vec<String> {
    let mut args: Vec<String> = vec!["-y".into(), "-nostdin".into()];
    // (input occurrence, absolute stream index, kind, language)
    let mut maps: Vec<(usize, u32, String, String)> = Vec::new();
    let mut occurrences: Vec<(String, i64)> = Vec::new();
    for input in inputs {
        for st in input.streams.iter().filter(|s| s.selected) {
            let occ = match occurrences
                .iter()
                .position(|(p, d)| p == &input.path && *d == st.delay_ms)
            {
                Some(i) => i,
                None => {
                    occurrences.push((input.path.clone(), st.delay_ms));
                    occurrences.len() - 1
                }
            };
            maps.push((occ, st.index, st.kind.clone(), st.language.clone()));
        }
    }
    let min_delay = occurrences.iter().map(|(_, d)| *d).min().unwrap_or(0);
    for (path, delay) in &occurrences {
        let shift = (*delay - min_delay) as f64 / 1000.0;
        if shift > 0.0 {
            args.push("-itsoffset".into());
            args.push(format!("{:.3}", shift));
        }
        args.push("-i".into());
        args.push(path.clone());
    }
    if !chapters.trim().is_empty() {
        args.push("-i".into());
        args.push(chapters.trim().into());
        args.push("-map_chapters".into());
        args.push(occurrences.len().to_string());
    }
    for (occ, idx, _, _) in &maps {
        args.push("-map".into());
        args.push(format!("{}:{}", occ, idx));
    }
    args.push("-c".into());
    args.push("copy".into());
    // Language tags for the output tracks, in mapping order.
    let (mut v, mut a, mut s) = (0usize, 0usize, 0usize);
    for (_, _, kind, lang) in &maps {
        let (short, n) = match kind.as_str() {
            "video" => {
                let n = v;
                v += 1;
                ("v", n)
            }
            "audio" => {
                let n = a;
                a += 1;
                ("a", n)
            }
            "subtitle" => {
                let n = s;
                s += 1;
                ("s", n)
            }
            _ => continue,
        };
        let lang = lang.trim();
        if !lang.is_empty() && lang != "und" {
            args.push(format!("-metadata:s:{}:{}", short, n));
            args.push(format!("language={}", lang));
        }
    }
    args
}

fn mp4_like_output(output: &str) -> bool {
    matches!(path_ext_lower(output).as_str(), "mp4" | "mov" | "m4v")
}

/// ffmpeg args for one muxed output file (tsMuxer's Mux button).
fn build_mux_args(inputs: &[MuxInput], chapters: &str, output: &str) -> Vec<String> {
    let mut args = build_mux_core(inputs, chapters);
    if mp4_like_output(output) {
        args.push("-movflags".into());
        args.push("+faststart".into());
    }
    args.push(output.into());
    args
}

/// ffmpeg args for a muxed output cut into numbered parts (tsMuxer's
/// splitting), written through the segment muxer.
fn build_mux_segment_args(
    inputs: &[MuxInput],
    chapters: &str,
    pattern: &str,
    segment_secs: f32,
) -> Vec<String> {
    let mut args = build_mux_core(inputs, chapters);
    args.push("-f".into());
    args.push("segment".into());
    args.push("-segment_time".into());
    args.push(fmt_secs(segment_secs));
    args.push("-reset_timestamps".into());
    args.push("1".into());
    if let Some(fmt) = container_segment_format(pattern) {
        args.push("-segment_format".into());
        args.push(fmt.into());
    }
    args.push(pattern.into());
    args
}

/// Turn a tsMuxer/OGM-style chapter list into ffmpeg's metadata text.
/// Handles `CHAPTER01=00:00:00.000` + `CHAPTER01NAME=Intro` pairs; a file
/// that is already ffmetadata is kept as it is. `total_secs` ends the last
/// chapter (60 s when the length is unknown).
fn chapter_metadata_text(text: &str, total_secs: f32) -> Option<String> {
    if text.trim_start().starts_with(";FFMETADATA1") {
        return Some(text.to_string());
    }
    let mut starts: Vec<(f64, String)> = Vec::new();
    let mut current: Option<(f64, String)> = None;
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("CHAPTER") else {
            continue;
        };
        let Some((num, value)) = rest.split_once('=') else {
            continue;
        };
        if num.ends_with("NAME") {
            if let Some((t, _)) = current.take() {
                current = Some((t, value.trim().to_string()));
            }
        } else if let Some(t) = parse_hhmmss(value.trim()) {
            if let Some(cur) = current.take() {
                starts.push(cur);
            }
            current = Some((t, String::new()));
        }
    }
    if let Some(cur) = current {
        starts.push(cur);
    }
    if starts.is_empty() {
        return None;
    }
    let total = if total_secs > 0.0 {
        total_secs as f64
    } else {
        starts.last().unwrap().0 + 60.0
    };
    let mut out = String::from(";FFMETADATA1\n");
    for (i, (start, title)) in starts.iter().enumerate() {
        let end = starts
            .get(i + 1)
            .map(|(s, _)| *s)
            .unwrap_or(total.max(start + 1.0));
        out.push_str("[CHAPTER]\nTIMEBASE=1/1000\n");
        out.push_str(&format!(
            "START={}\nEND={}\n",
            (*start * 1000.0) as i64,
            (end * 1000.0) as i64
        ));
        if !title.is_empty() {
            out.push_str(&format!("title={}\n", title));
        }
    }
    Some(out)
}

/// Seconds from "HH:MM:SS.mmm" (or "MM:SS").
fn parse_hhmmss(s: &str) -> Option<f64> {
    let mut parts = s.split(':');
    let first: f64 = parts.next()?.trim().parse().ok()?;
    let second: f64 = parts.next()?.trim().parse().ok()?;
    match parts.next() {
        Some(third) => Some(first * 3600.0 + second * 60.0 + third.trim().parse::<f64>().ok()?),
        None => Some(first * 60.0 + second),
    }
}

/// Usual elementary-stream ending and ffmpeg muxer for one copied stream.
/// Codecs without a raw muxer go into a small Matroska file instead, which
/// holds almost anything (`.mka` for sound, `.mkv` otherwise).
fn elementary_stream_format(kind: &str, codec: &str) -> (&'static str, Option<&'static str>) {
    match (kind, codec) {
        ("video", "h264") => ("h264", Some("h264")),
        ("video", "hevc") => ("h265", Some("hevc")),
        ("video", "mpeg2video") => ("m2v", Some("mpeg2video")),
        ("video", "mpeg1video") => ("m1v", Some("mpeg1video")),
        ("video", "mpeg4") => ("m4v", Some("m4v")),
        ("video", "vc1") => ("vc1", Some("vc1")),
        ("audio", "ac3") => ("ac3", Some("ac3")),
        ("audio", "eac3") => ("eac3", Some("eac3")),
        ("audio", "aac") => ("aac", Some("adts")),
        ("audio", "mp3") => ("mp3", Some("mp3")),
        ("audio", "mp2") => ("mp2", Some("mp2")),
        ("audio", "dts") => ("dts", Some("dts")),
        ("audio", "truehd") => ("thd", Some("truehd")),
        ("audio", "flac") => ("flac", Some("flac")),
        ("audio", "opus") => ("opus", Some("ogg")),
        ("audio", "vorbis") => ("ogg", Some("ogg")),
        ("audio", c) if c.starts_with("pcm_") => ("wav", Some("wav")),
        ("subtitle", "subrip") => ("srt", Some("srt")),
        ("subtitle", "ass") | ("subtitle", "ssa") => ("ass", Some("ass")),
        ("subtitle", "hdmv_pgs_subtitle") => ("sup", Some("sup")),
        _ => {
            if kind == "audio" {
                ("mka", None)
            } else {
                ("mkv", None)
            }
        }
    }
}

/// Folder that extracted streams go into: the chosen one, or the source
/// file's own folder when none was typed.
fn demux_output_dir(source: &str, out_dir: &str) -> PathBuf {
    let typed = out_dir.trim();
    if !typed.is_empty() {
        return PathBuf::from(typed);
    }
    Path::new(source)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// One file name per stream (empty for streams that are not ticked):
/// `Film_video.h264`, `Film_audio_1.ac3`, `Film_audio_2.ac3`,
/// `Film_subtitle_1.sup`, ... Numbering restarts for each kind so the
/// names stay short and in order.
fn demux_output_paths(source: &str, out_dir: &str, streams: &[MediaStream]) -> Vec<String> {
    let stem = Path::new(source)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".to_string());
    let dir = demux_output_dir(source, out_dir);
    let mut video_n = 0;
    let mut audio_n = 0;
    let mut sub_n = 0;
    let mut paths = Vec::new();
    for st in streams {
        if !st.selected {
            paths.push(String::new());
            continue;
        }
        let label = match st.kind.as_str() {
            "video" => {
                video_n += 1;
                if video_n == 1 {
                    "video".to_string()
                } else {
                    format!("video_{}", video_n)
                }
            }
            "audio" => {
                audio_n += 1;
                format!("audio_{}", audio_n)
            }
            "subtitle" => {
                sub_n += 1;
                format!("subtitle_{}", sub_n)
            }
            _ => format!("stream_{}", paths.len() + 1),
        };
        let (ext, _) = elementary_stream_format(&st.kind, &st.codec);
        paths.push(
            dir.join(format!("{}_{}.{}", stem, label, ext))
                .to_string_lossy()
                .to_string(),
        );
    }
    paths
}

/// A short human line for one stream: "Video · h264 · 1920x1080",
/// "Audio · ac3 · 5.1 · eng".
fn media_stream_label(st: &MediaStream) -> String {
    let mut parts: Vec<String> = Vec::new();
    match st.kind.as_str() {
        "video" => {
            parts.push("Video".into());
            parts.push(st.codec.clone());
            if st.width > 0 && st.height > 0 {
                parts.push(format!("{}x{}", st.width, st.height));
            }
        }
        "audio" => {
            parts.push("Audio".into());
            parts.push(st.codec.clone());
            let layout = match st.channels {
                1 => "mono",
                2 => "stereo",
                6 => "5.1",
                8 => "7.1",
                _ => "",
            };
            if !layout.is_empty() {
                parts.push(layout.into());
            }
            if !st.language.is_empty() && st.language != "und" {
                parts.push(st.language.clone());
            }
        }
        "subtitle" => {
            parts.push("Subtitles".into());
            parts.push(st.codec.clone());
            if !st.language.is_empty() && st.language != "und" {
                parts.push(st.language.clone());
            }
        }
        _ => parts.push(st.codec.clone()),
    }
    parts.join(" · ")
}

/// Parse `ffprobe -of flat` output (key=value lines such as
/// `streams.stream.0.codec_type="video"`) into streams, in file order.
fn parse_streams_flat(text: &str) -> Vec<MediaStream> {
    let mut map: std::collections::BTreeMap<u32, MediaStream> = Default::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some(rest) = key.strip_prefix("streams.stream.") else {
            continue;
        };
        let Some((n, field)) = rest.split_once('.') else {
            continue;
        };
        let Ok(index) = n.parse::<u32>() else {
            continue;
        };
        let entry = map.entry(index).or_insert_with(|| MediaStream {
            index,
            kind: String::new(),
            codec: String::new(),
            width: 0,
            height: 0,
            channels: 0,
            language: String::new(),
            selected: true,
            delay_ms: 0,
            track_id: 0,
        });
        let v = value.trim().trim_matches('"').to_string();
        match field {
            "codec_type" => entry.kind = v,
            "codec_name" => entry.codec = v,
            "width" => entry.width = v.parse().unwrap_or(0),
            "height" => entry.height = v.parse().unwrap_or(0),
            "channels" => entry.channels = v.parse().unwrap_or(0),
            // Transport streams report the PID ("0x1011"); MP4/MKV a
            // plain track number, or nothing.
            "id" => {
                entry.track_id = v
                    .strip_prefix("0x")
                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                    .or_else(|| v.parse().ok())
                    .unwrap_or(0)
            }
            "tags.language" => entry.language = v,
            _ => {}
        }
    }
    map.into_values()
        .filter(|s| matches!(s.kind.as_str(), "video" | "audio" | "subtitle"))
        .collect()
}

/// Fallback stream list from `ffmpeg -i file` output, for computers
/// without ffprobe. Lines look like:
/// `Stream #0:1(eng): Audio: ac3 (...), 48000 Hz, 5.1(side), fltp, 448 kb/s`
fn parse_streams_ffmpeg(text: &str) -> Vec<MediaStream> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Stream #") else {
            continue;
        };
        let Some((idx_part, tail)) = rest.split_once(": ") else {
            continue;
        };
        let idx_str = idx_part.split(['(', '[']).next().unwrap_or("");
        let Some(idx) = idx_str.split(':').nth(1) else {
            continue;
        };
        let Ok(index) = idx.parse::<u32>() else {
            continue;
        };
        let language = idx_part
            .split_once('(')
            .and_then(|(_, l)| l.split(')').next())
            .unwrap_or("")
            .to_string();
        let (kind, after) = if let Some(a) = tail.strip_prefix("Video: ") {
            ("video", a)
        } else if let Some(a) = tail.strip_prefix("Audio: ") {
            ("audio", a)
        } else if let Some(a) = tail.strip_prefix("Subtitle: ") {
            ("subtitle", a)
        } else {
            continue;
        };
        let codec = after
            .split([' ', ','])
            .next()
            .unwrap_or("")
            .to_string();
        let mut width = 0;
        let mut height = 0;
        let mut channels = 0;
        for token in after.split([',', ' ']) {
            let t = token.trim();
            if let Some((w, h)) = t.split_once('x') {
                if let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) {
                    width = w;
                    height = h;
                }
            }
            match t {
                "mono" => channels = 1,
                "stereo" => channels = 2,
                "5.1" | "5.1(side)" => channels = 6,
                "7.1" => channels = 8,
                _ => {}
            }
        }
        out.push(MediaStream {
            index,
            kind: kind.into(),
            codec,
            width,
            height,
            channels,
            language,
            selected: true,
            delay_ms: 0,
            track_id: 0,
        });
    }
    out
}

/// List the picture, sound and subtitle streams inside a file, using
/// ffprobe when present and ffmpeg's own listing otherwise.
fn probe_streams(
    path: &str,
    ffprobe_exe: &str,
    ffmpeg_exe: &str,
) -> Result<Vec<MediaStream>, String> {
    if !Path::new(path).is_file() {
        return Err(format!("That file was not found: {}", path));
    }
    if !ffprobe_exe.is_empty() {
        let out = tool_command(ffprobe_exe)
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=index,id,codec_type,codec_name,width,height,channels:stream_tags=language",
                "-of",
                "flat",
                path,
            ])
            .output()
            .map_err(|e| format!("Could not read the file's streams: {}", e))?;
        let streams = parse_streams_flat(&String::from_utf8_lossy(&out.stdout));
        if streams.is_empty() {
            return Err(
                "No picture, sound or subtitle streams were found in that file.".into(),
            );
        }
        return Ok(streams);
    }
    if !ffmpeg_exe.is_empty() {
        let out = tool_command(ffmpeg_exe)
            .args(["-hide_banner", "-i", path])
            .output()
            .map_err(|e| format!("Could not read the file's streams: {}", e))?;
        let streams = parse_streams_ffmpeg(&String::from_utf8_lossy(&out.stderr));
        if streams.is_empty() {
            return Err(
                "No picture, sound or subtitle streams were found in that file.".into(),
            );
        }
        return Ok(streams);
    }
    Err("Reading a file's streams needs ffmpeg or ffprobe, which were not found on this computer.".into())
}

/// Split a transport-stream file into numbered parts of at most
/// `part_bytes` each (rounded up to whole TS packets, so every part
/// still starts on a packet boundary and they join back exactly).
/// Returns the part paths written.
fn split_ts_file(source: &str, part_bytes: u64) -> Result<Vec<String>, String> {
    let src = Path::new(source);
    let total = std::fs::metadata(src)
        .map(|m| m.len())
        .map_err(|e| format!("Could not read {}: {}", source, e))?;
    if total == 0 {
        return Err(format!("{} is empty — there is nothing to split.", source));
    }
    let packet = ts_packet_size(source);
    let chunk = ts_align_up(part_bytes.max(packet), packet);
    let mut input = std::fs::File::open(src)
        .map_err(|e| format!("Could not open {}: {}", source, e))?;
    let mut parts: Vec<String> = Vec::new();
    let mut n: u32 = 0;
    loop {
        let part_path = split_part_path(source, n);
        let copied = {
            // Reading through &input advances the file's cursor, so
            // successive takes walk through the whole file in chunks.
            let mut limited = (&input).take(chunk);
            let mut out = std::fs::File::create(&part_path)
                .map_err(|e| format!("Could not write {}: {}", part_path, e))?;
            std::io::copy(&mut limited, &mut out)
                .map_err(|e| format!("Could not write {}: {}", part_path, e))?
        };
        if copied == 0 {
            let _ = std::fs::remove_file(&part_path);
            break;
        }
        parts.push(part_path);
        n += 1;
        if copied < chunk {
            break; // short final part: end of file reached
        }
    }
    let _ = total;
    Ok(parts)
}

/// Join files back together by plain copying (the exact inverse of
/// `split_ts_file`). Works for transport-stream parts.
fn join_files_binary(files: &[String], output: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(output).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create the output folder: {}", e))?;
        }
    }
    let mut out = std::fs::File::create(output)
        .map_err(|e| format!("Could not write {}: {}", output, e))?;
    for f in files {
        let mut input = std::fs::File::open(f)
            .map_err(|e| format!("Could not read {}: {}", f, e))?;
        std::io::copy(&mut input, &mut out)
            .map_err(|e| format!("Could not write {}: {}", output, e))?;
    }
    Ok(())
}

/// All numbered parts for a split output like `Holiday.mts`
/// (Holiday_000.mts, Holiday_001.mts, ...) in its folder, in order.
fn collect_named_parts(base: &str) -> Vec<String> {
    let p = Path::new(base);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = p
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    collect_numbered_parts(p.parent(), &stem, &ext)
}

fn collect_numbered_parts(dir: Option<&Path>, stem_prefix: &str, ext_lower: &str) -> Vec<String> {
    let folder = match dir {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let prefix = format!("{}_", stem_prefix);
    let mut found: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let lower = name.to_lowercase();
            if !lower.starts_with(&prefix.to_lowercase()) {
                continue;
            }
            let rest = &name[prefix.len()..];
            let (digits, file_ext) = match rest.rsplit_once('.') {
                Some((d, e)) => (d, e.to_lowercase()),
                None => continue,
            };
            if digits.len() >= 3
                && digits.chars().all(|c| c.is_ascii_digit())
                && file_ext == ext_lower
            {
                found.push(path.to_string_lossy().to_string());
            }
        }
    }
    found.sort();
    found
}

/// Numbered parts like the given (first) part file: for
/// `Holiday_000.mts` this finds Holiday_000.mts, Holiday_001.mts, ...
fn find_numbered_parts(first: &str) -> Vec<String> {
    let p = Path::new(first);
    let stem_full = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    // Strip a trailing _<digits> part suffix, so any part of the set
    // (first, middle, plain base name) finds the whole set.
    let stem_prefix = match stem_full.rsplit_once('_') {
        Some((head, tail))
            if !head.is_empty()
                && tail.len() >= 3
                && tail.chars().all(|c| c.is_ascii_digit()) =>
        {
            head.to_string()
        }
        _ => stem_full.clone(),
    };
    let ext = p
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut parts = collect_numbered_parts(p.parent(), &stem_prefix, &ext);
    if parts.is_empty() && Path::new(first).is_file() {
        parts.push(first.to_string());
    }
    if !parts.iter().any(|x| x == first) && Path::new(first).is_file() {
        parts.insert(0, first.to_string());
        parts.sort();
    }
    parts
}

/// Suggested joined-file name for a first part: `Holiday_000.mts` ->
/// `Holiday_joined.mts`, `Holiday.mts` -> `Holiday_joined.mts`.
fn joined_output_path(first: &str) -> String {
    let p = Path::new(first);
    let stem_full = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "joined".to_string());
    let stem = match stem_full.rsplit_once('_') {
        Some((head, tail))
            if !head.is_empty()
                && tail.len() >= 3
                && tail.chars().all(|c| c.is_ascii_digit()) =>
        {
            head.to_string()
        }
        _ => stem_full,
    };
    let ext = p
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = if ext.is_empty() {
        format!("{}_joined", stem)
    } else {
        format!("{}_joined.{}", stem, ext)
    };
    match p.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            parent.join(name).to_string_lossy().to_string()
        }
        _ => name,
    }
}

/// Segment length (seconds) that makes parts of about `part_bytes`
/// from a file of `src_size` bytes lasting `duration_secs`.
fn segment_secs_for_part_size(src_size: u64, duration_secs: f32, part_bytes: u64) -> f32 {
    if src_size == 0 || duration_secs <= 0.0 || part_bytes == 0 {
        return 0.0;
    }
    (part_bytes as f64 / src_size as f64 * duration_secs as f64) as f32
}

/// Duration of a file via ffprobe when available, else the built-in
/// MP4 box reader (0 = unknown).
// ---------- ffmpeg processes still running ----------

/// Process ids of the ffmpeg runs in progress, so closing the program
/// stops them too instead of leaving a conversion running unseen. The
/// flag is set once the program is closing: anything started after that
/// is stopped straight away (stopping a graphics-card encode looks like a
/// card failure, and its fallback used to start a new one on the way out).
static RUNNING_FFMPEG: std::sync::Mutex<(bool, Vec<u32>)> = std::sync::Mutex::new((false, Vec::new()));

/// Registers an ffmpeg process while it runs; forgets it when dropped.
struct RunningChild(u32);

impl RunningChild {
    fn register(child: &mut std::process::Child) -> Self {
        let pid = child.id();
        if let Ok(mut r) = RUNNING_FFMPEG.lock() {
            if r.0 {
                let _ = child.kill();
            }
            r.1.push(pid);
        }
        RunningChild(pid)
    }
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        if let Ok(mut r) = RUNNING_FFMPEG.lock() {
            r.1.retain(|p| *p != self.0);
        }
    }
}

/// Stop every ffmpeg run this program started (called when it closes).
fn stop_running_ffmpeg() {
    let pids: Vec<u32> = RUNNING_FFMPEG
        .lock()
        .map(|mut r| {
            r.0 = true;
            r.1.clone()
        })
        .unwrap_or_default();
    for pid in pids {
        #[cfg(target_os = "windows")]
        let _ = tool_command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        #[cfg(not(target_os = "windows"))]
        let _ = tool_command("kill")
            .arg(pid.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

// ---------- live video preview while encoding ----------

/// Something is running (encode, mux, search...): keep drawing steadily.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Wake the window 120 times a second while BUSY (the screen's own
/// refresh rate caps it on slower displays). egui's timed repaints wait on
/// the Windows event timer, which is only good to about 15 ms and made the
/// frames come unevenly; a sleeping thread keeps a steady beat.
fn start_frame_ticker(ctx: egui::Context) {
    std::thread::spawn(move || loop {
        if BUSY.load(Ordering::Relaxed) {
            ctx.request_repaint();
            std::thread::sleep(Duration::from_micros(8_333));
        } else {
            std::thread::sleep(Duration::from_millis(30));
        }
    });
}

/// The Encoding panel's live preview: the source video playing from the
/// point the encode has reached (see preview.rs).
#[derive(Default)]
struct EncodePreview {
    texture: Option<egui::TextureHandle>,
    player: Option<preview::PreviewPlayer>,
    job: Option<usize>,
    duration: f32,
    frame_secs: f32,
    no_video: bool,
    /// The larger "Encoding Preview" window is open.
    window_open: bool,
}

/// Where to grab the preview picture: the encode's position, kept half
/// a second before the end so the last frame still decodes.
fn preview_seek_secs(duration: f32, progress: f32) -> f32 {
    if duration <= 0.0 {
        return 0.0;
    }
    (duration * progress.clamp(0.0, 1.0)).min((duration - 0.5).max(0.0))
}

/// Draw the preview into `rect`: the real picture (aspect kept), a
/// colour-bar test picture in preview mode (no ffmpeg), or a note.
fn draw_encode_preview(painter: &egui::Painter, rect: Rect, pv: &EncodePreview, progress: f32, simulated: bool, pal: &Palette) {
    painter.rect_filled(rect, 3.0, Color32::from_rgb(0x02, 0x06, 0x0c));
    if let Some(tex) = &pv.texture {
        let size = tex.size_vec2();
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let img = Rect::from_center_size(rect.center(), size * scale);
        painter.image(tex.id(), img, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    } else if simulated {
        // Test picture: seven colour bars with a playhead at the progress.
        let bars = [
            Color32::from_rgb(0xc0, 0xc0, 0xc0), Color32::from_rgb(0xc0, 0xc0, 0x00),
            Color32::from_rgb(0x00, 0xc0, 0xc0), Color32::from_rgb(0x00, 0xc0, 0x00),
            Color32::from_rgb(0xc0, 0x00, 0xc0), Color32::from_rgb(0xc0, 0x00, 0x00),
            Color32::from_rgb(0x00, 0x00, 0xc0),
        ];
        let inner = rect.shrink(1.0);
        let bw = inner.width() / bars.len() as f32;
        let bars_h = inner.height() * 0.72;
        for (i, c) in bars.iter().enumerate() {
            let r = Rect::from_min_size(egui::pos2(inner.min.x + bw * i as f32, inner.min.y), Vec2::new(bw + 0.5, bars_h));
            painter.rect_filled(r, 0.0, *c);
        }
        let x = inner.min.x + inner.width() * progress.clamp(0.0, 1.0);
        painter.line_segment([egui::pos2(x, inner.min.y), egui::pos2(x, inner.min.y + bars_h)], Stroke::new(2.0, Color32::WHITE));
        painter.text(
            egui::pos2(inner.center().x, inner.min.y + bars_h + (inner.height() - bars_h) * 0.5),
            Align2::CENTER_CENTER,
            "Preview mode - install ffmpeg to see the real picture",
            FontId::proportional(11.0),
            Color32::from_gray(0xd0),
        );
    } else {
        let note = if pv.no_video { "No picture to show (audio only)" } else { "Loading preview..." };
        painter.text(rect.center(), Align2::CENTER_CENTER, note, FontId::proportional(12.0), pal.muted);
    }
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0, pal.border));
}

/// "Preview 00:12:34 / 01:30:00" under the picture.
fn preview_caption(pv: &EncodePreview, elapsed_progress: f32) -> String {
    if pv.texture.is_some() && pv.duration > 0.0 {
        format!("Preview  {} / {}", fmt_time(pv.frame_secs), fmt_time(pv.duration))
    } else {
        format!("Preview  {}%", (elapsed_progress * 100.0) as u32)
    }
}

fn probe_duration_secs(path: &str, ffprobe_exe: &str) -> f32 {
    if !ffprobe_exe.is_empty() {
        if let Ok(out) = tool_command(ffprobe_exe)
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path])
            .output()
        {
            if let Ok(s) = String::from_utf8(out.stdout) {
                let d: f32 = s.trim().parse().unwrap_or(0.0);
                if d > 0.0 {
                    return d;
                }
            }
        }
    }
    probe_mp4(Path::new(path)).duration_secs
}

/// Run one ffmpeg tool pass, reporting SplitMsg progress from the
/// `time=` lines ffmpeg writes. Returns whether ffmpeg succeeded.
fn run_tool_pass(exe: &str, args: &[String], total_secs: f32, tx: &mpsc::Sender<SplitMsg>) -> bool {
    // Same progress feed as the main encoder (see run_ffmpeg_pass):
    // machine-readable blocks plus the stats line, split on '\r'
    // as well as '\n' so updates arrive during the run.
    let mut full_args: Vec<String> = vec!["-progress".into(), "pipe:2".into()];
    full_args.extend(args.iter().cloned());
    let mut child = match tool_command(exe).args(&full_args).stdout(Stdio::null()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(_) => return false,
    };
    let _running = RunningChild::register(&mut child);
    let mut total = total_secs;
    let mut last_permille: i32 = -1;
    let keep_going = if let Some(stderr) = child.stderr.take() {
        pump_ffmpeg_progress(stderr, &mut |segment| {
            if total <= 0.0 {
                if let Some(d) = ffmpeg_segment_duration(segment) {
                    if d > 0.0 {
                        total = d;
                    }
                }
            }
            if total > 0.0 {
                if let Some(secs) = ffmpeg_segment_secs(segment) {
                    let p = (secs / total).clamp(0.0, 1.0);
                    let permille = (p * 1000.0).round() as i32;
                    if permille != last_permille {
                        last_permille = permille;
                        if tx.send(SplitMsg::Progress(p)).is_err() {
                            return false;
                        }
                    }
                }
            }
            true
        })
    } else {
        true
    };
    if !keep_going {
        let _ = child.kill();
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

fn make_output_parent(output: &str) {
    if let Some(parent) = Path::new(output).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
}

/// Run one Splitter/Muxer job in a background thread (stream copy).
fn run_splitter_job(job: SplitterJob, ffmpeg_exe: String, ffprobe_exe: String, tx: mpsc::Sender<SplitMsg>) {
    let _ = tx.send(SplitMsg::Progress(0.02));
    let done = |ok: bool, msg: String| {
        let _ = tx.send(SplitMsg::Done(ok, msg));
    };
    match job.mode.as_str() {
        "mux" => {
            if ffmpeg_exe.is_empty() {
                done(
                    false,
                    "Muxing tracks into one file needs ffmpeg, which was not found on this computer. Install ffmpeg, or use the queue with Stream Copy quality to remux a single file.".into(),
                );
                return;
            }
            if job.mux_inputs.is_empty() {
                done(false, "Add at least one file to the input list.".into());
                return;
            }
            let selected: usize = job
                .mux_inputs
                .iter()
                .map(|i| i.streams.iter().filter(|s| s.selected).count())
                .sum();
            if selected == 0 {
                done(false, "Tick at least one track (picture, sound or subtitles) to mux.".into());
                return;
            }
            if job.output.trim().is_empty() {
                done(false, "Type where the muxed file should go (Output file).".into());
                return;
            }
            if let Some(input) = job.mux_inputs.iter().find(|i| !Path::new(&i.path).is_file()) {
                done(false, format!("This input file was not found: {}", input.path));
                return;
            }
            make_output_parent(&job.output);
            let total = job
                .mux_inputs
                .iter()
                .map(|i| i.duration_secs)
                .fold(0.0f32, f32::max);
            let millis = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            // Chapters: tsMuxer-style lists are turned into ffmetadata.
            let mut temp_chapters: Option<PathBuf> = None;
            let mut chapters_arg = String::new();
            if !job.chapters.trim().is_empty() {
                match std::fs::read_to_string(job.chapters.trim()) {
                    Ok(text) => match chapter_metadata_text(&text, total) {
                        Some(meta) => {
                            let p = std::env::temp_dir().join(format!(
                                "media_encoder_chapters_{}_{}.txt",
                                std::process::id(),
                                millis
                            ));
                            if std::fs::write(&p, meta).is_ok() {
                                chapters_arg = p.to_string_lossy().to_string();
                                temp_chapters = Some(p);
                            }
                        }
                        None => {
                            done(false, "The chapters file has no chapters in it. Use lines like CHAPTER01=00:00:00.000 and CHAPTER01NAME=Intro, or an ffmetadata file.".into());
                            return;
                        }
                    },
                    Err(e) => {
                        done(false, format!("Could not read the chapters file: {}", e));
                        return;
                    }
                }
            }
            let mut outputs: Vec<String> = Vec::new();
            let ok;
            if job.split_by == "none" {
                let mut args = build_mux_args(&job.mux_inputs, &chapters_arg, &job.output);
                insert_cut_args(&mut args, job.cut);
                ok = run_tool_pass(&ffmpeg_exe, &args, total, &tx);
            } else {
                let total_size: u64 = job.mux_inputs.iter().map(|i| i.size_bytes).sum();
                let segment_secs = match job.split_by.as_str() {
                    "parts" => {
                        if total > 0.0 {
                            total / job.parts.max(1) as f32
                        } else {
                            0.0
                        }
                    }
                    "size" => segment_secs_for_part_size(
                        total_size,
                        total,
                        job.size_mb as u64 * 1024 * 1024,
                    ),
                    _ => job.segment_secs,
                };
                if segment_secs <= 0.0 {
                    if let Some(p) = &temp_chapters {
                        let _ = std::fs::remove_file(p);
                    }
                    done(false, "Could not tell how long the input is, so it cannot be split by time or size. Choose No split, or a number of equal parts.".into());
                    return;
                }
                let pattern = split_output_pattern(&job.output);
                let mut args =
                    build_mux_segment_args(&job.mux_inputs, &chapters_arg, &pattern, segment_secs);
                insert_cut_args(&mut args, job.cut);
                ok = run_tool_pass(&ffmpeg_exe, &args, total, &tx);
                if ok {
                    outputs = collect_named_parts(&job.output);
                }
            }
            if let Some(p) = &temp_chapters {
                let _ = std::fs::remove_file(p);
            }
            let _ = tx.send(SplitMsg::Progress(if ok { 1.0 } else { 0.0 }));
            done(
                ok,
                if ok {
                    if outputs.is_empty() {
                        format!(
                            "Muxed {} track(s) into one file (stream copy, nothing re-encoded):\n{}",
                            selected, job.output
                        )
                    } else {
                        format!(
                            "Muxed {} track(s) and split into {} part(s):\n{}",
                            selected,
                            outputs.len(),
                            outputs.join("\n")
                        )
                    }
                } else {
                    "ffmpeg could not mux these tracks. Check that every file plays, that the subtitles suit the output type (PGS subtitles need MKV or M2TS, not MP4), and that the output folder is writable.".into()
                },
            );
        }
        "join" => {
            if job.files.len() < 2 {
                done(false, "Add at least two parts to join together.".into());
                return;
            }
            for f in &job.files {
                if !Path::new(f).is_file() {
                    done(false, format!("This part was not found: {}", f));
                    return;
                }
            }
            make_output_parent(&job.output);
            if !ffmpeg_exe.is_empty() {
                let millis = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let list_path = std::env::temp_dir().join(format!(
                    "media_encoder_join_{}_{}.txt",
                    std::process::id(),
                    millis
                ));
                let list_s = list_path.to_string_lossy().to_string();
                if std::fs::write(&list_path, concat_list_text(&job.files)).is_err() {
                    done(false, "Could not write the temporary parts list.".into());
                    return;
                }
                let total: f32 = job
                    .files
                    .iter()
                    .map(|f| probe_duration_secs(f, &ffprobe_exe))
                    .sum();
                let args = build_join_copy_args(&list_s, &job.output);
                let ok = run_tool_pass(&ffmpeg_exe, &args, total, &tx);
                let _ = std::fs::remove_file(&list_path);
                let _ = tx.send(SplitMsg::Progress(if ok { 1.0 } else { 0.0 }));
                done(
                    ok,
                    if ok {
                        format!("Joined {} parts into one file:\n{}", job.files.len(), job.output)
                    } else {
                        "ffmpeg could not join these parts. They need to be the same kind of file (for example all .mts parts from one split) — check they are in the right order.".into()
                    },
                );
            } else {
                match join_files_binary(&job.files, &job.output) {
                    Ok(()) => done(
                        true,
                        format!(
                            "Joined {} parts into one file:\n{}\n(parts copied back together — ffmpeg was not found, so this works best with MTS/M2TS parts)",
                            job.files.len(),
                            job.output
                        ),
                    ),
                    Err(e) => done(false, e),
                }
            }
        }
        "combine" => {
            if !Path::new(&job.source).is_file() {
                done(false, format!("The video file was not found: {}", job.source));
                return;
            }
            if !Path::new(&job.audio).is_file() {
                done(false, format!("The sound file was not found: {}", job.audio));
                return;
            }
            if ffmpeg_exe.is_empty() {
                done(
                    false,
                    "Combining a separate video file and a separate sound file needs ffmpeg, which was not found on this computer. Install ffmpeg (or use the queue with Stream Copy quality to remux a single file).".into(),
                );
                return;
            }
            make_output_parent(&job.output);
            let total = probe_duration_secs(&job.source, &ffprobe_exe);
            let args = build_combine_copy_args_with_subtitle(
                &job.source,
                &job.audio,
                &job.subtitle,
                &job.output,
            );
            let ok = run_tool_pass(&ffmpeg_exe, &args, total, &tx);
            let _ = tx.send(SplitMsg::Progress(if ok { 1.0 } else { 0.0 }));
            done(
                ok,
                if ok {
                    format!("Combined into one file (picture, sound and subtitles copied, nothing re-encoded):\n{}", job.output)
                } else {
                    "ffmpeg could not combine these files. Check that the first file really contains picture and the second really contains sound, that a subtitle file is a real subtitle track, and that the output file ending matches one of the choices above.".into()
                },
            );
        }
        "demux" => {
            if !Path::new(&job.source).is_file() {
                done(false, format!("That file was not found: {}", job.source));
                return;
            }
            if ffmpeg_exe.is_empty() {
                done(
                    false,
                    "Taking a file apart (demux) needs ffmpeg, which was not found on this computer. Install ffmpeg, or use the queue with Stream Copy quality to remux a single file.".into(),
                );
                return;
            }
            let selected: Vec<MediaStream> =
                job.streams.iter().filter(|s| s.selected).cloned().collect();
            if selected.is_empty() {
                done(false, "Tick at least one stream to extract.".into());
                return;
            }
            let paths = demux_output_paths(&job.source, &job.output, &job.streams);
            let dir = demux_output_dir(&job.source, &job.output);
            if let Err(e) = std::fs::create_dir_all(&dir) {
                done(false, format!("Could not create the output folder: {}", e));
                return;
            }
            let total = selected.len() as f32;
            let mut written: Vec<String> = Vec::new();
            let mut failed: Vec<String> = Vec::new();
            for (i, st) in selected.iter().enumerate() {
                let Some(pos) = job.streams.iter().position(|s| s.index == st.index) else {
                    continue;
                };
                let Some(path) = paths.get(pos).cloned().filter(|p| !p.is_empty()) else {
                    continue;
                };
                let (_, fmt) = elementary_stream_format(&st.kind, &st.codec);
                let mut args: Vec<String> = vec![
                    "-y".into(),
                    "-nostdin".into(),
                    "-i".into(),
                    job.source.clone(),
                    "-map".into(),
                    format!("0:{}", st.index),
                    "-c".into(),
                    "copy".into(),
                ];
                if let Some(f) = fmt {
                    args.push("-f".into());
                    args.push(f.into());
                }
                args.push(path.clone());
                // 0.0: the per-stream time lines are not shown; progress
                // moves once per finished stream instead.
                let ok = run_tool_pass(&ffmpeg_exe, &args, 0.0, &tx);
                let usable = ok
                    && std::fs::metadata(&path)
                        .map(|m| m.len() > 0)
                        .unwrap_or(false);
                if usable {
                    written.push(path);
                } else {
                    let _ = std::fs::remove_file(&path);
                    // Some codecs have no raw muxer: try a small
                    // Matroska file (.mka for sound) instead.
                    let fallback = Path::new(&path)
                        .with_extension(if st.kind == "audio" { "mka" } else { "mkv" })
                        .to_string_lossy()
                        .to_string();
                    let mut args2: Vec<String> = vec![
                        "-y".into(),
                        "-nostdin".into(),
                        "-i".into(),
                        job.source.clone(),
                        "-map".into(),
                        format!("0:{}", st.index),
                        "-c".into(),
                        "copy".into(),
                        fallback.clone(),
                    ];
                    if fallback == path {
                        args2 = args;
                    }
                    let ok2 = run_tool_pass(&ffmpeg_exe, &args2, 0.0, &tx);
                    if ok2
                        && std::fs::metadata(&fallback)
                            .map(|m| m.len() > 0)
                            .unwrap_or(false)
                    {
                        written.push(fallback);
                    } else {
                        failed.push(media_stream_label(st));
                    }
                }
                let _ = tx.send(SplitMsg::Progress((i + 1) as f32 / total));
            }
            let _ = tx.send(SplitMsg::Progress(if failed.is_empty() { 1.0 } else { 0.5 }));
            if written.is_empty() {
                done(
                    false,
                    "ffmpeg could not extract any of the ticked streams. Check the file plays and the output folder is writable.".into(),
                );
            } else {
                let mut msg = format!(
                    "Took the file apart into {} stream(s) (stream copy — nothing re-encoded):\n{}",
                    written.len(),
                    written.join("\n")
                );
                if !failed.is_empty() {
                    msg.push_str(&format!(
                        "\nCould not extract: {}",
                        failed.join(", ")
                    ));
                }
                done(failed.is_empty(), msg);
            }
        }
        _ => {
            // "split"
            let src_path = Path::new(&job.source);
            if !src_path.is_file() {
                done(false, format!("That file was not found: {}", job.source));
                return;
            }
            make_output_parent(&job.output);
            let src_size = std::fs::metadata(src_path).map(|m| m.len()).unwrap_or(0);
            let duration = probe_duration_secs(&job.source, &ffprobe_exe);
            let segment_secs: f32 = match job.split_by.as_str() {
                "parts" => {
                    if duration > 0.0 {
                        duration / job.parts.max(1) as f32
                    } else {
                        0.0
                    }
                }
                "size" => segment_secs_for_part_size(
                    src_size,
                    duration,
                    job.size_mb as u64 * 1024 * 1024,
                ),
                _ => job.segment_secs,
            };
            if !ffmpeg_exe.is_empty() && segment_secs > 0.0 {
                let pattern = split_output_pattern(&job.output);
                let args = build_split_copy_args(&job.source, &pattern, segment_secs);
                let ok = run_tool_pass(&ffmpeg_exe, &args, duration, &tx);
                let _ = tx.send(SplitMsg::Progress(if ok { 1.0 } else { 0.0 }));
                if ok {
                    let parts = collect_named_parts(&job.output);
                    let list = if parts.is_empty() {
                        job.output.clone()
                    } else {
                        parts.join("\n")
                    };
                    done(
                        true,
                        format!(
                            "Split into {} part(s), numbered in order (stream copy — nothing re-encoded):\n{}",
                            parts.len().max(1),
                            list
                        ),
                    );
                } else {
                    done(
                        false,
                        "ffmpeg could not split this file. MTS, M2TS, MKV, MP4 and MPG files split fine — check the file can be played and the output folder is writable.".into(),
                    );
                }
                return;
            }
            if is_ts_path(&job.source) {
                // No ffmpeg (or no known duration): cut whole TS
                // packets — the parts join back together exactly.
                let part_bytes: u64 = match job.split_by.as_str() {
                    "parts" => {
                        let n = job.parts.max(1) as u64;
                        (src_size + n - 1) / n
                    }
                    "size" => job.size_mb as u64 * 1024 * 1024,
                    _ => {
                        if duration > 0.0 && segment_secs > 0.0 {
                            (src_size as f64 * segment_secs as f64 / duration as f64) as u64
                        } else {
                            0
                        }
                    }
                };
                if part_bytes == 0 {
                    done(
                        false,
                        "Could not tell how long this file is, so it cannot be cut by time. Choose equal parts or a part size instead.".into(),
                    );
                    return;
                }
                let _ = tx.send(SplitMsg::Progress(0.3));
                match split_ts_file(&job.source, part_bytes) {
                    Ok(parts) => {
                        let _ = tx.send(SplitMsg::Progress(1.0));
                        done(
                            true,
                            format!(
                                "Split into {} part(s) by copying transport-stream packets (no ffmpeg was found):\n{}",
                                parts.len(),
                                parts.join("\n")
                            ),
                        );
                    }
                    Err(e) => done(false, e),
                }
                return;
            }
            if ffmpeg_exe.is_empty() {
                done(
                    false,
                    "Splitting this kind of file needs ffmpeg, which was not found on this computer. (MTS/M2TS transport-stream files can be split without it — choose one of those, or install ffmpeg.)".into(),
                );
            } else {
                done(
                    false,
                    "Could not tell how long this file is, so it cannot be cut into equal parts or by size. Try splitting every few minutes instead.".into(),
                );
            }
        }
    }
}

fn parse_ffmpeg_time(s: &str) -> Option<f32> {
    let mut parts = s.split(':');
    let h: f32 = parts.next()?.parse().ok()?;
    let m: f32 = parts.next()?.parse().ok()?;
    let sec: f32 = parts.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + sec)
}

// ---------- finding the real converter + preview sizing ----------

/// Length / size / dimensions of a media file, as far as they can be
/// probed without decoding it. Zeroes mean "unknown".
#[derive(Clone, Copy, Debug, Default)]
struct MediaInfo {
    duration_secs: f32,
    width: u32,
    height: u32,
}

/// Windows: start a helper program without flashing up a console window.
#[cfg(target_os = "windows")]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A helper program (ffmpeg, ffprobe, ...) set up to run unseen: no
/// console window and no keyboard input.
pub(crate) fn tool_command(exe: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// What is known about the source files shown on screen, so the window
/// never waits for ffprobe while it is drawing.
struct KnownMedia {
    checked: std::time::Instant,
    size: u64,
    modified: Option<SystemTime>,
    /// None while ffprobe is still reading it in the background.
    info: Option<MediaInfo>,
}

static KNOWN_MEDIA: std::sync::Mutex<Option<std::collections::HashMap<PathBuf, KnownMedia>>> =
    std::sync::Mutex::new(None);

/// Length, picture size and file size of `path` - answered at once from
/// memory. The first time (or when the file has changed) it is read in
/// the background and the window redraws when the answer is in.
fn media_info_cached(path: &Path, ffprobe: Option<&str>, ctx: &egui::Context) -> (MediaInfo, u64) {
    let Ok(mut guard) = KNOWN_MEDIA.lock() else {
        return (MediaInfo::default(), 0);
    };
    let known = guard.get_or_insert_with(Default::default);
    if let Some(k) = known.get(path) {
        if k.checked.elapsed() < Duration::from_secs(2) {
            return (k.info.unwrap_or_default(), k.size);
        }
    }
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified = meta.as_ref().and_then(|m| m.modified().ok());
    if let Some(k) = known.get_mut(path) {
        if k.size == size && k.modified == modified {
            k.checked = std::time::Instant::now();
            return (k.info.unwrap_or_default(), size);
        }
    }
    known.insert(
        path.to_path_buf(),
        KnownMedia { checked: std::time::Instant::now(), size, modified, info: None },
    );
    let (path, ffprobe, ctx) = (path.to_path_buf(), ffprobe.map(str::to_string), ctx.clone());
    std::thread::spawn(move || {
        let info = probe_media(&path, ffprobe.as_deref());
        if let Ok(mut guard) = KNOWN_MEDIA.lock() {
            if let Some(k) = guard.as_mut().and_then(|m| m.get_mut(&path)) {
                k.info = Some(info);
            }
        }
        ctx.request_repaint();
    });
    (MediaInfo::default(), size)
}

/// One Muxer input read in the background: its length, size and tracks.
struct MuxProbe {
    path: String,
    duration: f32,
    size: u64,
    streams: Result<Vec<MediaStream>, String>,
}

/// Is `exe` runnable?
fn tool_runs(exe: &str) -> bool {
    tool_command(exe)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Paths whose `<dir>/<name>.exe` might be ffmpeg/ffprobe: next to this
/// program, the usual install folders, and WinGet's per-user Packages
/// folder (where `winget install ffmpeg` puts it — often not on PATH
/// until the desktop restarts).
fn tool_candidate_dirs(name: &str) -> Vec<PathBuf> {
    let exe_name = format!("{}.exe", name);
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(me) = std::env::current_exe() {
        if let Some(dir) = me.parent() {
            dirs.push(dir.to_path_buf());
            dirs.push(dir.join("bin"));
        }
    }
    for base in [
        r"C:\ffmpeg\bin",
        r"C:\ffmpeg",
        r"C:\Program Files\ffmpeg\bin",
        r"C:\ProgramData\chocolatey\bin",
    ] {
        dirs.push(PathBuf::from(base));
    }
    // A program started from the Mac's Finder or Dock isn't told about
    // Homebrew's folders, so look there directly.
    #[cfg(not(target_os = "windows"))]
    for base in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin", "/usr/bin"] {
        dirs.push(PathBuf::from(base));
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(&la).join(r"Microsoft\WindowsApps"));
        let pkgs = PathBuf::from(&la).join(r"Microsoft\WinGet\Packages");
        if let Ok(entries) = std::fs::read_dir(&pkgs) {
            for entry in entries.flatten() {
                let pkg = entry.path();
                dirs.push(pkg.join("bin"));
                if let Ok(subs) = std::fs::read_dir(&pkg) {
                    for sub in subs.flatten() {
                        dirs.push(sub.path().join("bin"));
                    }
                }
            }
        }
        let _ = &exe_name;
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        dirs.push(
            PathBuf::from(&profile)
                .join("scoop")
                .join("apps")
                .join(name)
                .join("current")
                .join("bin"),
        );
    }
    dirs
}

/// Find a runnable ffmpeg/ffprobe: environment override, next to this
/// program, on PATH, then the usual install folders.
fn find_tool(name: &str) -> Option<String> {
    for var in [
        format!("MEDIA_ENCODER_{}", name.to_uppercase()),
        format!("{}_PATH", name.to_uppercase()),
    ] {
        if let Ok(v) = std::env::var(&var) {
            let v = v.trim().to_string();
            if !v.is_empty() && (Path::new(&v).is_file() || tool_runs(&v)) {
                return Some(v);
            }
        }
    }
    let exe_name = format!("{}{}", name, std::env::consts::EXE_SUFFIX);
    for dir in tool_candidate_dirs(name) {
        let cand = dir.join(&exe_name);
        if cand.is_file() {
            return Some(cand.to_string_lossy().to_string());
        }
    }
    if tool_runs(name) {
        return Some(name.to_string());
    }
    None
}

/// Official FFmpeg download page, linked from the Help menu and the
/// "Install FFmpeg" window.
const FFMPEG_DOWNLOAD_PAGE: &str = "https://www.ffmpeg.org/download.html";

/// The one-line command that installs FFmpeg on this system, shown in
/// the "Install FFmpeg" window for copying into a terminal.
fn ffmpeg_install_command_text() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "winget install --id Gyan.FFmpeg -e --accept-source-agreements --accept-package-agreements"
    }
    #[cfg(target_os = "macos")]
    {
        "brew install ffmpeg"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "sudo apt install ffmpeg   # Debian/Ubuntu - see the window for other distros"
    }
}

/// A runnable one-click installer for this system, if there is a single
/// obvious one: winget on Windows, Homebrew on macOS. Linux has several
/// package managers, so there the window shows the commands to copy
/// instead of running one blind.
fn ffmpeg_install_action() -> Option<(&'static str, Vec<&'static str>)> {
    #[cfg(target_os = "windows")]
    {
        Some((
            "winget",
            vec![
                "install",
                "--id",
                "Gyan.FFmpeg",
                "-e",
                "--accept-source-agreements",
                "--accept-package-agreements",
            ],
        ))
    }
    #[cfg(target_os = "macos")]
    {
        Some(("brew", vec!["install", "ffmpeg"]))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        None
    }
}

/// Plain instructions for installing FFmpeg by hand on each system,
/// shown in the "Install FFmpeg" window.
fn ffmpeg_install_instructions() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Windows: click \"Install with winget\" below, or run this in a terminal:\n\
         winget install --id Gyan.FFmpeg -e\n\
         (the download page button below is the manual alternative)"
    }
    #[cfg(target_os = "macos")]
    {
        "macOS: click \"Install with Homebrew\" below (needs Homebrew from brew.sh), \
         or run this in a terminal:\nbrew install ffmpeg"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "Linux: install ffmpeg with your distro's package manager:\n\
         sudo apt install ffmpeg       (Debian/Ubuntu family)\n\
         sudo dnf install ffmpeg       (Fedora/RHEL family)\n\
         sudo pacman -S ffmpeg         (Arch/Manjaro)\n\
         sudo zypper install ffmpeg    (openSUSE)"
    }
}

/// Probe duration/size with ffprobe when present; either way, fall back
/// to reading the MP4/MOV boxes ourselves for anything still unknown
/// (films often keep their index at the end of the file, hence seeking).
fn probe_media(path: &Path, ffprobe: Option<&str>) -> MediaInfo {
    let mut info = MediaInfo::default();
    if let Some(exe) = ffprobe.filter(|s| !s.is_empty()) {
        if let Ok(out) = tool_command(exe)
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
            .arg(path)
            .output()
        {
            if let Ok(s) = String::from_utf8(out.stdout) {
                info.duration_secs = s.trim().parse::<f32>().unwrap_or(0.0);
            }
        }
        if let Ok(out) = tool_command(exe)
            .args([
                "-v", "error", "-select_streams", "v:0", "-show_entries",
                "stream=width,height", "-of", "csv=p=0",
            ])
            .arg(path)
            .output()
        {
            if let Ok(s) = String::from_utf8(out.stdout) {
                let first = s.lines().next().unwrap_or("");
                let mut parts = first.split(',');
                if let (Some(w), Some(h)) = (parts.next(), parts.next()) {
                    info.width = w.trim().parse().unwrap_or(0);
                    info.height = h.trim().parse().unwrap_or(0);
                }
            }
        }
    }
    if info.duration_secs <= 0.0 || info.width == 0 {
        let m = probe_mp4(path);
        if info.duration_secs <= 0.0 {
            info.duration_secs = m.duration_secs;
        }
        if info.width == 0 {
            info.width = m.width;
            info.height = m.height;
        }
    }
    info
}

fn probe_mp4(path: &Path) -> MediaInfo {
    let mut info = MediaInfo::default();
    let Ok(mut f) = std::fs::File::open(path) else {
        return info;
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    walk_mp4_boxes(&mut f, 0, len, &mut info, 0);
    info
}

fn walk_mp4_boxes(f: &mut std::fs::File, start: u64, end: u64, info: &mut MediaInfo, depth: u32) {
    if depth > 6 || end.saturating_sub(start) < 8 {
        return;
    }
    let mut pos = start;
    while pos + 8 <= end {
        if f.seek(SeekFrom::Start(pos)).is_err() {
            return;
        }
        let mut hdr = [0u8; 8];
        if f.read_exact(&mut hdr).is_err() {
            return;
        }
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let (box_size, header_len): (u64, u64) = if size32 == 1 {
            let mut b = [0u8; 8];
            if f.read_exact(&mut b).is_err() {
                return;
            }
            (u64::from_be_bytes(b), 16)
        } else if size32 == 0 {
            (end - pos, 8)
        } else {
            (size32 as u64, 8)
        };
        if box_size < header_len {
            return;
        }
        let box_end = (pos + box_size).min(end);
        let payload_start = pos + header_len;
        match &hdr[4..8] {
            b"moov" | b"trak" | b"mdia" => {
                walk_mp4_boxes(f, payload_start, box_end, info, depth + 1)
            }
            b"mvhd" | b"mdhd" => {
                if let Some(d) = mp4_header_duration(f, payload_start, box_end) {
                    if d > info.duration_secs {
                        info.duration_secs = d;
                    }
                }
            }
            b"tkhd" => {
                if info.width == 0 && box_end >= payload_start + 8 {
                    if f.seek(SeekFrom::Start(box_end - 8)).is_ok() {
                        let mut b = [0u8; 8];
                        if f.read_exact(&mut b).is_ok() {
                            // Last two 32-bit values are width/height as
                            // 16.16 fixed point.
                            info.width = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) >> 16;
                            info.height = u32::from_be_bytes([b[4], b[5], b[6], b[7]]) >> 16;
                        }
                    }
                }
            }
            _ => {}
        }
        pos += box_size;
    }
}

fn mp4_header_duration(f: &mut std::fs::File, start: u64, end: u64) -> Option<f32> {
    let len = (end - start) as usize;
    if len < 20 {
        return None;
    }
    let mut buf = vec![0u8; len.min(40)];
    f.seek(SeekFrom::Start(start)).ok()?;
    f.read_exact(&mut buf).ok()?;
    let u32at = |i: usize| u32::from_be_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
    let (timescale, duration) = if buf[0] == 1 {
        let d = u64::from_be_bytes([
            buf[24], buf[25], buf[26], buf[27], buf[28], buf[29], buf[30], buf[31],
        ]);
        (u32at(20) as f64, d as f64)
    } else {
        (u32at(12) as f64, u32at(16) as f64)
    };
    if timescale > 0.0 && duration > 0.0 {
        Some((duration / timescale) as f32)
    } else {
        None
    }
}

/// Estimated size of the encoded file for a job: duration × (video +
/// audio bitrate). Target-bitrate jobs use their bitrate directly;
/// quality (CRF/VBR) jobs estimate bits from the pixel count, so the
/// same quality at 4K (3840×2160) comes out about four times the size
/// of 1080p — and never identical to the source just because both are
/// MP4. This is what preview mode writes, and what Export Settings
/// shows as the expected size.
fn estimated_output_bytes(job: &Job, info: &MediaInfo, src_size: u64) -> u64 {
    let audio_only = is_audio_only_format(&job.format);
    let image_seq = is_image_sequence_format(&job.format) && !audio_only;
    let fps: f64 = parse_fps_value(&job.fps)
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(25.0);
    let quality = job.quality.to_lowercase();
    let target_mode = quality.contains("target bitrate");
    // A stream-copy remux keeps every byte of picture and sound, so the
    // output is (container overhead aside) the size of the source.
    if is_stream_copy_quality(&job.quality) && src_size > 0 {
        return src_size;
    }
    let cap = disc_bitrate_cap(&job.format);

    let mut v_kbps = 0.0f64;
    if job.export_video && !audio_only && !image_seq {
        if target_mode {
            // Same ceilings the real encode uses (disc video cap and
            // combined video+audio cap), so estimates stay honest.
            v_kbps = effective_video_bitrate(job) as f64;
        } else {
            let (sw, sh) = spec_frame_size(&job.format, job.width, job.height, &job.fps);
            let w = sw.max(16) as f64;
            let h = sh.max(16) as f64;
            let bpp = if quality.contains("highest") {
                0.42
            } else if quality.contains("medium") {
                0.075
            } else if quality.contains("low") {
                0.035
            } else if quality.contains("match source") {
                0.14
            } else {
                0.18 // High Quality (VBR)
            };
            v_kbps = w * h * fps.max(1.0) * bpp / 1000.0;
        }
        if cap > 0 {
            v_kbps = v_kbps.min(cap as f64);
        }
        let total_cap = disc_total_cap(&job.format);
        if total_cap > 0 && job.export_audio {
            let a = job_audio_kbps_estimate(job) as f64;
            if a > 0.0 && v_kbps + a > total_cap as f64 {
                v_kbps = (total_cap as f64 - a).max(100.0);
            }
        }
    }

    let mut a_kbps = 0.0f64;
    if job.export_audio && !image_seq && !is_m2v_format(&job.format) && !job.format.to_lowercase().contains("gif") {
        if is_atmos_joc_codec(&job.audio_codec) {
            a_kbps = if job.audio_bitrate_kbps > 0 {
                job.audio_bitrate_kbps.min(768)
            } else {
                768
            } as f64;
        } else if job.audio_bitrate_kbps > 0 {
            let acap = disc_audio_bitrate_cap(&job.format, &job.audio_codec);
            a_kbps = if acap > 0 {
                job.audio_bitrate_kbps.min(acap) as f64
            } else {
                job.audio_bitrate_kbps as f64
            };
        } else if audio_is_lossless(&job.audio_codec) {
            // Lossless/copy audio keeps roughly its share of the source.
            if info.duration_secs > 0.0 && src_size > 0 {
                let total = src_size as f64 * 8.0 / info.duration_secs as f64 / 1000.0;
                a_kbps = (total * 0.15).max(192.0);
            } else if channel_count(&job.audio_channels) > 2 {
                a_kbps = 640.0;
            } else {
                a_kbps = 256.0;
            }
        } else if channel_count(&job.audio_channels) > 2 {
            a_kbps = 384.0;
        } else {
            a_kbps = 192.0;
        }
    }

    let total_kbps = v_kbps + a_kbps;
    if total_kbps <= 0.0 {
        return src_size;
    }
    let duration = if info.duration_secs > 0.0 {
        info.duration_secs as f64
    } else if src_size > 0 {
        src_size as f64 * 8.0 / (total_kbps * 1000.0)
    } else {
        60.0
    };
    let bytes = (duration * total_kbps * 1000.0 / 8.0).round();
    if bytes > 0.0 {
        bytes as u64
    } else {
        src_size
    }
}

fn fmt_bytes(n: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    if n < KB {
        format!("{} B", n)
    } else if n < MB {
        format!("{:.1} KB", n as f64 / KB as f64)
    } else if n < GB {
        format!("{:.1} MB", n as f64 / MB as f64)
    } else {
        format!("{:.2} GB", n as f64 / GB as f64)
    }
}

/// Preview-mode output (no ffmpeg): a small explanatory header followed
/// by a file of exactly the estimated encoded size. The size is the
/// point — a 4K request produces a ~4× (or bitrate-set) larger file,
/// visible in any file manager, instead of a copy of the source.
fn write_preview_file(dst_path: &str, header: &str, target: u64) -> bool {
    let dst = Path::new(dst_path);
    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let mut f = match std::fs::File::create(dst) {
        Ok(f) => f,
        Err(_) => return false,
    };
    if f.write_all(header.as_bytes()).is_err() {
        return false;
    }
    let len = target.max(header.len() as u64);
    if f.set_len(len).is_err() {
        return false;
    }
    f.flush().is_ok()
}

fn preview_header(job: &Job, target: u64, extra: &str) -> String {
    format!(
        "ChimeraCraftHD preview output (ffmpeg was not found, so this file was not really converted).\n\
         Source: {}\n\
         Requested: {} {}x{} {} at {} kbps video / {} kbps audio\n\
         Estimated encoded size: {} bytes\n\
         {}{}\
         Install ffmpeg and encode again for a real converted file.\n",
        job.source,
        job.format,
        job.width,
        job.height,
        job.fps,
        job.bitrate_kbps,
        job.audio_bitrate_kbps,
        target,
        extra,
        if extra.is_empty() { String::new() } else { "\n".to_string() }
    )
}

fn write_preview_output(job: &Job, info: &MediaInfo, target: u64) -> bool {
    let authoring = !job.authoring_export.trim().is_empty()
        && !job.authoring_export.to_lowercase().contains("none")
        && job.export_video
        && job.export_audio
        && !is_audio_only_format(&job.format);
    let parts = if authoring || job.split_mode.to_lowercase().contains("split") {
        split_part_count(job, info.duration_secs)
    } else {
        1
    };
    if authoring {
        // Preview of the Encore/DiscCraft export: separate video and
        // audio placeholder files (sized for their streams, split into
        // the same numbered parts) plus the notes sheet.
        let src_size = std::fs::metadata(&job.source).map(|m| m.len()).unwrap_or(0);
        let mut vjob = job.clone();
        vjob.export_audio = false;
        let v_total = estimated_output_bytes(&vjob, info, src_size);
        let mut ajob = job.clone();
        ajob.export_video = false;
        let a_total = estimated_output_bytes(&ajob, info, src_size);
        let v_total = if v_total > 0 { v_total } else { target * 9 / 10 };
        let a_total = if a_total > 0 { a_total } else { target / 10 };
        let vpath = authoring_video_path(&job.output, &job.format);
        let apath = authoring_audio_path(&job.output, &job.audio_codec);
        let mut ok = true;
        for n in 0..parts.max(1) {
            let (vp, ap) = if parts > 1 {
                (split_part_path(&vpath, n), split_part_path(&apath, n))
            } else {
                (vpath.clone(), apath.clone())
            };
            let vsize = if parts > 1 { v_total / parts as u64 } else { v_total };
            let asize = if parts > 1 { a_total / parts as u64 } else { a_total };
            let extra = format!(
                "Authoring export for {} (preview): video-only and audio-only files.\n",
                job.authoring_export
            );
            ok &= write_preview_file(&vp, &preview_header(job, vsize, &extra), vsize.max(1));
            ok &= write_preview_file(&ap, &preview_header(job, asize, &extra), asize.max(1));
        }
        let manifest_path = authoring_path(&job.output, "authoring", "txt");
        let _ = std::fs::write(&manifest_path, authoring_manifest_text(job, info.duration_secs));
        return ok;
    }
    if parts > 1 {
        // Preview of a split encode: one sized placeholder per part.
        let mut ok = true;
        for n in 0..parts {
            let p = split_part_path(&job.output, n);
            let size = if n + 1 == parts {
                target - (target / parts as u64) * (parts as u64 - 1)
            } else {
                target / parts as u64
            };
            let extra = format!(
                "Split part {} of {} ({}) of the full encode.",
                n + 1,
                parts,
                if job.split_mode.contains("disc") {
                    job.split_disc.clone()
                } else {
                    format!("{} equal parts", parts)
                }
            );
            ok &= write_preview_file(&p, &preview_header(job, size, &extra), size.max(1));
        }
        return ok;
    }
    write_preview_file(&job.output, &preview_header(job, target, ""), target)
}

fn save_color_image(img: &egui::ColorImage, path: &Path) -> bool {
    let (w, h) = (img.size[0] as u32, img.size[1] as u32);
    if w == 0 || h == 0 {
        return false;
    }
    let mut rgb = image::RgbImage::new(w, h);
    for (x, y, pixel) in rgb.enumerate_pixels_mut() {
        let c = img[(x as usize, y as usize)];
        *pixel = image::Rgb([c.r(), c.g(), c.b()]);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    rgb.save(path).is_ok()
}

// ---------- drawing helpers ----------
fn draw_disclosure(painter: &egui::Painter, center: egui::Pos2, expanded: bool, color: Color32) {
    let s = 4.2;
    let pts = if expanded {
        vec![
            egui::pos2(center.x - s, center.y - 2.0),
            egui::pos2(center.x + s, center.y - 2.0),
            egui::pos2(center.x, center.y + 3.0),
        ]
    } else {
        vec![
            egui::pos2(center.x - 2.0, center.y - s),
            egui::pos2(center.x - 2.0, center.y + s),
            egui::pos2(center.x + 3.0, center.y),
        ]
    };
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn paint_text(painter: &egui::Painter, pos: egui::Pos2, text: &str, size: f32, color: Color32) {
    painter.text(
        pos,
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(size),
        color,
    );
}

/// Space between a panel's frame and everything inside it, so no
/// toolbar button or table touches or crosses the frame lines (the tab
/// strip ends 21 px below the panel's top edge).
const PANEL_PAD_X: f32 = 5.0;
const PANEL_PAD_TOP: f32 = 25.0;
const PANEL_PAD_BOTTOM: f32 = 5.0;

fn table_header(ui: &egui::Ui, rect: Rect, cols: &[(&str, f32)], pal: &Palette) {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, pal.header_bg);
    painter.line_segment(
        [egui::pos2(rect.min.x, rect.max.y - 0.5), egui::pos2(rect.max.x, rect.max.y - 0.5)],
        Stroke::new(1.0, pal.border),
    );
    for (i, (label, frac)) in cols.iter().enumerate() {
        let x = rect.min.x + rect.width() * frac + 4.0;
        let end = rect.min.x + rect.width() * cols.get(i + 1).map_or(1.0, |c| c.1);
        text_in(painter, egui::pos2(x, rect.center().y), end - x - 4.0, label, 11.0, pal.muted);
    }
}

/// Left-aligned text centred on `pos.y`, shortened with "…" to stay within
/// `max_width`. Returns the width used.
fn text_in(painter: &egui::Painter, pos: egui::Pos2, max_width: f32, text: &str, size: f32, color: Color32) -> f32 {
    if max_width < 6.0 || text.is_empty() {
        return 0.0;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(size), color);
    job.wrap.max_width = max_width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    let used = galley.size();
    painter.galley(pos - Vec2::new(0.0, used.y / 2.0), galley, color);
    used.x
}

/// Centred, wrapped text: draw the galley at its top-centre point.
fn centred_text(ui: &egui::Ui, text: &str, max_width: f32, size: f32, color: Color32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), FontId::proportional(size), color, max_width.max(40.0));
    job.halign = egui::Align::Center;
    ui.painter().layout_job(job)
}

/// A full-width button for the button columns beside the Muxer's lists.
fn side_button(ui: &mut egui::Ui, label: &str, enabled: bool, width: f32) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| ui.add_sized([width, 22.0], egui::Button::new(label)))
        .inner
}

/// One table cell: text clipped to its width, left aligned, clickable.
fn table_cell(ui: &mut egui::Ui, width: f32, text: &str, color: Color32, fill: Color32, header: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 19.0), Sense::click());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, 0.0, fill);
    }
    if header {
        painter.line_segment([rect.right_top(), rect.right_bottom()], Stroke::new(1.0, Color32::from_black_alpha(90)));
    }
    let pos = if header { rect.center() } else { rect.left_center() + Vec2::new(4.0, 0.0) };
    let align = if header { Align2::CENTER_CENTER } else { Align2::LEFT_CENTER };
    painter.text(pos, align, text, FontId::proportional(11.5), color);
    resp
}

/// A titled frame (like a classic group box) that keeps its contents
/// inside its border.
fn group_box<R>(ui: &mut egui::Ui, title: &str, pal: &Palette, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(2.0);
    ui.label(egui::RichText::new(title).size(11.5).color(pal.text));
    egui::Frame::none()
        .stroke(Stroke::new(1.0, pal.border))
        .rounding(3.0)
        .inner_margin(egui::Margin::same(6.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// "Label [number]" on one row.
fn labeled_number(ui: &mut egui::Ui, label: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.add_sized([120.0, 18.0], egui::Label::new(label));
        ui.add(egui::DragValue::new(value).clamp_range(range).speed(10.0).max_decimals(3));
    });
}

fn small_button(ui: &mut egui::Ui, label: &str, tooltip: &str, pal: &Palette) -> egui::Response {
    let btn = egui::Button::new(egui::RichText::new(label).size(11.0).color(pal.text))
        .fill(pal.button_bg)
        .stroke(Stroke::new(1.0, pal.border));
    ui.add(btn).on_hover_text(tooltip)
}

fn toolbar_button(ui: &mut egui::Ui, label: &str, tooltip: &str, enabled: bool, pal: &Palette) -> egui::Response {
    let color = if enabled { pal.text } else { pal.muted };
    let btn = egui::Button::new(egui::RichText::new(label).size(12.0).color(color))
        .fill(pal.button_bg)
        .stroke(Stroke::new(1.0, pal.border));
    let resp = ui.add_enabled(enabled, btn);
    resp.on_hover_text(tooltip)
}

/// A rounded note, at most `max_width` wide (the words wrap to fit).
/// `center` is the middle of its first line. Returns its outline.
fn pill_text(ui: &egui::Ui, center: egui::Pos2, text: &str, max_width: f32, pal: &Palette) -> Rect {
    let galley = centred_text(ui, text, max_width - 28.0, 11.5, pal.text);
    let size = galley.size();
    let rect = Rect::from_min_size(
        egui::pos2(center.x - size.x / 2.0 - 22.0, center.y - 11.0),
        Vec2::new(size.x + 44.0, (size.y + 8.0).max(22.0)),
    );
    let limit = Rect::from_center_size(rect.center(), Vec2::new(max_width, rect.height()));
    let rect = rect.intersect(limit);
    ui.painter().rect_filled(rect, 11.0, pal.pill_bg);
    ui.painter().galley(egui::pos2(center.x, rect.center().y - size.y / 2.0), galley, pal.text);
    rect
}

// ---------- the program's picture ----------
// The picture the person attached, carried inside the program so it is
// always there (no separate file needed next to the program).
const LOGO_JPEG: &[u8] = include_bytes!("../assets/chimeracrafthd.jpg");

/// Decode the attached picture to plain RGBA pixels, for the window icon
/// and the About window. None when the picture cannot be read.
fn logo_pixels() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(LOGO_JPEG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

/// The picture sized for the window/taskbar icon. Windows icons are
/// at most 256x256; handing the window the full 1024x1024 picture
/// left the icon blank, so it is scaled down to the largest standard
/// icon size first. None when the picture cannot be read.
fn window_icon_pixels() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(LOGO_JPEG).ok()?.to_rgba8();
    let img = image::imageops::resize(&img, 256, 256, image::imageops::FilterType::Lanczos3);
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

/// Windows: make the program picture stick on the title bar, the taskbar
/// button and Alt+Tab.
///
/// Why it used to go blank: the window library sets the large (taskbar /
/// Alt+Tab) icon only if our window happens to be the active window when it
/// tries, and its window class has no icon at all. If the window started
/// without focus, or Windows re-read the class icon later, the large icon
/// fell back to the blank default and the picture "disappeared".
///
/// The fix loads the icon that build.rs embeds in the .exe (resource 1,
/// the same multi-size .ico Explorer shows) at the exact large and small
/// sizes, sets both per-window icons AND the window-class icons (the
/// fallback Windows uses whenever a per-window icon is reset), and puts
/// them back if anything replaces them later.
#[cfg(target_os = "windows")]
mod win_icon {
    use std::sync::OnceLock;

    type Hwnd = isize;
    type Hicon = isize;

    const WM_SETICON: u32 = 0x0080;
    const WM_GETICON: u32 = 0x007F;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTCOLOR: u32 = 0;
    const SM_CXICON: i32 = 11;
    const SM_CXSMICON: i32 = 49;
    const GCLP_HICON: i32 = -14;
    const GCLP_HICONSM: i32 = -34;

    #[link(name = "user32")]
    extern "system" {
        fn EnumThreadWindows(
            thread: u32,
            callback: unsafe extern "system" fn(Hwnd, isize) -> i32,
            lparam: isize,
        ) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn LoadImageW(hinst: isize, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> isize;
        fn GetSystemMetrics(index: i32) -> i32;
        fn CreateIconFromResourceEx(
            bits: *const u8,
            size: u32,
            is_icon: i32,
            version: u32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn SetClassLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> usize;
        #[cfg(target_pointer_width = "32")]
        fn SetClassLongW(hwnd: Hwnd, index: i32, value: i32) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    unsafe fn set_class_icon(hwnd: Hwnd, index: i32, icon: Hicon) {
        #[cfg(target_pointer_width = "64")]
        SetClassLongPtrW(hwnd, index, icon);
        #[cfg(target_pointer_width = "32")]
        SetClassLongW(hwnd, index, icon as i32);
    }

    /// An icon of `size` pixels: the .exe's own icon resource when it was
    /// embedded, otherwise made from the picture compiled into the program.
    fn load(size: i32) -> Hicon {
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            // MAKEINTRESOURCE(1): build.rs writes `1 ICON "...ico"`.
            let h = LoadImageW(module, 1usize as *const u16, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
            if h != 0 {
                return h;
            }
        }
        let Some((rgba, w, h)) = super::window_icon_pixels() else {
            return 0;
        };
        let Some(img) = image::RgbaImage::from_raw(w, h, rgba) else {
            return 0;
        };
        let img = image::imageops::resize(&img, size as u32, size as u32, image::imageops::FilterType::Lanczos3);
        let mut png = Vec::new();
        if img
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageOutputFormat::Png)
            .is_err()
        {
            return 0;
        }
        unsafe {
            CreateIconFromResourceEx(png.as_ptr(), png.len() as u32, 1, 0x0003_0000, size, size, LR_DEFAULTCOLOR)
        }
    }

    /// (large, small) icons, made once and kept for the program's life.
    fn icons() -> (Hicon, Hicon) {
        static ICONS: OnceLock<(Hicon, Hicon)> = OnceLock::new();
        *ICONS.get_or_init(|| unsafe {
            (load(GetSystemMetrics(SM_CXICON).max(32)), load(GetSystemMetrics(SM_CXSMICON).max(16)))
        })
    }

    unsafe extern "system" fn collect(hwnd: Hwnd, lparam: isize) -> i32 {
        if IsWindowVisible(hwnd) != 0 {
            (*(lparam as *mut Vec<Hwnd>)).push(hwnd);
        }
        1
    }

    /// The program's visible windows (all on the UI thread).
    fn windows() -> Vec<Hwnd> {
        let mut found: Vec<Hwnd> = Vec::new();
        unsafe {
            EnumThreadWindows(GetCurrentThreadId(), collect, &mut found as *mut Vec<Hwnd> as isize);
        }
        found
    }

    /// Set (or restore) the icons on every visible window of the program.
    pub fn ensure() {
        let (big, small) = icons();
        if big == 0 || small == 0 {
            return;
        }
        for hwnd in windows() {
            unsafe {
                if SendMessageW(hwnd, WM_GETICON, ICON_BIG, 0) != big {
                    set_class_icon(hwnd, GCLP_HICON, big);
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG, big);
                }
                if SendMessageW(hwnd, WM_GETICON, ICON_SMALL, 0) != small {
                    set_class_icon(hwnd, GCLP_HICONSM, small);
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL, small);
                }
            }
        }
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(event: i32, flags: u32, item1: *const u8, item2: *const u8);
    }

    /// After an install or update, Windows can go on showing the icon it
    /// remembered for the old program file (blank, if that one had none).
    /// The first time each version runs from each place, ask Explorer to
    /// read icons again - the documented way, nothing is deleted.
    pub fn refresh_after_update() {
        std::thread::spawn(|| {
            let (Ok(exe), Ok(base)) = (std::env::current_exe(), std::env::var("LOCALAPPDATA")) else {
                return;
            };
            let stamp = format!("{} {}", env!("CARGO_PKG_VERSION"), exe.display());
            let dir = std::path::Path::new(&base).join("ChimeraCraftHD");
            let file = dir.join("icon-refreshed.txt");
            if std::fs::read_to_string(&file).map(|s| s == stamp).unwrap_or(false) {
                return;
            }
            const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
            const SHCNF_FLUSHNOWAIT: u32 = 0x3000;
            // SAFETY: a plain notification that takes no data.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_FLUSHNOWAIT, std::ptr::null(), std::ptr::null()) };
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(&file, stamp);
        });
    }

    /// Called every frame: checks on the first 20 frames, then every 10th.
    pub fn tick() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static FRAMES: AtomicU32 = AtomicU32::new(0);
        let n = FRAMES.fetch_add(1, Ordering::Relaxed);
        if n < 20 || n % 10 == 0 {
            ensure();
        }
    }

    /// Test hook: the large and small icon handles (0 when they failed).
    #[cfg(test)]
    pub fn loaded() -> (isize, isize) {
        icons()
    }
}

/// The picture the person attached for the start-up splash (a round badge
/// with a transparent background, so it sits nicely on the blue glow).
const SPLASH_PNG: &[u8] = include_bytes!("../assets/picture-3.png");

/// Decode the splash picture to plain RGBA pixels. None when it cannot be
/// read (the splash then still draws its background and progress bar).
fn splash_logo_pixels() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(SPLASH_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((img.into_raw(), w, h))
}

// ---------- start-up splash: the cat turns into the dog ----------
/// How long the splash stays up, in seconds, before the main window opens.
const SPLASH_TOTAL: f32 = 3.0;

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_colour(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        lerp_f32(a.r() as f32, b.r() as f32, t) as u8,
        lerp_f32(a.g() as f32, b.g() as f32, t) as u8,
        lerp_f32(a.b() as f32, b.b() as f32, t) as u8,
        lerp_f32(a.a() as f32, b.a() as f32, t) as u8,
    )
}

fn faded(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

fn smooth_step(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ellipse_points(center: egui::Pos2, rx: f32, ry: f32, n: usize) -> Vec<egui::Pos2> {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            egui::pos2(center.x + rx * a.cos(), center.y + ry * a.sin())
        })
        .collect()
}

fn paint_ellipse(
    painter: &egui::Painter,
    center: egui::Pos2,
    rx: f32,
    ry: f32,
    fill: Color32,
    stroke: Stroke,
) {
    painter.add(egui::Shape::convex_polygon(
        ellipse_points(center, rx, ry, 48),
        fill,
        stroke,
    ));
}

fn paint_triangle(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    c: egui::Pos2,
    fill: Color32,
) {
    painter.add(egui::Shape::convex_polygon(
        vec![a, b, c],
        fill,
        Stroke::NONE,
    ));
}

/// Draw the chimera at `center`: a cat that turns into a dog as `morph`
/// runs from 0 to 1. Everything is plain shapes measured in units of
/// `scale` pixels, so it stays crisp at any window size.
fn draw_chimera(painter: &egui::Painter, center: egui::Pos2, scale: f32, morph: f32, time: f32) {
    let s = scale;
    let m = smooth_step((morph - 0.10) / 0.80);
    let bob = (time * 2.6).sin() * 0.02 * (1.0 - m) + (time * 3.6).sin() * 0.015 * m;
    let c = egui::pos2(center.x, center.y + bob * s);
    let p = |x: f32, y: f32| egui::pos2(c.x + x * s, c.y + y * s);

    let fur_cat = Color32::from_rgb(0xe8, 0xa1, 0x5a);
    let fur_dog = Color32::from_rgb(0xc9, 0x8f, 0x52);
    let fur = lerp_colour(fur_cat, fur_dog, m);
    let stripe = Color32::from_rgb(0xc2, 0x76, 0x2f);
    let ear_dog = Color32::from_rgb(0x8a, 0x5a, 0x33);
    let cream = Color32::from_rgb(0xf6, 0xe6, 0xc8);
    let pink = Color32::from_rgb(0xef, 0x9c, 0xa8);
    let dark = Color32::from_rgb(0x3b, 0x26, 0x17);
    let line = (0.022 * s).max(1.0);

    // soft ground shadow
    paint_ellipse(
        painter,
        p(0.0, 1.02),
        0.85 * s,
        0.13 * s,
        Color32::from_rgba_unmultiplied(0, 0, 0, 46),
        Stroke::NONE,
    );

    // tail: a curve of shrinking circles, curling as a cat and wagging as a dog
    let wag = (time * 9.0).sin() * m;
    let curl = (time * 2.0).sin() * (1.0 - m) * 0.06;
    let base = p(0.40, 0.62);
    let ctrl = p(1.16 + curl, 0.60 - m * 0.10 + wag * 0.06);
    let tip = p(0.92 + curl, 0.02 + wag * 0.16);
    for i in 0..=22 {
        let q = i as f32 / 22.0;
        let one = 1.0 - q;
        let pos = egui::pos2(
            one * one * base.x + 2.0 * one * q * ctrl.x + q * q * tip.x,
            one * one * base.y + 2.0 * one * q * ctrl.y + q * q * tip.y,
        );
        let r = (0.085 - q * 0.045) * s;
        painter.circle_filled(pos, r.max(1.0), fur);
    }

    // body and paws
    paint_ellipse(painter, p(0.0, 0.80), 0.50 * s, 0.27 * s, fur, Stroke::NONE);
    paint_ellipse(
        painter,
        p(0.0, 0.86),
        0.24 * s,
        0.16 * s,
        faded(cream, 0.85),
        Stroke::NONE,
    );
    for side in [-1.0f32, 1.0] {
        paint_ellipse(
            painter,
            p(side * 0.24, 0.98),
            0.14 * s,
            0.08 * s,
            cream,
            Stroke::NONE,
        );
    }

    // cat ears (behind the head, fading out)
    let cat_a = 1.0 - m;
    if cat_a > 0.01 {
        for side in [-1.0f32, 1.0] {
            paint_triangle(
                painter,
                p(side * 0.62, -0.40),
                p(side * 0.31, -0.99),
                p(side * 0.05, -0.43),
                faded(fur_cat, cat_a),
            );
            paint_triangle(
                painter,
                p(side * 0.54, -0.46),
                p(side * 0.31, -0.83),
                p(side * 0.18, -0.47),
                faded(pink, cat_a * 0.95),
            );
        }
    }

    // head
    let head_rx = lerp_f32(0.73, 0.80, m);
    let head_ry = lerp_f32(0.61, 0.62, m);
    paint_ellipse(
        painter,
        p(0.0, 0.02),
        head_rx * s,
        head_ry * s,
        fur,
        Stroke::new(line, faded(dark, 0.25)),
    );

    // cat forehead stripes (fade out)
    if cat_a > 0.01 {
        for dx in [-0.20f32, 0.0, 0.20] {
            painter.line_segment(
                [p(dx, -0.46), p(dx * 1.12, -0.24)],
                Stroke::new(line * 1.6, faded(stripe, 0.75 * cat_a)),
            );
        }
    }

    // dog patch around one eye (fade in)
    if m > 0.01 {
        paint_ellipse(
            painter,
            p(0.31, -0.03),
            0.27 * s,
            0.28 * s,
            faded(ear_dog, 0.55 * m),
            Stroke::NONE,
        );
        paint_ellipse(
            painter,
            p(0.31, -0.18),
            0.10 * s,
            0.07 * s,
            faded(cream, 0.9 * m),
            Stroke::NONE,
        );
    }

    // dog ears (in front of the head sides, fading in)
    if m > 0.01 {
        for side in [-1.0f32, 1.0] {
            let flap = (time * 3.0).sin() * 0.02 * m;
            paint_ellipse(
                painter,
                p(side * 0.70, 0.04 + flap),
                0.24 * s,
                0.44 * s,
                faded(ear_dog, m),
                Stroke::NONE,
            );
            paint_ellipse(
                painter,
                p(side * 0.70, 0.13 + flap),
                0.12 * s,
                0.26 * s,
                faded(Color32::from_rgb(0x69, 0x40, 0x24), m),
                Stroke::NONE,
            );
        }
    }

    // muzzle
    let mz_rx = lerp_f32(0.17, 0.31, m);
    let mz_ry = lerp_f32(0.10, 0.19, m);
    paint_ellipse(painter, p(0.0, 0.35), mz_rx * s, mz_ry * s, cream, Stroke::NONE);

    // eyes (blinking every few seconds)
    let phase = (time % 3.4) / 3.4;
    let open = 1.0 - if phase > 0.96 {
        ((phase - 0.96) / 0.04 * std::f32::consts::PI).sin()
    } else {
        0.0
    };
    let iris = lerp_colour(
        Color32::from_rgb(0x7f, 0xb0, 0x69),
        Color32::from_rgb(0x6b, 0x44, 0x23),
        m,
    );
    for side in [-1.0f32, 1.0] {
        paint_ellipse(
            painter,
            p(side * 0.28, -0.04),
            0.105 * s,
            0.115 * s * open.max(0.15),
            cream,
            Stroke::NONE,
        );
        if open > 0.2 {
            painter.circle_filled(p(side * 0.28, -0.04), 0.075 * s, iris);
            painter.circle_filled(p(side * 0.28, -0.04), 0.042 * s * open, dark);
            painter.circle_filled(p(side * 0.28 - 0.025, -0.07), 0.018 * s, Color32::WHITE);
        } else {
            painter.line_segment(
                [p(side * 0.18, -0.04), p(side * 0.38, -0.04)],
                Stroke::new(line, dark),
            );
        }
    }

    // nose: the cat's little pink triangle becomes the dog's round dark nose
    if cat_a > 0.01 {
        paint_triangle(
            painter,
            p(-0.06, 0.20),
            p(0.06, 0.20),
            p(0.0, 0.28),
            faded(Color32::from_rgb(0xd9, 0x7f, 0x8e), cat_a),
        );
    }
    if m > 0.01 {
        paint_ellipse(
            painter,
            p(0.0, 0.21),
            0.095 * s,
            0.07 * s,
            faded(dark, m),
            Stroke::NONE,
        );
        painter.circle_filled(p(-0.02, 0.19), 0.018 * s, faded(Color32::WHITE, 0.7 * m));
    }

    // mouth: a cat's small "w" becomes a dog's big smile with its tongue out
    if cat_a > 0.01 {
        let st = Stroke::new(line, faded(dark, cat_a));
        painter.line_segment([p(0.0, 0.27), p(0.0, 0.33)], st);
        painter.add(egui::Shape::line(
            vec![
                p(-0.09, 0.33),
                p(-0.045, 0.38),
                p(0.0, 0.33),
                p(0.045, 0.38),
                p(0.09, 0.33),
            ],
            st,
        ));
    }
    if m > 0.01 {
        let st = Stroke::new(line * 1.2, faded(dark, m));
        let smile: Vec<egui::Pos2> = (0..=16)
            .map(|i| {
                let x = -0.13 + 0.26 * i as f32 / 16.0;
                let y = 0.32 + 0.10 * (1.0 - (x / 0.13) * (x / 0.13));
                p(x, y)
            })
            .collect();
        painter.add(egui::Shape::line(smile, st));
        paint_ellipse(
            painter,
            p(0.0, 0.46),
            0.085 * s,
            0.07 * s,
            faded(pink, m),
            Stroke::NONE,
        );
        painter.line_segment(
            [p(0.0, 0.42), p(0.0, 0.50)],
            Stroke::new(line * 0.8, faded(Color32::from_rgb(0xc7, 0x63, 0x74), m)),
        );
    }

    // whiskers (cat only)
    if cat_a > 0.01 {
        let st = Stroke::new(line * 0.7, faded(dark, 0.7 * cat_a));
        for (sy, ey) in [(0.30, 0.20), (0.34, 0.34), (0.38, 0.46)] {
            painter.line_segment([p(-0.22, sy), p(-0.76, ey)], st);
            painter.line_segment([p(0.22, sy), p(0.76, ey)], st);
        }
    }

    // sparkles that burst while the change happens
    let burst = (m * std::f32::consts::PI).sin();
    if burst > 0.01 {
        for i in 0..10 {
            let a = i as f32 / 10.0 * std::f32::consts::TAU + time * 0.5;
            let r = 1.05 + 0.10 * (time * 3.0 + i as f32).sin();
            let pos = p(a.cos() * r, a.sin() * r * 0.72);
            let twinkle = 0.5 + 0.5 * (time * 6.0 + i as f32 * 1.7).sin();
            let size = (0.02 + 0.025 * twinkle) * s * burst;
            let col = faded(
                Color32::from_rgb(0xff, 0xd9, 0x8a),
                burst * (0.45 + 0.55 * twinkle),
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    egui::pos2(pos.x, pos.y - size),
                    egui::pos2(pos.x + size * 0.4, pos.y),
                    egui::pos2(pos.x, pos.y + size),
                    egui::pos2(pos.x - size * 0.4, pos.y),
                ],
                col,
                Stroke::NONE,
            ));
        }
    }

    // a little meow that becomes a woof
    let (word, wa) = if m < 0.5 {
        ("meow…", 1.0 - m * 2.0)
    } else {
        ("woof!", (m - 0.5) * 2.0)
    };
    if wa > 0.02 {
        painter.text(
            p(0.92, -0.68),
            Align2::LEFT_CENTER,
            word,
            FontId::proportional((0.16 * s).max(11.0)),
            faded(Color32::from_rgb(0xea, 0xf4, 0xff), wa * 0.9),
        );
    }
}

/// The whole splash screen: a glowing blue sky, the person's picture shown
/// large, and a progress bar with a percentage. `time` is in seconds.
fn draw_splash(ui: &mut egui::Ui, pal: &Palette, time: f32, logo: Option<&egui::TextureHandle>) {
    let rect = ui.max_rect();
    let painter = ui.painter();

    // Deep blue night sky, darker at the top and glowing towards the middle.
    // Darkened like the rest of the interface blue (most recently a further 20%).
    let top = darkened_blue(Color32::from_rgb(0x00, 0x06, 0x14));
    let bottom = darkened_blue(Color32::from_rgb(0x00, 0x31, 0x60));
    let bands = 56;
    for i in 0..bands {
        let t0 = i as f32 / bands as f32;
        let t1 = (i + 1) as f32 / bands as f32;
        let band = Rect::from_min_max(
            egui::pos2(rect.left(), rect.top() + rect.height() * t0),
            egui::pos2(rect.right(), rect.top() + rect.height() * t1 + 1.0),
        );
        painter.rect_filled(band, 0.0, translucent(lerp_colour(top, bottom, t0)));
    }

    // The glowing blue halo behind the picture: a radial gradient painted as
    // nested circles, gently breathing so the badge looks lit.
    let stage = egui::pos2(rect.center().x, rect.top() + rect.height() * 0.385);
    let pulse = 1.0 + 0.035 * (time * 1.9).sin();
    let sky = lerp_colour(top, bottom, 0.385);
    let glow = darkened_blue(Color32::from_rgb(0x2f, 0x8f, 0xdf));
    let steps = 52;
    for i in 0..steps {
        let t = i as f32 / (steps - 1) as f32; // 0 outer .. 1 inner
        let radius = rect.height() * (0.42 - 0.25 * t) * pulse;
        let smooth = t * t * (3.0 - 2.0 * t);
        let strength = 0.62 * smooth * (1.0 + 0.08 * (time * 1.9).sin());
        painter.circle_filled(stage, radius, lerp_colour(sky, glow, strength));
    }
    painter.circle_filled(
        stage,
        rect.height() * 0.14 * pulse,
        lerp_colour(sky, darkened_blue(Color32::from_rgb(0x9f, 0xd8, 0xff)), 0.5),
    );

    // slow dashed orbit around the picture, like a film reel turning
    let ring = rect.height() * 0.25;
    for i in 0..28 {
        let a = i as f32 / 28.0 * std::f32::consts::TAU + time * 0.22;
        let p0 = egui::pos2(stage.x + ring * a.cos(), stage.y + ring * a.sin());
        let a1 = a + 0.075;
        let p1 = egui::pos2(stage.x + ring * a1.cos(), stage.y + ring * a1.sin());
        painter.line_segment(
            [p0, p1],
            // Same darker blue (159,208,247 through darkened_blue), kept faint on purpose.
            Stroke::new(1.5, darkened_blue(Color32::from_rgba_unmultiplied(159, 208, 247, 46))),
        );
    }

    // The picture, shown large: it breathes gently so the opening feels alive.
    if let Some(tex) = logo {
        let native = tex.size_vec2();
        let aspect = (native.x / native.y.max(1.0)).max(0.2);
        let mut h = (rect.height() * 0.40).min(rect.width() * 0.40);
        let mut w = h * aspect;
        if w > rect.width() * 0.60 {
            w = rect.width() * 0.60;
            h = w / aspect;
        }
        let breathe = 1.0 + 0.012 * (time * 2.2).sin();
        let size = Vec2::new(w * breathe, h * breathe);
        painter.image(
            tex.id(),
            Rect::from_center_size(stage, size),
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    // name
    painter.text(
        egui::pos2(rect.center().x, rect.top() + rect.height() * 0.61),
        Align2::CENTER_CENTER,
        "ChimeraCraftHD",
        FontId::proportional(30.0),
        Color32::from_rgb(0xea, 0xf4, 0xff),
    );

    // progress bar with a soft glow and a rounded fill
    let bar_w = (rect.width() * 0.40).clamp(260.0, 480.0);
    let bar = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + rect.height() * 0.72),
        Vec2::new(bar_w, 10.0),
    );
    painter.rect_filled(
        bar,
        5.0,
        Color32::from_rgba_unmultiplied(0x03, 0x0e, 0x1a, 190),
    );
    painter.rect_stroke(
        bar,
        5.0,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x3e, 0x5e, 0x79, 90)),
    );
    let progress = (time / (SPLASH_TOTAL - 0.25)).clamp(0.0, 1.0);
    if progress > 0.005 {
        let fill = Rect::from_min_size(bar.min, Vec2::new(bar.width() * progress, bar.height()));
        painter.rect_filled(
            fill.expand(3.0),
            8.0,
            Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 30),
        );
        painter.rect_filled(fill, 5.0, pal.link);
        // a small shine that runs along the filled part
        let shine_x = bar.left() + fill.width() * ((time * 0.45) % 1.0);
        painter.circle_filled(
            egui::pos2(shine_x, bar.center().y),
            3.0,
            Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 90),
        );
    }

    painter.text(
        egui::pos2(rect.center().x, rect.top() + rect.height() * 0.765),
        Align2::CENTER_CENTER,
        format!("Loading… {}%", (progress * 100.0).round() as u32),
        FontId::proportional(12.0),
        Color32::from_rgb(0x9f, 0xc2, 0xe0),
    );

    let hint = 0.45 + 0.25 * (time * 2.2).sin();
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 18.0),
        Align2::CENTER_CENTER,
        "Click or press any key to skip",
        FontId::proportional(10.5),
        Color32::from_rgba_unmultiplied(0x9f, 0xc2, 0xe0, (hint * 255.0) as u8),
    );
}

// ---------- main ----------
const LANGUAGE_FILE: &str = "gui-language.txt";
const SCALE_FILE: &str = "gui-scale.txt";
const LAYOUT_FILE: &str = "layout.json";

/// The folder this person's choices (language, size, panel layout) are kept
/// in. Not next to the program: that can't be written to once it is
/// installed in Program Files or /usr/bin.
fn settings_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("MEDIA_ENCODER_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("chimeracrafthd_test_{}", std::process::id())));
    }
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        var("APPDATA").map(|d| d.join("ChimeraCraftHD"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|d| d.join("Library/Application Support/ChimeraCraftHD"))
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| var("HOME").map(|d| d.join(".config")))
            .map(|d| d.join("chimeracrafthd"))
    }
}

/// Read a saved choice; older versions kept them next to the program.
fn load_setting(name: &str) -> Option<String> {
    let old = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(name)));
    let dir = settings_dir();
    // Choices made in the program this one grew out of carry over.
    let parent = dir
        .as_ref()
        .filter(|_| std::env::var_os("MEDIA_ENCODER_CONFIG_DIR").is_none() && !cfg!(test))
        .and_then(|d| d.parent())
        .map(|p| p.join(if cfg!(any(windows, target_os = "macos")) { "ChimeraCraft" } else { "chimeracraft" }).join(name));
    dir.map(|d| d.join(name))
        .into_iter()
        .chain(parent)
        .chain(old)
        .find_map(|p| std::fs::read_to_string(p).ok())
}

fn save_setting(name: &str, text: &str) {
    if let Some(dir) = settings_dir() {
        let _ = std::fs::create_dir_all(&dir);
        // Written beside and swapped in, so a crash can't leave half a file.
        let part = dir.join(format!("{name}.new"));
        if std::fs::write(&part, text).is_ok() {
            let _ = std::fs::rename(&part, dir.join(name));
        }
    }
}

/// The panel arrangement to start with: the saved one, or the standard one
/// (always the standard one for screenshots, unless MEDIA_ENCODER_LAYOUT
/// names a layout file to show).
fn initial_dock(screenshot_mode: bool) -> dock::Dock {
    let saved = match std::env::var("MEDIA_ENCODER_LAYOUT") {
        Ok(path) => std::fs::read_to_string(path).ok(),
        Err(_) if screenshot_mode || cfg!(test) => None,
        Err(_) => load_setting(LAYOUT_FILE),
    };
    saved.and_then(|s| dock::Dock::from_json(&s)).unwrap_or_default()
}

fn initial_gui_lang() -> String {
    if let Ok(v) = std::env::var("MEDIA_ENCODER_GUI_LANG") {
        if LANGUAGES_KNOWN.contains(&v.as_str()) {
            return v;
        }
    }
    if let Some(v) = load_setting(LANGUAGE_FILE) {
        let v = v.trim().to_string();
        if LANGUAGES_KNOWN.contains(&v.as_str()) {
            return v;
        }
    }
    "en".to_string()
}

// ---------- interface & text size (scalable GUI) ----------

/// One-step sizes offered for the interface & text size, from
/// comfortable-on-a-big-screen-small to large-and-easy-to-read.
const UI_SCALE_STEPS: &[f32] = &[0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.4, 1.5, 1.75, 2.0];

/// Quick-pick percentages shown as buttons.
const UI_SCALE_PRESETS: &[f32] = &[0.8, 1.0, 1.25, 1.5, 1.75];

fn clamp_ui_scale(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.75, 2.0)
    } else {
        1.0
    }
}


/// The starting size: an explicit `MEDIA_ENCODER_UI_SCALE` wins
/// (used for previews); a normal start reads the remembered choice
/// from `gui-scale.txt`; screenshot previews always start at the
/// standard 100% so the picture matches the reference size.
fn initial_ui_scale(screenshot_mode: bool) -> f32 {
    if let Ok(v) = std::env::var("MEDIA_ENCODER_UI_SCALE") {
        if let Ok(parsed) = v.trim().parse::<f32>() {
            return clamp_ui_scale(parsed);
        }
    }
    if screenshot_mode {
        return 1.0;
    }
    if let Some(v) = load_setting(SCALE_FILE) {
        if let Ok(parsed) = v.trim().parse::<f32>() {
            return clamp_ui_scale(parsed);
        }
    }
    1.0
}

fn save_ui_scale(scale: f32) {
    save_setting(SCALE_FILE, &format!("{:.3}", clamp_ui_scale(scale)));
}

/// The nearest offered size above `v` (or the largest when at the top).
fn next_ui_scale_up(v: f32) -> f32 {
    UI_SCALE_STEPS
        .iter()
        .copied()
        .find(|s| *s > v + 0.001)
        .unwrap_or(UI_SCALE_STEPS[UI_SCALE_STEPS.len() - 1])
}

/// The nearest offered size below `v` (or the smallest when at the bottom).
fn next_ui_scale_down(v: f32) -> f32 {
    UI_SCALE_STEPS
        .iter()
        .copied()
        .rev()
        .find(|s| *s < v - 0.001)
        .unwrap_or(UI_SCALE_STEPS[0])
}

impl App {
    /// Apply the chosen size to the whole window. egui's zoom factor
    /// multiplies the display's own pixels-per-point, so everything
    /// scales together — panels, buttons, spacing and, importantly,
    /// every font (the font atlas is rebuilt at the new size, so text
    /// stays crisp instead of being stretched).
    fn apply_ui_scale(&self, ctx: &egui::Context) {
        let scale = clamp_ui_scale(self.ui_scale);
        if (ctx.zoom_factor() - scale).abs() > 0.001 {
            // Standard zoom behaviour: the window keeps its physical
            // size and shows less (at 150%) or more (at 80%) of the
            // interface — widen the window for more room, panels
            // follow by their splitter fractions.
            ctx.set_zoom_factor(scale);
        }
    }

    /// Set a new size and remember it for the next visit (preview
    /// screenshots don't overwrite the remembered choice).
    fn set_ui_scale(&mut self, scale: f32) {
        self.ui_scale = clamp_ui_scale(scale);
        if self.screenshot_path.is_none()
            && std::env::var_os("MEDIA_ENCODER_UI_SCALE").is_none()
        {
            save_ui_scale(self.ui_scale);
        }
    }

    /// The size controls themselves: a slider, quick percentage
    /// buttons and smaller/larger/reset buttons. Used in the Window
    /// menu and in the menu-bar size button so both stay in sync.
    fn ui_scale_controls(&mut self, ui: &mut egui::Ui) {
        let percent = (clamp_ui_scale(self.ui_scale) * 100.0).round() as i32;
        ui.label(
            egui::RichText::new(format!("Interface & text size: {percent}%")).strong(),
        );
        ui.label("Text, buttons and panels grow together.");
        let before = self.ui_scale;
        let slider = egui::Slider::new(&mut self.ui_scale, 0.75..=2.0)
            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0));
        if ui.add(slider).changed() {
            // Live while dragging: apply on the next frame via
            // `apply_ui_scale`, and remember the resting value below.
            self.ui_scale = clamp_ui_scale(self.ui_scale);
            if (self.ui_scale - before).abs() > 0.001 {
                self.set_ui_scale(self.ui_scale);
            }
        }
        ui.horizontal(|ui| {
            let cur = clamp_ui_scale(self.ui_scale);
            if ui.button("A\u{2212} Smaller").clicked() {
                let v = next_ui_scale_down(cur);
                self.set_ui_scale(v);
            }
            if ui.button("A+ Larger").clicked() {
                let v = next_ui_scale_up(cur);
                self.set_ui_scale(v);
            }
            if ui.button("Reset 100%").clicked() {
                self.set_ui_scale(1.0);
            }
        });
        ui.horizontal(|ui| {
            for p in UI_SCALE_PRESETS {
                let label = format!("{:.0}%", p * 100.0);
                let selected = (clamp_ui_scale(self.ui_scale) - p).abs() < 0.006;
                if ui.selectable_label(selected, label).clicked() {
                    self.set_ui_scale(*p);
                }
            }
        });
        ui.label("Shortcut: Ctrl+= larger, Ctrl+- smaller, Ctrl+0 reset.");
    }

    /// Ctrl+= / Ctrl+- / Ctrl+0 keyboard zooming, like most apps.
    fn handle_ui_scale_keys(&mut self, ctx: &egui::Context) {
        let (ctrl, zoom_in, zoom_out, reset) = ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.mac_cmd;
            (
                ctrl,
                i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals),
                i.key_pressed(egui::Key::Minus),
                i.key_pressed(egui::Key::Num0),
            )
        });
        if !ctrl {
            return;
        }
        let cur = clamp_ui_scale(self.ui_scale);
        if zoom_in {
            let v = next_ui_scale_up(cur);
            self.set_ui_scale(v);
        } else if zoom_out {
            let v = next_ui_scale_down(cur);
            self.set_ui_scale(v);
        } else if reset {
            self.set_ui_scale(1.0);
        }
    }
}

fn load_system_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut names: Vec<String> = Vec::new();
    let files = [
        "segoeui.ttf", "arial.ttf", "calibri.ttf", "msyh.ttc", "msgothic.ttc",
        "malgun.ttf", "simsun.ttc", "mingliu.ttc", "Leelawadee.ttf", "mangal.ttf",
        "vrinda.ttf", "MV Boli.ttf", "arialbd.ttf", "msyhbd.ttc",
    ];
    for (i, f) in files.iter().enumerate() {
        let path = Path::new(r"C:\Windows\Fonts").join(f);
        if let Ok(bytes) = std::fs::read(path) {
            let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
            let name = format!("sysfont{i}");
            fonts.font_data.insert(name.clone(), egui::FontData::from_static(leaked));
            names.push(name);
        }
    }
    if !names.is_empty() {
        let fam = fonts.families.entry(egui::FontFamily::Proportional).or_default();
        for n in names {
            if !fam.contains(&n) {
                fam.push(n);
            }
        }
        ctx.set_fonts(fonts);
    }
}

fn main() -> eframe::Result<()> {
    // Started normally, this program opens its window as a second copy of
    // itself and finishes; only that copy gets past this line.
    let args = Args::parse_from(launch::window_arguments());
    let screenshot_mode = args.screenshot.is_some();

    let mut native_options = eframe::NativeOptions::default();
    // Follow the operating system's light/dark setting for the whole
    // window (eframe applies it automatically once this is on).
    native_options.follow_system_theme = true;
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ChimeraCraftHD")
        // Linux: the Wayland app id / X11 WM_CLASS must equal the desktop
        // entry name (chimeracrafthd.desktop, StartupWMClass=chimeracrafthd),
        // or the dock and taskbar can't match the window to its icon and
        // show a generic one instead.
        .with_app_id("chimeracrafthd")
        // Standard OS title bar (system colours and buttons), matching the
        // OS light/dark theme just like any other Windows window.
        .with_decorations(true)
        // Solid window: every fill is fully opaque (see UI_ALPHA), so
        // nothing from behind the window shows through (the retry
        // picture showed the old see-through panels ghosting).
        .with_transparent(false)
        // The person asked for the interface windows to be resizable:
        // the main window resizes from its edges (the panels inside it
        // follow, and can also be resized by their draggable dividers).
        .with_resizable(true)
        .with_inner_size([1510.0, 799.0])
        .with_min_inner_size([640.0, 420.0]);
    // Dev-only: MEDIA_ENCODER_WINDOW=900x600 starts at that size.
    if let Some((w, h)) = std::env::var("MEDIA_ENCODER_WINDOW")
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
    {
        viewport = viewport.with_inner_size([w, h]);
    }
    // The attached picture is also the window's icon (title bar and
    // taskbar button), so the program is recognisable at a glance.
    // Scaled to 256x256 first: the full-size picture made Windows
    // show a blank icon.
    if let Some((rgba, width, height)) = window_icon_pixels() {
        viewport = viewport.with_icon(egui::IconData { rgba, width, height });
    }
    if screenshot_mode {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    if args.bench.is_some() {
        viewport = viewport.with_active(false);
    }
    native_options.viewport = viewport;
    #[cfg(target_os = "macos")]
    if screenshot_mode {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        native_options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_activate_ignoring_other_apps(false);
        }));
    }

    let mut app = App::new(args.screenshot.clone(), args.test_browse, args.test_settings, args.test_presets, args.test_atmos, args.test_disc, args.test_splitter, args.test_demux, args.test_about, args.test_bd, args.test_ffmpeg_install);
    #[cfg(target_os = "windows")]
    if !screenshot_mode && args.bench.is_none() {
        win_icon::refresh_after_update();
    }
    if let Some(view) = &args.hd {
        app.show_hd(view, &args.hd_files);
    }
    if let Some(secs) = args.bench {
        app.bench = Some(bench::Bench::new(secs));
        app.splash_done = true;
    }
    if args.test_preview {
        let source = std::env::var("MEDIA_ENCODER_PREVIEW_SOURCE")
            .unwrap_or_else(|_| r"D:\Videos\Episode 1.mp4".to_string());
        app.add_job(source, "H.264 (Legacy)".into(), "Match Source - High bitrate".into());
        app.preview.window_open = std::env::var("MEDIA_ENCODER_PREVIEW_WINDOW").map(|v| v == "1").unwrap_or(false);
        app.start_queue();
    }
    eframe::run_native(
        "ChimeraCraftHD",
        native_options,
        Box::new(move |cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.spacing.item_spacing = Vec2::new(4.0, 2.0);
            style.spacing.button_padding = Vec2::new(6.0, 2.0);
            // Selection (drop-down) boxes keep a generous minimum width
            // so their arrow sits at the right-hand side of the box,
            // clear of the selected words instead of right against (or
            // over) them. Individual combos may set a wider width.
            style.spacing.combo_width = 220.0;
            cc.egui_ctx.set_style(style);
            // Our own size shortcuts (Window menu) handle Ctrl+=/-/0
            // and remember the choice; turn egui's built-in ones off
            // so the two don't fight over the zoom factor.
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            load_system_fonts(&cc.egui_ctx);
            start_frame_ticker(cc.egui_ctx.clone());
            // No forced theme here: eframe has already applied the OS
            // light/dark theme, and the panels follow it via the palette.
            Box::new(app)
        }),
    )
}

impl eframe::App for App {
    /// Closing the program also stops any conversion it is running.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        stop_running_ffmpeg();
        if let Some(hd) = &mut self.hd {
            hd.shut();
        }
    }

    /// Solid window: every panel, menu bar, toolbar and dialog paints
    /// its own fully opaque fill (see UI_ALPHA); the clear colour only
    /// shows in the thin gaps between panels, kept near-black like the
    /// original window's panel gaps.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        // Gaps between panels take the palette's background colour
        // (deep blue in the dark look, pale blue in the light look).
        let c = visuals.panel_fill;
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let Some(mut bench) = self.bench.take() else {
            self.draw_frame(ctx);
            return;
        };
        let force = self.current.is_none();
        let t = bench.frame_start(ctx, frame, force);
        self.draw_frame(ctx);
        bench.frame_end(t);
        self.bench = Some(bench);
    }
}

impl App {
    /// Draw one frame of the whole program.
    fn draw_frame(&mut self, ctx: &egui::Context) {
        // Keep the program picture on the title bar, taskbar and Alt+Tab
        // (see win_icon): checked on the first frames, then every 10th
        // (the app repaints at least twice a second, so every ~5 s idle).
        #[cfg(target_os = "windows")]
        win_icon::tick();
        let pal = active_palette(ctx);
        // Whole screen in TARDIS blue, dialogs and popups included.
        ctx.set_visuals(tardis_visuals(&pal));
        // Scalable GUI: apply the chosen interface & text size (the
        // zoom factor scales panels, controls, spacing and fonts
        // together) and watch for its keyboard shortcuts.
        self.apply_ui_scale(ctx);
        self.handle_ui_scale_keys(ctx);
        // Re-check the Windows light/dark setting twice a second while
        // idle, so flipping it recolours the app straight away (the
        // palette is cached for 500ms; see windows_apps_use_light_theme).
        if self.screenshot_path.is_none() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        // ---- screenshot mode ----
        if self.screenshot_path.is_some() {
            self.frame_count += 1;
            let images: Vec<Arc<egui::ColorImage>> = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| {
                        if let egui::Event::Screenshot { image, .. } = e {
                            Some(image.clone())
                        } else {
                            None
                        }
                    })
                    .collect()
            });
            for img in &images {
                if let Some(path) = &self.screenshot_path {
                    if save_color_image(img, path) {
                        stop_running_ffmpeg();
                        std::process::exit(0);
                    }
                }
            }
            if self.frame_count >= 120 && !self.shot_requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
                self.shot_requested = true;
            }
            ctx.request_repaint();
        }

        // Real time since the last frame. (egui's predicted_dt is always
        // 1/60 s, which made the Elapsed clock and the splash run at the
        // wrong speed whenever frames were faster or slower than that.)
        let now = std::time::Instant::now();
        let dt = self
            .last_frame
            .replace(now)
            .map(|t| (now - t).as_secs_f32())
            .unwrap_or(0.0);

        // ---- start-up splash: the cat turns into the dog ----
        if !self.splash_done {
            self.splash_time += dt.min(0.1);
            let skipped = ctx.input(|i| {
                i.pointer.any_click()
                    || i.events
                        .iter()
                        .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
            });
            // The splash shows the picture the person attached for it.
            if self.splash_texture.is_none() {
                if let Some((rgba, w, h)) = splash_logo_pixels() {
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [w as usize, h as usize],
                        &rgba,
                    );
                    self.splash_texture = Some(ctx.load_texture(
                        "splash-picture",
                        img,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(pal.bg))
                .show(ctx, |ui| {
                    draw_splash(ui, &pal, self.splash_time, self.splash_texture.as_ref())
                });
            if skipped || self.splash_time >= SPLASH_TOTAL {
                self.splash_done = true;
            }
            // Keep drawing while the animation plays (the window may not
            // have focus), then the normal screen appears next frame.
            ctx.request_repaint();
            return;
        }

        self.tick_hd(ctx, &pal);
        self.tick_encoding(dt);
        self.tick_file_search();
        self.tick_splitter();
        self.tick_browse();
        self.tick_mux_probes();
        self.update_preview(ctx);
        if let Some(rx) = &self.gpu_rx {
            match rx.try_recv() {
                Ok(info) => {
                    self.gpu_info = info;
                    self.gpu_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.gpu_rx = None,
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            }
        }
        // ffmpeg reports its position about twice a second; gliding
        // between reports keeps the bar moving instead of stepping.
        if self.bar_shown > self.progress {
            self.bar_shown = self.progress; // a new job: start again
        } else {
            self.bar_shown += (self.progress - self.bar_shown) * (1.0 - (-dt * 4.0).exp());
        }
        // Keep repainting while an encode runs, even if the
        // Encoding panel is closed/hidden: progress messages are
        // drained in tick_encoding above, but with no frame being
        // drawn they would sit unseen and the bar (and the queue
        // status) would look frozen until something else repainted.
        let busy = self.search_searching
            || self.sp_running
            || self.browse_loading
            || self.sp_probe_pending > 0
            || (self.current.is_some() && !self.paused);
        // Minimised: nothing to see, just keep the work moving along.
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        BUSY.store(busy && !minimized, Ordering::Relaxed);
        if busy {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        // Ctrl+F opens the file search (unless a text box is being typed in)
        let editing_text = ctx.memory(|m| m.focused().is_some());
        let on_media_tab = !self.hd_showing;
        if on_media_tab
            && !editing_text
            && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F))
        {
            self.open_file_search();
        }

        // ---- dropped files ----
        let dropped: Vec<PathBuf> = ctx
            .input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        // (On the HD Audio tab, that tab takes them.)
        for path in dropped.into_iter().filter(|_| on_media_tab) {
            // With the Muxer open, dropped files become its inputs (as in
            // tsMuxeR); otherwise they go into the encoding queue.
            if self.splitter_open && self.mx.tab == 0 {
                self.add_mux_input(path.to_string_lossy().to_string());
                self.mx_after_inputs_changed();
            } else {
                self.add_job_from_path(&path);
            }
        }

        // ---- delete key removes selected queue row ----
        if on_media_tab && ctx.input(|i| i.key_pressed(egui::Key::Delete)) && self.settings_job.is_none() {
            self.remove_selected_job();
        }


        // ============ menu bar (follows the OS theme, entries well spaced) ============
        egui::TopBottomPanel::top("menubar")
            .exact_height(28.0)
            .frame(
                egui::Frame::none()
                    .fill(pal.title_bg)
                    .inner_margin(egui::Margin::symmetric(6.0, 3.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 2.0);
                    ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);
                    {
                        let v = ui.visuals_mut();
                        v.button_frame = false;
                        v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
                        v.widgets.inactive.bg_stroke = Stroke::NONE;
                        v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.menubar_text);
                        v.widgets.hovered.bg_fill = pal.title_button_hover;
                        v.widgets.hovered.bg_stroke = Stroke::NONE;
                        v.widgets.active.bg_fill = pal.title_button_active;
                        v.widgets.active.bg_stroke = Stroke::NONE;
                        v.widgets.open.bg_fill = pal.title_button_hover;
                        v.widgets.open.bg_stroke = Stroke::NONE;
                    }
                    let menu_text = |s: &str| egui::RichText::new(s).size(12.5).color(pal.menubar_text);
                    ui.menu_button(menu_text(self.t("File")), |ui| {
                        if ui.button(self.t("Add Source...")).clicked() {
                            self.dlg_source.clear();
                            self.dlg_output.clear();
                            self.dlg_error.clear();
                            self.dlg_format = "H.264 (Legacy)".into();
                            self.add_source_open = true;
                            ui.close_menu();
                        }
                        if ui.button("Browse for Files to Encode...").clicked() {
                            self.open_browse(0);
                            ui.close_menu();
                        }
                        if ui.button("Search for Files to Encode...").clicked() {
                            self.open_file_search();
                            ui.close_menu();
                        }
                        if ui.button("Add Watch Folder...").clicked() {
                            self.wf_path.clear();
                            self.wf_output.clear();
                            self.wf_error.clear();
                            self.add_folder_open = true;
                            ui.close_menu();
                        }
                        if ui.button("Path Mapping...").clicked() {
                            self.dock.open(dock::Panel::PathMap);
                            ui.close_menu();
                        }
                        if ui.button("Muxer (mux, split, join, demux)...").clicked() {
                            self.open_splitter();
                            ui.close_menu();
                        }
                        if ui.button("Disc / Authoring Export Settings...").clicked() {
                            let idx = self
                                .selected_job
                                .or_else(|| if self.jobs.is_empty() { None } else { Some(0) });
                            if let Some(idx) = idx {
                                self.open_settings_for(idx);
                            }
                            ui.close_menu();
                        }
                        if ui.button("Blu-ray Authoring...").clicked() {
                            self.bd.open = true;
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(self.t("Start Queue")).clicked() {
                            self.start_queue();
                            ui.close_menu();
                        }
                        if ui.button(self.t("Pause Encoding")).clicked() {
                            self.toggle_pause();
                            ui.close_menu();
                        }
                        if ui.button(self.t("Stop Encoding")).clicked() {
                            self.stop_encoding();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(self.t("Exit")).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                    ui.menu_button(menu_text(self.t("Edit")), |ui| {
                        if ui.button(self.t("Remove from Queue")).clicked() {
                            self.remove_selected_job();
                            ui.close_menu();
                        }
                        if ui.button("Duplicate Selected").clicked() {
                            self.duplicate_selected_job();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(self.selected_job.is_some(), egui::Button::new("Open Selected in HD Audio"))
                            .on_hover_text("Use this file's sound as input for DTS-HD or Dolby Atmos")
                            .clicked()
                        {
                            self.send_selected_to_hd();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(self.t("Clear Queue")).clicked() {
                            self.stop_encoding();
                            self.jobs.clear();
                            self.selected_job = None;
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(menu_text(self.t("Preset")), |ui| {
                        if ui.button(self.t("Preset")).clicked() {
                            if let Some(p) = self.selected_preset {
                                self.apply_preset_to_selected_job(p);
                            }
                            ui.close_menu();
                        }
                        if ui.button("Add Custom Preset").clicked() {
                            self.add_custom_preset();
                            ui.close_menu();
                        }
                        if ui.button("Remove Preset").clicked() {
                            self.remove_selected_preset();
                            ui.close_menu();
                        }
                    });
                    ui.menu_button(menu_text(self.t("Window")), |ui| {
                        for (panel, name) in [
                            (dock::Panel::Queue, self.t("Queue")),
                            (dock::Panel::Encoding, self.t("Encoding")),
                            (dock::Panel::Presets, self.t("Preset Browser")),
                            (dock::Panel::Watch, self.t("Watch Folders")),
                            (dock::Panel::PathMap, self.t("Path Mapping")),
                        ] {
                            let mut open = self.dock.is_open(panel);
                            if ui.checkbox(&mut open, name).changed() {
                                self.dock.set_open(panel, open);
                            }
                        }
                        if ui
                            .button("Reset Layout")
                            .on_hover_text("Put every panel back where it started. To rearrange them, drag a panel by its tab.")
                            .clicked()
                        {
                            self.dock.reset();
                            ui.close_menu();
                        }
                        ui.separator();
                        // Scalable GUI: the whole interface and its
                        // text grow/shrink together; the choice is
                        // remembered for the next visit.
                        self.ui_scale_controls(ui);
                    });
                    ui.menu_button(menu_text(self.t("Help")), |ui| {
                        if ui.button("Install FFmpeg...").clicked() {
                            self.ffmpeg_install_open = true;
                            self.ffmpeg_install_status.clear();
                            ui.close_menu();
                        }
                        if ui.button("FFmpeg download page (ffmpeg.org)").clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(FFMPEG_DOWNLOAD_PAGE));
                            ui.close_menu();
                        }
                        ui.separator();
                        // The same searchable language list also sits
                        // in the menu-bar picker at the right.
                        ui.menu_button(self.t("Interface language"), |ui| {
                            self.language_picker(ui);
                        });
                        if ui.button(self.t("About ChimeraCraftHD...")).clicked() {
                            self.about_open = true;
                            ui.close_menu();
                        }
                    });
                    // Language picker at the right of the menu bar,
                    // labelled with the current language as in the
                    // person's attached picture ("English (en)").
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let code = if self.gui_lang.is_empty() { "en" } else { self.gui_lang.as_str() };
                        let (english, _native) = i18n::language_name(code);
                        // Just the code when the window is narrow.
                        let label = if ui.available_width() > 250.0 {
                            format!("{} ({}) \u{25bc}", english, code)
                        } else {
                            format!("{code} \u{25bc}")
                        };
                        ui.menu_button(
                            egui::RichText::new(label).size(12.5).color(pal.menubar_text),
                            |ui| {
                                self.language_picker(ui);
                            },
                        );
                        // Interface & text size at a glance (same
                        // controls as the Window menu), so the size
                        // can be changed without hunting through menus.
                        let scale_label = format!(
                            "{}% \u{25bc}",
                            (clamp_ui_scale(self.ui_scale) * 100.0).round() as i32
                        );
                        ui.menu_button(
                            egui::RichText::new(scale_label).size(12.5).color(pal.menubar_text),
                            |ui| {
                                self.ui_scale_controls(ui);
                            },
                        );
                    });
                });
            });

        // ============ main central area ============
        self.show_tabs(ctx, &pal);
        if self.hd_showing {
            self.show_hd_tab(ctx);
        } else {
            self.show_workspace(ctx, pal);
        }
        self.show_preview_window(ctx, pal);

        // ============ dialogs ============
        self.show_add_source_dialog(ctx);
        self.show_file_search_dialog(ctx);
        self.show_settings_dialog(ctx);
        self.show_add_folder_dialog(ctx);
        self.show_about_dialog(ctx);
        self.show_ffmpeg_install_dialog(ctx);
        self.show_browse_dialog(ctx);
        self.show_splitter_dialog(ctx);
        let legacy = self
            .selected_job
            .and_then(|i| self.jobs.get(i))
            .map(|j| bd::config::LegacyEncodeSettings {
                format: j.format.clone(),
                preset: j.preset.clone(),
                output: j.output.clone(),
                width: j.width,
                height: j.height,
                fps: j.fps.clone(),
                bitrate_kbps: j.bitrate_kbps,
                quality: j.quality.clone(),
                audio_codec: j.audio_codec.clone(),
                audio_channels: j.audio_channels.clone(),
                audio_bitrate_kbps: j.audio_bitrate_kbps,
                audio_sample_rate: j.audio_sample_rate,
                authoring_export: j.authoring_export.clone(),
                source: j.source.clone(),
            });
        self.show_hd_quit(ctx);
        self.show_hd_quit(ctx);
        if bd::ui::show(ctx, &mut self.bd, legacy.as_ref()) {
            ctx.request_repaint();
        }
    }
}

impl App {
    fn show_add_source_dialog(&mut self, ctx: &egui::Context) {
        let pal = active_palette(ctx);
        if !self.add_source_open {
            return;
        }
        let mut open = self.add_source_open;
        let mut add_clicked = false;
        let mut sample_clicked = false;
        let mut search_clicked = false;
        let mut browse_clicked = false;
        egui::Window::new("Add Source")
            .open(&mut open)
            .resizable(true)
            .default_size(Vec2::new(440.0, 280.0))
            .min_width(340.0)
            .min_height(200.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.label(egui::RichText::new("Source file (click Browse to open a folder and click a file, drag a file onto the window, or type the path):").size(12.0));
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.dlg_source)
                            .desired_width(300.0)
                            .hint_text(r"C:\Videos\clip.mp4"),
                    );
                    if ui.button("Browse...").clicked() {
                        browse_clicked = true;
                    }
                    let _ = resp;
                });
                ui.label(
                    egui::RichText::new("Tip: Browse opens a folder window — double-click folders to go into them, then click a file.")
                        .size(10.5)
                        .color(pal.muted),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Preset format:");
                    egui::ComboBox::from_id_source("add_fmt")
                        .selected_text(self.dlg_format.clone())
                        .width(250.0)
                        .show_ui(ui, |ui| {
                            for f in FORMATS {
                                ui.selectable_value(&mut self.dlg_format, f.to_string(), f);
                            }
                        });
                });
                if !self.dlg_source.trim().is_empty() {
                    self.dlg_output = make_output(self.dlg_source.trim(), &self.dlg_format.clone());
                }
                ui.horizontal(|ui| {
                    ui.label("Output file:");
                    ui.add(egui::TextEdit::singleline(&mut self.dlg_output).desired_width(300.0));
                });
                if !self.dlg_error.is_empty() {
                    ui.label(egui::RichText::new(&self.dlg_error).color(if pal.dark { Color32::from_rgb(0xe0, 0x77, 0x66) } else { Color32::from_rgb(0xa6, 0x2a, 0x2a) }).size(11.5));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Add").clicked() {
                        add_clicked = true;
                    }
                    if ui.button("Add Sample Source").clicked() {
                        sample_clicked = true;
                    }
                    if ui.button("Search for Files...").clicked() {
                        search_clicked = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.add_source_open = false;
                    }
                });
                });
            });
        self.add_source_open = open;
        if browse_clicked {
            self.open_browse(1);
        } else if search_clicked {
            self.add_source_open = false;
            self.open_file_search();
        } else if sample_clicked {
            self.add_job(
                r"D:\Videos\Episode 1.mp4".into(),
                self.dlg_format.clone(),
                "Custom".into(),
            );
            self.add_source_open = false;
        } else if add_clicked {
            let src = self.dlg_source.trim().to_string();
            if src.is_empty() {
                self.dlg_error = "Please click Browse to open a folder and pick a file, type a file path, or drag a file onto the window.".into();
            } else {
                let format = self.dlg_format.clone();
                let output_override = self.dlg_output.trim().to_string();
                self.add_job(src.clone(), format.clone(), "Custom".into());
                if !output_override.is_empty() {
                    if let Some(last) = self.jobs.last_mut() {
                        last.output = output_override;
                    }
                }
                self.add_source_open = false;
            }
        }
    }

    fn show_file_search_dialog(&mut self, ctx: &egui::Context) {
        let pal = active_palette(ctx);
        if !self.search_open {
            return;
        }
        let mut open = self.search_open;
        let mut start_search = false;
        let mut stop_search = false;
        let mut add_clicked = false;
        let mut select_all = false;
        let mut clear_selection = false;
        let mut quick_folder: Option<String> = None;
        let mut close_clicked = false;
        let mut browse_clicked = false;
        egui::Window::new("Search for Files to Encode")
            .open(&mut open)
            .default_size(Vec2::new(690.0, 510.0))
            .min_width(480.0)
            .min_height(320.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(
                    "Find audio and video files on this computer, tick the ones you want, then add them to the queue.",
                )
                .size(12.0));
                ui.add_space(4.0);

                // folder row
                ui.horizontal(|ui| {
                    ui.label("Look in:");
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.search_folder)
                            .desired_width(380.0)
                            .hint_text(r"C:\Users\You\Videos"),
                    );
                    if resp.has_focus()
                        && ui.ctx().input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        start_search = true;
                    }
                    if ui.button("Up a folder").clicked() {
                        let cur = self.search_folder.trim().to_string();
                        if let Some(parent) = Path::new(&cur).parent() {
                            if !parent.as_os_str().is_empty() {
                                self.search_folder = parent.to_string_lossy().to_string();
                            }
                        }
                    }
                    if ui.button("Browse...").clicked() {
                        browse_clicked = true;
                    }
                    if ui.button("Search").clicked() {
                        start_search = true;
                    }
                });

                // quick folders
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Quick folders:").size(11.0).color(pal.muted));
                    for name in ["Videos", "Documents", "Downloads", "Desktop", "Home"] {
                        let label = if name == "Home" { "Home" } else { name };
                        if ui.button(label).clicked() {
                            quick_folder = Some(if name == "Home" {
                                home_dir().to_string_lossy().to_string()
                            } else {
                                special_folder(name).to_string_lossy().to_string()
                            });
                        }
                    }
                });

                // name filter
                ui.horizontal(|ui| {
                    ui.label("Name contains (optional):");
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.search_text)
                            .desired_width(300.0)
                            .hint_text("e.g. episode"),
                    );
                    if resp.has_focus()
                        && ui.ctx().input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        start_search = true;
                    }
                });

                // options
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_source("search_kind")
                        .selected_text(SEARCH_KINDS[self.search_kind])
                        .width(190.0)
                        .show_ui(ui, |ui| {
                            for (i, label) in SEARCH_KINDS.iter().enumerate() {
                                ui.selectable_value(&mut self.search_kind, i, *label);
                            }
                        });
                    ui.checkbox(&mut self.search_recursive, "Include subfolders");
                    ui.checkbox(&mut self.search_hide_queued, "Hide files already in queue");
                });

                // status line
                if self.search_searching {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!(
                            "Searching... found {} files so far.",
                            self.search_results.len()
                        ))
                        .size(11.5)
                        .color(pal.text));
                        if ui.button("Stop").clicked() {
                            stop_search = true;
                        }
                    });
                } else if !self.search_error.is_empty() {
                    ui.label(
                        egui::RichText::new(&self.search_error)
                            .color(if pal.dark { Color32::from_rgb(0xe0, 0x77, 0x66) } else { Color32::from_rgb(0xa6, 0x2a, 0x2a) })
                            .size(11.5),
                    );
                } else if self.search_has_searched {
                    ui.label(
                        egui::RichText::new(format!(
                            "Found {} files.{}",
                            self.search_results.len(),
                            if self.search_truncated {
                                " Showing the first 5000 matches - narrow the folder or name to see the rest."
                            } else {
                                ""
                            }
                        ))
                        .size(11.5)
                        .color(pal.muted),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("Pick a folder above (or type a name), then click Search.")
                            .size(11.5)
                            .color(pal.muted),
                    );
                }

                // selection toolbar
                let selected_count = self.search_selected_count();
                ui.horizontal(|ui| {
                    if ui.button("Select All Shown").clicked() {
                        select_all = true;
                    }
                    if ui.button("Clear Selection").clicked() {
                        clear_selection = true;
                    }
                    ui.label(
                        egui::RichText::new(format!("{} selected", selected_count))
                            .size(11.5)
                            .color(pal.text),
                    );
                });

                // results
                let visible_files: Vec<FoundFile> = self
                    .search_visible_indices()
                    .iter()
                    .filter_map(|i| self.search_results.get(*i).cloned())
                    .collect();
                let selected_snapshot = self.search_selected.clone();
                let searching_snapshot = self.search_searching;
                let searched_snapshot = self.search_has_searched;
                let mut toggles: Vec<String> = Vec::new();
                let results_width = ui.available_width();
                egui::ScrollArea::vertical()
                    .id_source("search_results_scroll")
                    .max_height(215.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if visible_files.is_empty() {
                            ui.add_space(14.0);
                            let msg = if searching_snapshot {
                                "Searching this folder..."
                            } else if searched_snapshot {
                                "No matching files found there. Try a different folder, a shorter name, or a different kind of file."
                            } else {
                                "Nothing searched yet. Click Search above to list the media files in that folder."
                            };
                            ui.label(egui::RichText::new(msg).size(11.5).color(pal.muted));
                        }
                        for (n, f) in visible_files.iter().enumerate() {
                            let key = f.path.to_string_lossy().to_string();
                            let is_selected = selected_snapshot.contains(&key);
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(results_width, 36.0), Sense::click());
                            let painter = ui.painter().clone();
                            if is_selected {
                                painter.rect_filled(rect, 0.0, pal.selected_bg);
                            }
                            painter.line_segment(
                                [
                                    egui::pos2(rect.min.x, rect.max.y - 0.5),
                                    egui::pos2(rect.max.x, rect.max.y - 0.5),
                                ],
                                Stroke::new(1.0, pal.faint_line),
                            );
                            // checkbox
                            let check_rect = Rect::from_min_size(
                                egui::pos2(rect.min.x + 3.0, rect.center().y - 8.0),
                                Vec2::new(16.0, 16.0),
                            );
                            painter.rect_filled(
                                check_rect,
                                2.0,
                                if is_selected {
                                    pal.green
                                } else {
                                    if pal.dark { translucent(darkened_blue(Color32::from_rgb(0x00, 0x1a, 0x34))) } else { translucent(Color32::from_rgb(0xff, 0xff, 0xff)) }
                                },
                            );
                            painter.rect_stroke(check_rect, 2.0, Stroke::new(1.0, pal.muted));
                            if is_selected {
                                let cy = check_rect.center().y;
                                painter.line_segment(
                                    [
                                        egui::pos2(check_rect.min.x + 3.0, cy + 0.5),
                                        egui::pos2(check_rect.center().x, cy + 3.5),
                                    ],
                                    Stroke::new(1.6, Color32::WHITE),
                                );
                                painter.line_segment(
                                    [
                                        egui::pos2(check_rect.center().x, cy + 3.5),
                                        egui::pos2(check_rect.max.x - 3.0, cy - 4.5),
                                    ],
                                    Stroke::new(1.6, Color32::WHITE),
                                );
                            }
                            // size / date on the right
                            let meta = if f.modified.is_empty() {
                                fmt_size(f.size)
                            } else {
                                format!("{}   {}", fmt_size(f.size), f.modified)
                            };
                            painter.text(
                                egui::pos2(rect.max.x - 6.0, rect.min.y + 10.0),
                                Align2::RIGHT_CENTER,
                                &meta,
                                FontId::proportional(10.0),
                                pal.muted,
                            );
                            // name + folder
                            paint_text(
                                &painter,
                                egui::pos2(rect.min.x + 26.0, rect.min.y + 10.0),
                                &f.name,
                                11.5,
                                pal.text,
                            );
                            paint_text(
                                &painter,
                                egui::pos2(rect.min.x + 26.0, rect.min.y + 26.0),
                                &f.folder,
                                10.0,
                                pal.muted,
                            );
                            let check_resp = ui.interact(
                                check_rect,
                                ui.id().with(("search_check", n)),
                                Sense::click(),
                            );
                            if check_resp.clicked() {
                                toggles.push(key.clone());
                            } else if resp.clicked() {
                                toggles.push(key.clone());
                            }
                        }
                    });
                for key in toggles {
                    if self.search_selected.contains(&key) {
                        self.search_selected.remove(&key);
                    } else {
                        self.search_selected.insert(key);
                    }
                }

                ui.add_space(6.0);
                // format + actions
                ui.horizontal(|ui| {
                    ui.label("Add as:");
                    let cur = self.search_format.clone();
                    egui::ComboBox::from_id_source("search_fmt")
                        .selected_text(cur)
                        .width(250.0)
                        .show_ui(ui, |ui| {
                            for fmt in FORMATS {
                                ui.selectable_value(&mut self.search_format, fmt.to_string(), fmt);
                            }
                        });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let can_add = selected_count > 0 && !self.search_searching;
                    let btn = egui::Button::new(
                        egui::RichText::new(format!("Add Selected to Queue ({})", selected_count))
                            .size(12.0)
                            .color(if can_add { pal.text } else { pal.muted }),
                    )
                    .fill(if can_add {
                        pal.green
                    } else {
                        pal.button_bg
                    })
                    .stroke(Stroke::new(1.0, pal.border));
                    if ui.add_enabled(can_add, btn).clicked() {
                        add_clicked = true;
                    }
                    if ui.button("Close").clicked() {
                        close_clicked = true;
                    }
                });
                ui.label(
                    egui::RichText::new("Tip: tick a file, or click its row, then Add Selected to Queue. Files already in the queue are skipped.")
                        .size(10.5)
                        .color(pal.muted),
                );
            });
        self.search_open = open && !close_clicked;
        if !self.search_open {
            self.stop_file_search();
        }
        if let Some(folder) = quick_folder {
            self.search_folder = folder;
            start_search = true;
        }
        if select_all {
            for i in self.search_visible_indices() {
                if let Some(f) = self.search_results.get(i) {
                    self.search_selected
                        .insert(f.path.to_string_lossy().to_string());
                }
            }
        }
        if clear_selection {
            self.search_selected.clear();
        }
        if stop_search {
            self.stop_file_search();
        }
        if browse_clicked {
            self.open_browse(3);
        }
        if start_search {
            self.start_file_search();
        }
        if add_clicked {
            self.add_selected_search_results();
        }
    }

    fn show_browse_dialog(&mut self, ctx: &egui::Context) {
        let pal = active_palette(ctx);
        if !self.browse_open {
            return;
        }
        let mut open = self.browse_open;
        let current_before = self.browse_current.clone();
        let kind_before = self.browse_kind;
        // The name filter is applied here, to the already-scanned
        // listing, so typing in the filter box never touches the disk.
        let name_q = self.browse_filter.trim().to_lowercase();
        let mut folders_snapshot = self.browse_folders.clone();
        let mut files_snapshot = self.browse_files.clone();
        if !name_q.is_empty() {
            folders_snapshot.retain(|p| {
                p.file_name()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_else(|| p.to_string_lossy().to_lowercase())
                    .contains(&name_q)
            });
            files_snapshot.retain(|f| f.name.to_lowercase().contains(&name_q));
        }
        let loading_snapshot = self.browse_loading;
        let truncated_snapshot = self.browse_truncated;
        let drives_snapshot = self.browse_drives.clone();
        let quick_snapshot = self.browse_quick.clone();
        let selected_snapshot = self.browse_selected.clone();
        let selected_folder_snapshot = self.browse_selected_folder.clone();
        let error_snapshot = self.browse_error.clone();
        let back_enabled = !self.browse_back.is_empty();
        let fwd_enabled = !self.browse_forward.is_empty();
        let can_up = !self.browse_current.trim().is_empty();
        let mode = self.browse_mode;
        let heading = match mode {
            1 => "Open a folder, then click a file to use as the source.",
            2 => "Open the folder you want to watch, then choose it.",
            3 => "Open the folder you want to search, then choose it.",
            4 => "Open a folder, then click the files to add to the Muxer.",
            5 => "Open the folder the Muxer should write to, then choose it.",
            6 => "Open a folder, then click the file to join onto the end of the first input.",
            7 => "Open the folder that contains BDMV (and CERTIFICATE), then choose it.",
            _ => "Open a folder by double-clicking it, then click files to tick them.",
        };
        let primary_label = match mode {
            1 => format!("Open Selected File ({})", selected_snapshot.len()),
            2 | 5 | 7 => "Choose This Folder".to_string(),
            3 => "Search in This Folder".to_string(),
            4 => format!("Add to Muxer ({})", selected_snapshot.len()),
            6 => format!("Join ({})", selected_snapshot.len()),
            _ => format!("Add Selected to Queue ({})", selected_snapshot.len()),
        };
        let can_confirm = match mode {
            2 | 3 | 5 | 7 => !current_before.trim().is_empty(),
            _ => !selected_snapshot.is_empty(),
        };

        let mut nav_target: Option<String> = None;
        let mut back_click = false;
        let mut fwd_click = false;
        let mut up_click = false;
        let mut address_go = false;
        let mut confirm_click = false;
        let mut cancel_click = false;
        let mut toggle_file: Option<String> = None;
        let mut select_folder: Option<String> = None;
        let mut double_folder: Option<String> = None;
        let mut double_file: Option<String> = None;

        egui::Window::new("Open")
            .open(&mut open)
            .default_size(Vec2::new(750.0, 540.0))
            .min_width(520.0)
            .min_height(360.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(heading).size(12.0));
                ui.add_space(4.0);

                // back / forward / up + address bar
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(back_enabled, egui::Button::new("< Back"))
                        .clicked()
                    {
                        back_click = true;
                    }
                    if ui
                        .add_enabled(fwd_enabled, egui::Button::new("Forward >"))
                        .clicked()
                    {
                        fwd_click = true;
                    }
                    if ui
                        .add_enabled(can_up, egui::Button::new("^ Up one level"))
                        .clicked()
                    {
                        up_click = true;
                    }
                    ui.label("Address:");
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.browse_current)
                            .desired_width(360.0)
                            .hint_text("Click a folder on the left, or double-click one below"),
                    );
                    if resp.has_focus()
                        && ui.ctx().input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        address_go = true;
                    }
                });

                // clickable breadcrumb path
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Folder:").size(11.0).color(pal.muted));
                    if ui.button("This PC").clicked() {
                        nav_target = Some(String::new());
                    }
                    for anc in path_ancestors_list(&current_before) {
                        ui.label(egui::RichText::new(">").size(11.0).color(pal.muted));
                        let label = anc
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| anc.to_string_lossy().to_string());
                        let target = anc.to_string_lossy().to_string();
                        if ui.button(label).clicked() {
                            nav_target = Some(target);
                        }
                    }
                });
                ui.add_space(4.0);

                // quick folders + drives (click to jump there)
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Quick folders:").size(11.0).color(pal.muted));
                    for (name, target) in &quick_snapshot {
                        if ui.button(name.as_str()).clicked() {
                            nav_target = Some(target.clone());
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Drives:").size(11.0).color(pal.muted));
                    if ui.button("This PC").clicked() {
                        nav_target = Some(String::new());
                    }
                    for drive in &drives_snapshot {
                        let label = drive.to_string_lossy().to_string();
                        let target = label.clone();
                        if ui.button(label).clicked() {
                            nav_target = Some(target);
                        }
                    }
                });

                // header row for the folder/file list
                let list_w = ui.available_width();
                let (header_rect, _) =
                    ui.allocate_exact_size(Vec2::new(list_w, 19.0), Sense::hover());
                let painter = ui.painter().clone();
                painter.rect_filled(header_rect, 0.0, pal.header_bg);
                paint_text(
                    &painter,
                    egui::pos2(header_rect.min.x + 44.0, header_rect.center().y),
                    "Name",
                    11.0,
                    pal.muted,
                );
                painter.text(
                    egui::pos2(header_rect.max.x - 170.0, header_rect.center().y),
                    Align2::RIGHT_CENTER,
                    "Size",
                    FontId::proportional(11.0),
                    pal.muted,
                );
                painter.text(
                    egui::pos2(header_rect.max.x - 6.0, header_rect.center().y),
                    Align2::RIGHT_CENTER,
                    "Date Modified",
                    FontId::proportional(11.0),
                    pal.muted,
                );

                let is_drives_view = current_before.trim().is_empty();
                // Status messages sit above the list so the list
                // itself can use show_rows: only the rows on screen
                // are drawn each frame, however many files the folder
                // holds. (Drawing every row of a 10,000-file folder
                // on every frame is its own kind of freeze.)
                if !error_snapshot.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(&error_snapshot)
                            .color(if pal.dark { Color32::from_rgb(0xe0, 0x77, 0x66) } else { Color32::from_rgb(0xa6, 0x2a, 0x2a) })
                            .size(11.5),
                    );
                    ui.add_space(6.0);
                }
                if folders_snapshot.is_empty() && files_snapshot.is_empty() {
                    if loading_snapshot {
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new("Opening folder...")
                                    .size(11.5)
                                    .color(pal.muted),
                            );
                        });
                        ui.add_space(12.0);
                    } else if error_snapshot.is_empty() {
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new(
                                "No folders or matching files in this folder. Click a quick folder or a drive above, or double-click a folder in the list.",
                            )
                            .size(11.5)
                            .color(pal.muted),
                        );
                        ui.add_space(12.0);
                    }
                }
                egui::ScrollArea::vertical()
                    .id_source("browse_list_scroll")
                    .max_height(225.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, 26.0, folders_snapshot.len() + files_snapshot.len(), |ui, range| {
                        for row in range {
                            if row < folders_snapshot.len() {
                                let folder = &folders_snapshot[row];
                            let key = folder.to_string_lossy().to_string();
                            let is_selected = key == selected_folder_snapshot;
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(list_w, 26.0), Sense::click());
                            let painter = ui.painter().clone();
                            if is_selected {
                                painter.rect_filled(rect, 0.0, pal.selected_bg);
                            } else if resp.hovered() {
                                painter.rect_filled(
                                    rect,
                                    0.0,
                                    pal.title_button_hover,
                                );
                            }
                            draw_folder_icon(
                                &painter,
                                egui::pos2(rect.min.x + 16.0, rect.center().y),
                            );
                            let name = folder
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_else(|| folder.to_string_lossy().to_string());
                            paint_text(
                                &painter,
                                egui::pos2(rect.min.x + 34.0, rect.center().y),
                                &name,
                                11.5,
                                pal.text,
                            );
                            painter.text(
                                egui::pos2(rect.max.x - 6.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                if is_drives_view { "<Drive>" } else { "<Folder>" },
                                FontId::proportional(10.5),
                                pal.muted,
                            );
                            if resp.double_clicked() {
                                double_folder = Some(key);
                            } else if resp.clicked() {
                                select_folder = Some(key);
                            }
                            } else {
                                let file = &files_snapshot[row - folders_snapshot.len()];
                            let key = file.path.to_string_lossy().to_string();
                            let is_selected = selected_snapshot.contains(&key);
                            let (rect, resp) =
                                ui.allocate_exact_size(Vec2::new(list_w, 26.0), Sense::click());
                            let painter = ui.painter().clone();
                            if is_selected {
                                painter.rect_filled(rect, 0.0, pal.selected_bg);
                            } else if resp.hovered() {
                                painter.rect_filled(
                                    rect,
                                    0.0,
                                    pal.title_button_hover,
                                );
                            }
                            let check_rect = Rect::from_min_size(
                                egui::pos2(rect.min.x + 3.0, rect.center().y - 7.0),
                                Vec2::new(14.0, 14.0),
                            );
                            painter.rect_filled(
                                check_rect,
                                2.0,
                                if is_selected {
                                    pal.green
                                } else {
                                    if pal.dark { translucent(darkened_blue(Color32::from_rgb(0x00, 0x1a, 0x34))) } else { translucent(Color32::from_rgb(0xff, 0xff, 0xff)) }
                                },
                            );
                            painter.rect_stroke(check_rect, 2.0, Stroke::new(1.0, pal.muted));
                            if is_selected {
                                let cy = check_rect.center().y;
                                painter.line_segment(
                                    [
                                        egui::pos2(check_rect.min.x + 2.5, cy + 0.5),
                                        egui::pos2(check_rect.center().x, cy + 3.0),
                                    ],
                                    Stroke::new(1.4, Color32::WHITE),
                                );
                                painter.line_segment(
                                    [
                                        egui::pos2(check_rect.center().x, cy + 3.0),
                                        egui::pos2(check_rect.max.x - 2.5, cy - 4.0),
                                    ],
                                    Stroke::new(1.4, Color32::WHITE),
                                );
                            }
                            draw_file_icon(
                                &painter,
                                egui::pos2(rect.min.x + 30.0, rect.center().y),
                                &file.path,
                                &pal,
                            );
                            paint_text(
                                &painter,
                                egui::pos2(rect.min.x + 44.0, rect.center().y),
                                &file.name,
                                11.5,
                                pal.text,
                            );
                            let meta = if file.modified.is_empty() {
                                fmt_size(file.size)
                            } else {
                                format!("{}   {}", fmt_size(file.size), file.modified)
                            };
                            painter.text(
                                egui::pos2(rect.max.x - 6.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                &meta,
                                FontId::proportional(10.5),
                                pal.muted,
                            );
                            if resp.double_clicked() {
                                double_file = Some(key);
                            } else if resp.clicked() {
                                toggle_file = Some(key);
                            }
                            }
                        }
                    });

                let where_label = if is_drives_view {
                    "This PC (choose a drive)".to_string()
                } else {
                    current_before.clone()
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{} folder(s) and {} file(s) in {}{}",
                        folders_snapshot.len(),
                        files_snapshot.len(),
                        where_label,
                        if truncated_snapshot {
                            " (very large folder — showing the first part; type in the filter below or open a subfolder)"
                        } else {
                            ""
                        }
                    ))
                    .size(11.0)
                    .color(pal.muted),
                );

                ui.add_space(4.0);
                // filter + kind
                ui.horizontal(|ui| {
                    ui.label("Filter in this folder:");
                    // Typing here only filters the already-scanned
                    // listing (see the snapshots at the top) — no new
                    // disk scan, so it can never stall the window.
                    let _resp = ui.add(
                        egui::TextEdit::singleline(&mut self.browse_filter)
                            .desired_width(240.0)
                            .hint_text("Type part of a name (optional)"),
                    );
                    egui::ComboBox::from_id_source("browse_kind")
                        .selected_text(SEARCH_KINDS[self.browse_kind])
                        .width(185.0)
                        .show_ui(ui, |ui| {
                            for (i, label) in SEARCH_KINDS.iter().enumerate() {
                                ui.selectable_value(&mut self.browse_kind, i, *label);
                            }
                        });
                });

                if mode == 0 {
                    ui.horizontal(|ui| {
                        ui.label("Add as:");
                        let cur = self.browse_format.clone();
                        egui::ComboBox::from_id_source("browse_fmt")
                            .selected_text(cur)
                            .width(250.0)
                            .show_ui(ui, |ui| {
                                for fmt in FORMATS {
                                    ui.selectable_value(&mut self.browse_format, fmt.to_string(), fmt);
                                }
                            });
                        ui.label(
                            egui::RichText::new(format!(
                                "{} selected",
                                selected_snapshot.len()
                            ))
                            .size(11.5)
                            .color(pal.text),
                        );
                    });
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let btn = egui::Button::new(
                        egui::RichText::new(&primary_label)
                            .size(12.0)
                            .color(if can_confirm { pal.text } else { pal.muted }),
                    )
                    .fill(if can_confirm {
                        pal.green
                    } else {
                        pal.button_bg
                    })
                    .stroke(Stroke::new(1.0, pal.border));
                    if ui.add_enabled(can_confirm, btn).clicked() {
                        confirm_click = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel_click = true;
                    }
                });
                ui.label(
                    egui::RichText::new(
                        "How to use: double-click a folder to open it. Click a file to tick it, or double-click a file to use it straight away. Use Back / Forward / Up one level to move around.",
                    )
                    .size(10.5)
                    .color(pal.muted),
                );
            });

        self.browse_open = open && !cancel_click;
        if !self.browse_open {
            // Abandon any scan still running for this window; its
            // result would arrive for a folder nobody is looking at.
            self.browse_rx = None;
            self.browse_loading = false;
            self.browse_gen = self.browse_gen.wrapping_add(1);
        }
        if back_click {
            self.browse_back_click();
        } else if fwd_click {
            self.browse_forward_click();
        } else if up_click {
            self.browse_up_click();
        } else if let Some(target) = nav_target {
            self.browse_go(target);
        } else if let Some(folder) = double_folder {
            self.browse_go(folder);
        }
        if address_go {
            let typed = self.browse_current.trim().to_string();
            let typed_path = PathBuf::from(&typed);
            if typed_path.is_file() {
                self.browse_accept_file(typed);
            } else if typed.is_empty() || typed_path.is_dir() {
                if typed != current_before {
                    self.browse_back.push(current_before.clone());
                    self.browse_forward.clear();
                    self.browse_set_current(typed);
                } else {
                    self.refresh_browse_listing();
                }
            } else {
                self.browse_error = format!("That folder does not exist: {}", typed);
            }
        }
        if self.browse_kind != kind_before {
            self.refresh_browse_listing();
        }
        if let Some(folder) = select_folder {
            self.browse_selected_folder = folder;
        }
        if let Some(key) = toggle_file {
            if self.browse_selected.contains(&key) {
                self.browse_selected.remove(&key);
            } else {
                self.browse_selected.insert(key);
            }
        }
        if let Some(path) = double_file {
            self.browse_accept_file(path);
        }
        if confirm_click {
            self.browse_confirm();
        }
    }

    fn show_settings_dialog(&mut self, ctx: &egui::Context) {
        let pal = active_palette(ctx);
        let Some(_idx) = self.settings_job else { return };
        let mut open = true;
        let mut ok_clicked = false;
        egui::Window::new("Export Settings")
            .open(&mut open)
            .resizable(true)
            .default_size(Vec2::new(500.0, 620.0))
            .min_width(420.0)
            .min_height(300.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Preset name:");
                    ui.add(egui::TextEdit::singleline(&mut self.set_preset).desired_width(260.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Format:");
                    let cur = self.set_format.clone();
                    egui::ComboBox::from_id_source("set_fmt")
                        .selected_text(cur)
                        .width(265.0)
                        .show_ui(ui, |ui| {
                            for f in FORMATS {
                                ui.selectable_value(&mut self.set_format, f.to_string(), f);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Output file:");
                    ui.add(egui::TextEdit::singleline(&mut self.set_output).desired_width(330.0));
                });
                {
                    let mapped_out = self.map_output_path(&self.set_output.clone());
                    if mapped_out != self.set_output {
                        ui.label(
                            egui::RichText::new(format!("Path Mapping will save to: {}", mapped_out))
                                .size(11.0)
                                .color(pal.link),
                        );
                    }
                }
                if self.set_format.to_lowercase().contains("atmos") {
                    ui.label(
                        egui::RichText::new("Dolby Atmos: MP4 carries E-AC-3 JOC; MKV and UHD Blu-ray carry TrueHD with Atmos objects.")
                            .size(11.0)
                            .color(pal.muted),
                    );
                }
                if let Some(note) = disc_limit_note(&self.set_format.clone()) {
                    ui.label(egui::RichText::new(note).size(11.0).color(pal.muted));
                }
                ui.separator();
                ui.label(egui::RichText::new("Video").strong());
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.set_video, "Export Video");
                });
                ui.horizontal(|ui| {
                    ui.label("Quality:");
                    let cur = self.set_quality.clone();
                    egui::ComboBox::from_id_source("set_quality")
                        .selected_text(cur)
                        .width(295.0)
                        .show_ui(ui, |ui| {
                            for q in QUALITY_MODES {
                                ui.selectable_value(&mut self.set_quality, q.to_string(), q);
                            }
                        });
                });
                if is_stream_copy_quality(&self.set_quality.clone()) {
                    ui.label(
                        egui::RichText::new("Stream copy: the picture and sound are kept exactly as they are — only the container (file type) changes, so this is fast and loses nothing. Frame size and bitrate above are ignored.")
                            .size(11.0)
                            .color(pal.muted),
                    );
                }
                ui.horizontal(|ui| {
                    ui.checkbox(
                        &mut self.set_use_gpu,
                        "Use graphics card (GPU) to encode faster",
                    );
                });
                if self.set_use_gpu {
                    ui.horizontal(|ui| {
                        ui.label("Graphics card:");
                        let cur = self.set_gpu_engine.clone();
                        egui::ComboBox::from_id_source("set_gpu_engine")
                            .selected_text(cur)
                            .width(295.0)
                            .show_ui(ui, |ui| {
                                for e in GPU_ENGINES {
                                    ui.selectable_value(&mut self.set_gpu_engine, e.to_string(), e);
                                }
                            });
                    });
                    // What will actually happen on this PC for the
                    // format selected above.
                    let picked = pick_gpu_encoder(
                        video_encoder_for_format(&self.set_format.clone()),
                        &self.set_gpu_engine.clone(),
                        &self.gpu_info.encoders,
                    );
                    let gpu_note = match (&picked, self.ffmpeg_available) {
                        (Some(enc), _) => {
                            let card = if self.gpu_info.name.is_empty() {
                                GpuInfo::family_label(enc).to_string()
                            } else {
                                self.gpu_info.name.clone()
                            };
                            format!(
                                "Ready on this PC: {} ({}). If the card cannot encode this file, the regular processor finishes it automatically.",
                                card,
                                GpuInfo::family_label(enc)
                            )
                        }
                        (None, false) => {
                            "FFmpeg is not installed yet, so the graphics card cannot be checked. Install FFmpeg (Help menu) and this will use the card when it can."
                                .to_string()
                        }
                        (None, true) => {
                            "No graphics-card encoder for this format was found in FFmpeg on this PC, so this file will encode on the regular processor."
                                .to_string()
                        }
                    };
                    ui.label(egui::RichText::new(gpu_note).size(11.0).color(pal.muted));
                }
                ui.horizontal(|ui| {
                    ui.label("Frame size:");
                    let cur_size = format!("{}x{}", self.set_width, self.set_height);
                    egui::ComboBox::from_id_source("set_size")
                        .selected_text(cur_size)
                        .width(185.0)
                        .show_ui(ui, |ui| {
                            for (label, w, h) in [
                                ("3840x2160 (4K)", 3840u32, 2160u32),
                                ("1920x1080 (1080p)", 1920, 1080),
                                ("1280x720 (720p)", 1280, 720),
                                ("720x576 (DVD PAL)", 720, 576),
                                ("720x480 (DVD NTSC)", 720, 480),
                                ("854x480 (SD)", 854, 480),
                                ("640x360", 640, 360),
                            ] {
                                if ui.button(label).clicked() {
                                    // Bigger picture needs more bits: in
                                    // target-bitrate mode, scale the
                                    // bitrate by the pixel ratio so a 4K
                                    // (3840x2160) export is genuinely
                                    // about 4x the size of 1080p instead
                                    // of coming out the same size.
                                    let old_px = (self.set_width.max(1) as f64)
                                        * (self.set_height.max(1) as f64);
                                    let new_px = (w as f64) * (h as f64);
                                    if self.set_quality.to_lowercase().contains("target bitrate")
                                        && old_px > 0.0
                                    {
                                        let mut scaled = (self.set_bitrate as f64
                                            * new_px / old_px)
                                            .round();
                                        let cap = disc_bitrate_cap(&self.set_format);
                                        if cap > 0 {
                                            scaled = scaled.min(cap as f64);
                                        }
                                        self.set_bitrate =
                                            scaled.clamp(100.0, 120000.0) as u32;
                                    }
                                    self.set_width = w;
                                    self.set_height = h;
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(egui::DragValue::new(&mut self.set_width).clamp_range(16..=7680));
                    ui.label("Height:");
                    ui.add(egui::DragValue::new(&mut self.set_height).clamp_range(16..=4320));
                });
                ui.horizontal(|ui| {
                    ui.label("Frame rate:");
                    let cur = self.set_fps.clone();
                    egui::ComboBox::from_id_source("set_fps")
                        .selected_text(cur)
                        .width(185.0)
                        .show_ui(ui, |ui| {
                            for f in ["23.976 fps", "24 fps", "25 fps", "29.97 fps", "30 fps", "50 fps", "60 fps", "var. fps"] {
                                ui.selectable_value(&mut self.set_fps, f.to_string(), f);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Target bitrate (kbps):");
                    ui.add(egui::Slider::new(&mut self.set_bitrate, 100..=120000));
                });
                {
                    // Expected output size for the settings above, so
                    // the result of e.g. choosing 4K is visible before
                    // encoding (a 4K target-bitrate job is about 4x
                    // the 1080p size, not the same size).
                    let est_job = Job {
                        source: self.set_output.clone(),
                        format: self.set_format.clone(),
                        preset: self.set_preset.clone(),
                        output: String::new(),
                        status: "Ready".into(),
                        width: self.set_width,
                        height: self.set_height,
                        fps: self.set_fps.clone(),
                        bitrate_kbps: self.set_bitrate,
                        export_video: self.set_video,
                        export_audio: self.set_audio,
                        quality: self.set_quality.clone(),
                        audio_codec: self.set_audio_codec.clone(),
                        audio_channels: self.set_audio_channels.clone(),
                        audio_bitrate_kbps: self.set_audio_bitrate,
                        audio_sample_rate: self.set_audio_rate,
                        split_mode: self.set_split_mode.clone(),
                        split_disc: self.set_split_disc.clone(),
                        split_parts: self.set_split_parts,
                        split_seconds: 0.0,
                        authoring_export: self.set_authoring.clone(),
                        use_gpu: self.set_use_gpu,
                        gpu_engine: self.set_gpu_engine.clone(),
                    };
                    let (info, src_size) = match self
                        .settings_job
                        .and_then(|i| self.jobs.get(i))
                    {
                        Some(j) => {
                            let p = Path::new(&j.source);
                            // Remembered, never read while drawing: asking ffprobe
                            // here on every frame froze this window at ~8 fps.
                            media_info_cached(p, self.ffprobe_path.as_deref(), ctx)
                        }
                        None => (MediaInfo::default(), 0),
                    };
                    let est_text = if info.duration_secs > 0.0 {
                        format!(
                            "Estimated output: ~{} for this {} film",
                            fmt_bytes(estimated_output_bytes(&est_job, &info, src_size)),
                            fmt_time(info.duration_secs)
                        )
                    } else {
                        format!(
                            "Estimated output: ~{} per minute",
                            fmt_bytes(estimated_output_bytes(
                                &est_job,
                                &MediaInfo::default(),
                                0
                            ))
                        )
                    };
                    ui.label(
                        egui::RichText::new(est_text)
                            .size(11.0)
                            .color(pal.muted),
                    );
                }
                ui.horizontal(|ui| {
                    if ui.button("Use DVD limits").clicked() {
                        self.set_format = "MPEG-2 DVD".into();
                        self.set_width = 720;
                        self.set_height = 576;
                        self.set_bitrate = 7000;
                        self.set_fps = "25 fps".into();
                        self.set_quality = "Target Bitrate (2-Pass)".into();
                        self.set_audio_codec = "AC-3 (Dolby Digital)".into();
                        self.set_audio_channels = "5.1 Surround".into();
                        self.set_audio_bitrate = 448;
                        self.set_audio_rate = 48000;
                        self.set_split_disc = "DVD-9 (8.5 GB)".into();
                        self.set_video = true;
                        self.set_audio = true;
                    }
                    if ui.button("Use Blu-ray limits").clicked() {
                        self.set_format = "Blu-ray".into();
                        self.set_width = 1920;
                        self.set_height = 1080;
                        self.set_bitrate = 25000;
                        self.set_fps = "23.976 fps".into();
                        self.set_quality = "Target Bitrate (2-Pass)".into();
                        self.set_audio_codec = "LPCM Lossless (Blu-ray)".into();
                        self.set_audio_channels = "5.1 Surround".into();
                        self.set_audio_bitrate = 0;
                        self.set_audio_rate = 48000;
                        self.set_split_disc = "BD-50 (50 GB)".into();
                        self.set_video = true;
                        self.set_audio = true;
                    }
                    if ui.button("Use UHD Blu-ray limits").clicked() {
                        self.set_format = "Blu-ray UHD 4K".into();
                        self.set_width = 3840;
                        self.set_height = 2160;
                        self.set_bitrate = 60000;
                        self.set_fps = "23.976 fps".into();
                        self.set_quality = "Target Bitrate (2-Pass)".into();
                        self.set_audio_codec = "TrueHD Lossless (copy from source)".into();
                        self.set_audio_channels = "5.1 Surround".into();
                        self.set_audio_bitrate = 0;
                        self.set_audio_rate = 48000;
                        self.set_split_disc = "UHD BD-100 (100 GB)".into();
                        self.set_video = true;
                        self.set_audio = true;
                    }
                    if ui.button("Use MTS (AVCHD) limits").clicked() {
                        self.set_format = "MTS (AVCHD)".into();
                        self.set_width = 1920;
                        self.set_height = 1080;
                        self.set_bitrate = 24000;
                        self.set_fps = "50 fps".into();
                        self.set_quality = "Target Bitrate (1-Pass)".into();
                        self.set_audio_codec = "AC-3 (Dolby Digital)".into();
                        self.set_audio_channels = "5.1 Surround".into();
                        self.set_audio_bitrate = 384;
                        self.set_audio_rate = 48000;
                        self.set_video = true;
                        self.set_audio = true;
                    }
                });
                // ---- Disc splitting & authoring (Encore / DiscCraft) ----
                ui.separator();
                ui.label(egui::RichText::new("Disc splitting & authoring").strong());
                ui.horizontal(|ui| {
                    ui.label("Split:");
                    let cur = self.set_split_mode.clone();
                    egui::ComboBox::from_id_source("set_split")
                        .selected_text(cur)
                        .width(255.0)
                        .show_ui(ui, |ui| {
                            for m in SPLIT_MODES {
                                ui.selectable_value(&mut self.set_split_mode, m.to_string(), m);
                            }
                        });
                });
                if self.set_split_mode.contains("fit disc") {
                    ui.horizontal(|ui| {
                        ui.label("One part per disc:");
                        let cur = self.set_split_disc.clone();
                        egui::ComboBox::from_id_source("set_disc")
                            .selected_text(cur)
                            .width(230.0)
                            .show_ui(ui, |ui| {
                                for d in DISC_TARGETS {
                                    ui.selectable_value(&mut self.set_split_disc, d.to_string(), d);
                                }
                            });
                    });
                }
                if self.set_split_mode.contains("equal parts") {
                    ui.horizontal(|ui| {
                        ui.label("Number of parts:");
                        ui.add(egui::DragValue::new(&mut self.set_split_parts).clamp_range(2..=20));
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Authoring export:");
                    let cur = self.set_authoring.clone();
                    egui::ComboBox::from_id_source("set_authoring")
                        .selected_text(cur)
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for a in AUTHORING_CHOICES {
                                ui.selectable_value(&mut self.set_authoring, a.to_string(), a);
                            }
                        });
                });
                {
                    let mut fit_clicked = false;
                    ui.horizontal(|ui| {
                        if ui.button("For Adobe Encore").clicked() {
                            self.set_authoring = "Adobe Encore".into();
                        }
                        if ui.button("For DiscCraft").clicked() {
                            self.set_authoring = "DiscCraft".into();
                        }
                        if ui.button("Fit video bitrate to disc").clicked() {
                            fit_clicked = true;
                        }
                    });
                    // Snapshot of the settings as a Job, for the fit
                    // calculation and the status line below.
                    let snap = Job {
                        source: self
                            .settings_job
                            .and_then(|i| self.jobs.get(i))
                            .map(|j| j.source.clone())
                            .unwrap_or_default(),
                        format: self.set_format.clone(),
                        preset: self.set_preset.clone(),
                        output: self.set_output.clone(),
                        status: "Ready".into(),
                        width: self.set_width,
                        height: self.set_height,
                        fps: self.set_fps.clone(),
                        bitrate_kbps: self.set_bitrate,
                        export_video: self.set_video,
                        export_audio: self.set_audio,
                        quality: self.set_quality.clone(),
                        audio_codec: self.set_audio_codec.clone(),
                        audio_channels: self.set_audio_channels.clone(),
                        audio_bitrate_kbps: self.set_audio_bitrate,
                        audio_sample_rate: self.set_audio_rate,
                        split_mode: self.set_split_mode.clone(),
                        split_disc: self.set_split_disc.clone(),
                        split_parts: self.set_split_parts,
                        split_seconds: 0.0,
                        authoring_export: self.set_authoring.clone(),
                        use_gpu: self.set_use_gpu,
                        gpu_engine: self.set_gpu_engine.clone(),
                    };
                    let src_path = PathBuf::from(&snap.source);
                    let (info, src_size) = media_info_cached(&src_path, self.ffprobe_path.as_deref(), ctx);
                    if fit_clicked {
                        if info.duration_secs > 0.0 {
                            let fit = fit_bitrate_kbps(
                                &snap,
                                info.duration_secs,
                                disc_capacity_bytes(&self.set_split_disc.clone()),
                            );
                            if fit > 0 {
                                self.set_bitrate = fit;
                            }
                        }
                    }
                    if self.set_split_mode != "Single file (no split)"
                        || self.set_authoring != "None"
                    {
                        let parts = split_part_count(&snap, info.duration_secs);
                        let total = estimated_output_bytes(&snap, &info, src_size);
                        let auth = if self.set_authoring == "None" {
                            String::new()
                        } else {
                            format!(
                                " Authoring ({}): {} + {} + notes sheet.",
                                self.set_authoring,
                                file_name(&authoring_video_path(&snap.output, &snap.format)),
                                file_name(&authoring_audio_path(&snap.output, &snap.audio_codec))
                            )
                        };
                        let split_text = if parts > 1 {
                            format!(
                                "Split: about {} part(s) of ~{} each{}.",
                                parts,
                                fmt_bytes(total / parts as u64),
                                if self.set_split_mode.contains("fit disc") {
                                    format!(" (one per {})", self.set_split_disc)
                                } else {
                                    String::new()
                                }
                            )
                        } else if self.set_split_mode.contains("fit disc") {
                            format!(
                                "Split to fit {}: the whole title fits on one disc at these settings.",
                                self.set_split_disc
                            )
                        } else {
                            String::new()
                        };
                        ui.label(
                            egui::RichText::new(format!("{}{}", split_text, auth))
                                .size(11.0)
                                .color(pal.muted),
                        );
                    }
                }
                ui.label(
                    egui::RichText::new("Authoring export writes separate video and audio files (same base name) plus an _authoring.txt notes sheet, ready to import together into Adobe Encore or DiscCraft. Splitting cuts the encode into numbered parts.")
                        .size(10.5)
                        .color(pal.muted),
                );
                ui.separator();
                ui.label(egui::RichText::new("Audio").strong());
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.set_audio, "Export Audio");
                });
                // ---- Dolby Atmos quick choices ----
                ui.label(egui::RichText::new("Dolby Atmos").strong().color(pal.link));
                ui.horizontal(|ui| {
                    if ui.button("Atmos streaming (MP4 · 5.1.4 · 768 kbps)").clicked() {
                        self.set_format = "Atmos MP4 (E-AC-3 JOC)".into();
                        self.set_audio_codec = "Dolby Atmos (E-AC-3 JOC)".into();
                        self.set_audio_channels = "Atmos 5.1.4".into();
                        self.set_audio_bitrate = 768;
                        self.set_audio_rate = 48000;
                        self.set_audio = true;
                        self.set_video = true;
                    }
                    if ui.button("Atmos 7.1.4 (MP4)").clicked() {
                        self.set_format = "Atmos MP4 (E-AC-3 JOC)".into();
                        self.set_audio_codec = "Dolby Atmos (E-AC-3 JOC)".into();
                        self.set_audio_channels = "Atmos 7.1.4".into();
                        self.set_audio_bitrate = 768;
                        self.set_audio_rate = 48000;
                        self.set_audio = true;
                        self.set_video = true;
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Atmos Blu-ray/MKV TrueHD (7.1.4)").clicked() {
                        self.set_format = "Atmos MKV (TrueHD)".into();
                        self.set_audio_codec = "Dolby Atmos (TrueHD, copy from source)".into();
                        self.set_audio_channels = "Atmos 7.1.4".into();
                        self.set_audio_bitrate = 0;
                        self.set_audio_rate = 48000;
                        self.set_audio = true;
                        self.set_video = true;
                    }
                    if ui.button("Atmos Music (MP4)").clicked() {
                        self.set_format = "Atmos MP4 (E-AC-3 JOC)".into();
                        self.set_audio_codec = "Dolby Atmos (E-AC-3 JOC)".into();
                        self.set_audio_channels = "Atmos 5.1.4".into();
                        self.set_audio_bitrate = 768;
                        self.set_audio_rate = 48000;
                        self.set_audio = true;
                        self.set_video = true;
                    }
                });
                ui.label(
                    egui::RichText::new("Atmos heights ride on the bed in Channels (5.1.2 / 5.1.4 / 7.1.4 / 9.1.6). TrueHD copy needs Atmos already in the source.")
                        .size(10.5)
                        .color(pal.muted),
                );
                ui.horizontal(|ui| {
                    ui.label("Audio codec:");
                    let cur = self.set_audio_codec.clone();
                    egui::ComboBox::from_id_source("set_acodec")
                        .selected_text(cur)
                        .width(335.0)
                        .show_ui(ui, |ui| {
                            for c in AUDIO_CODECS {
                                ui.selectable_value(&mut self.set_audio_codec, c.to_string(), c);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Channels:");
                    let cur = self.set_audio_channels.clone();
                    egui::ComboBox::from_id_source("set_ach")
                        .selected_text(cur)
                        .width(175.0)
                        .show_ui(ui, |ui| {
                            for c in AUDIO_CHANNEL_CHOICES {
                                ui.selectable_value(&mut self.set_audio_channels, c.to_string(), c);
                            }
                        });
                    ui.label("Sample rate:");
                    let cur = format!("{} Hz", self.set_audio_rate);
                    egui::ComboBox::from_id_source("set_arate")
                        .selected_text(cur)
                        .width(135.0)
                        .show_ui(ui, |ui| {
                            for r in AUDIO_RATES {
                                let label = format!("{} Hz", r);
                                ui.selectable_value(&mut self.set_audio_rate, r, label);
                            }
                        });
                });
                ui.horizontal(|ui| {
                    ui.label("Audio bitrate (kbps):");
                    if audio_is_lossless(&self.set_audio_codec.clone()) {
                        ui.label(egui::RichText::new("Lossless — no bitrate needed").size(11.0).color(pal.muted));
                    } else if is_atmos_joc_codec(&self.set_audio_codec.clone()) {
                        ui.add(egui::Slider::new(&mut self.set_audio_bitrate, 32..=768));
                        ui.label(egui::RichText::new("(Atmos streaming max 768)").size(10.5).color(pal.muted));
                    } else {
                        ui.add(egui::Slider::new(&mut self.set_audio_bitrate, 32..=1536));
                    }
                });
                if self.set_audio_codec.contains("copy from source") {
                    ui.label(egui::RichText::new("Keeps the multi-channel sound already in the source file, unchanged.").size(11.0).color(pal.muted));
                }
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Tip: typing a different output name changes where the finished file goes.")
                        .size(11.0)
                        .color(pal.muted),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        ok_clicked = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.settings_job = None;
                    }
                });
                });
            });
        if !open && self.settings_job.is_some() {
            // closed via the window X
            self.settings_job = None;
        }
        if ok_clicked {
            self.apply_settings();
        }
    }

    fn show_add_folder_dialog(&mut self, ctx: &egui::Context) {
        let pal = active_palette(ctx);
        if !self.add_folder_open {
            return;
        }
        let mut open = self.add_folder_open;
        let mut add_clicked = false;
        let mut browse_clicked = false;
        egui::Window::new("Add Watch Folder")
            .open(&mut open)
            .resizable(true)
            .default_size(Vec2::new(460.0, 280.0))
            .min_width(360.0)
            .min_height(220.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.label("Folder to watch (click Browse to open a folder by clicking, or type a path):");
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.wf_path)
                            .desired_width(300.0)
                            .hint_text(r"D:\Videos\ToEncode"),
                    );
                    if ui.button("Browse...").clicked() {
                        browse_clicked = true;
                    }
                    if resp.changed() && !self.wf_path.trim().is_empty() {
                        let base = self.wf_path.trim().trim_end_matches(['\\', '/']);
                        self.wf_output = format!("{}\\Encoded", base);
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Format:");
                    let cur = self.wf_format.clone();
                    egui::ComboBox::from_id_source("wf_fmt")
                        .selected_text(cur)
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            for f in FORMATS {
                                ui.selectable_value(&mut self.wf_format, f.to_string(), f);
                            }
                        });
                    ui.label("Preset:");
                    ui.add(egui::TextEdit::singleline(&mut self.wf_preset).desired_width(95.0));
                });
                ui.horizontal(|ui| {
                    ui.label("Output folder:");
                    ui.add(egui::TextEdit::singleline(&mut self.wf_output).desired_width(290.0));
                });
                if !self.wf_error.is_empty() {
                    ui.label(egui::RichText::new(&self.wf_error).color(if pal.dark { Color32::from_rgb(0xe0, 0x77, 0x66) } else { Color32::from_rgb(0xa6, 0x2a, 0x2a) }).size(11.5));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Add Folder").clicked() {
                        add_clicked = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.add_folder_open = false;
                    }
                });
                });
            });
        self.add_folder_open = open;
        if browse_clicked {
            self.open_browse(2);
        }
        if add_clicked {
            let folder = self.wf_path.trim().to_string();
            if folder.is_empty() {
                self.wf_error = "Please click Browse to open a folder, or type a folder path first.".into();
            } else {
                let folder = self.map_source_path(&folder);
                let output = if self.wf_output.trim().is_empty() {
                    format!("{}\\Encoded", folder.trim_end_matches(['\\', '/']))
                } else {
                    self.wf_output.trim().to_string()
                };
                let output = self.map_output_path(&output);
                self.watch_folders.push(WatchFolder {
                    folder,
                    format: self.wf_format.clone(),
                    preset: self.wf_preset.clone(),
                    output_folder: output,
                });
                self.selected_watch = Some(self.watch_folders.len() - 1);
                self.add_folder_open = false;
            }
        }
    }

    /// "Install FFmpeg" window, opened from the Help menu (and from the
    /// preview-mode notice while encoding): shows whether ffmpeg is
    /// found, installs it in one click where possible (winget on
    /// Windows, Homebrew on macOS), links to the official download
    /// page, and can copy the terminal command.
    fn show_ffmpeg_install_dialog(&mut self, ctx: &egui::Context) {
        if !self.ffmpeg_install_open {
            return;
        }
        // Poll the installer thread.
        if let Some(rx) = &self.ffmpeg_install_rx {
            match rx.try_recv() {
                Ok(msg) => {
                    self.ffmpeg_install_rx = None;
                    self.ffmpeg_install_running = false;
                    self.ffmpeg_install_status = msg;
                    self.recheck_ffmpeg();
                    if self.ffmpeg_available {
                        self.ffmpeg_install_status = format!(
                            "{}\nFFmpeg found{} - jobs now convert for real. No restart needed.",
                            self.ffmpeg_install_status,
                            self.ffmpeg_path
                                .as_deref()
                                .map(|p| format!(" at {}", p))
                                .unwrap_or_default()
                        );
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ffmpeg_install_rx = None;
                    self.ffmpeg_install_running = false;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.ffmpeg_install_running {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let mut open = self.ffmpeg_install_open;
        let mut close_clicked = false;
        egui::Window::new("Install FFmpeg")
            .open(&mut open)
            .resizable(true)
            .default_size(Vec2::new(520.0, 380.0))
            .min_width(400.0)
            .min_height(280.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if self.ffmpeg_available {
                        ui.label(format!(
                            "FFmpeg found{} - ChimeraCraftHD converts files for real.",
                            self.ffmpeg_path
                                .as_deref()
                                .map(|p| format!(" at {}", p))
                                .unwrap_or_default()
                        ));
                    } else {
                        ui.label(
                            "FFmpeg was not found on this computer yet, so ChimeraCraftHD is running in preview mode: the queue, presets and progress work, but finished files are placeholders. Install FFmpeg (free) to convert for real - pick any way below.",
                        );
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(ffmpeg_install_instructions()).monospace());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if let Some((exe, _)) = ffmpeg_install_action() {
                            let label = if exe == "winget" {
                                "Install FFmpeg with winget"
                            } else {
                                "Install FFmpeg with Homebrew"
                            };
                            if ui
                                .add_enabled(!self.ffmpeg_install_running, egui::Button::new(label))
                                .clicked()
                            {
                                self.start_ffmpeg_install();
                            }
                        }
                        if ui.button("Open the FFmpeg download page").clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(FFMPEG_DOWNLOAD_PAGE));
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Copy the install command").clicked() {
                            ui.ctx().copy_text(ffmpeg_install_command_text().to_string());
                            self.ffmpeg_install_status =
                                "Copied - paste it into a terminal (for example PowerShell on Windows).".into();
                        }
                        if ui.button("Re-check for FFmpeg").clicked() {
                            self.recheck_ffmpeg();
                            self.ffmpeg_install_status = if self.ffmpeg_available {
                                format!(
                                    "FFmpeg found{} - jobs now convert for real.",
                                    self.ffmpeg_path
                                        .as_deref()
                                        .map(|p| format!(" at {}", p))
                                        .unwrap_or_default()
                                )
                            } else {
                                "FFmpeg is still not found. If you just installed it, wait a moment and click again - or use the download page above.".into()
                            };
                        }
                    });
                    if self.ffmpeg_install_running {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Installing FFmpeg... this can take a few minutes. Keep this window open to see the result here.");
                        });
                    }
                    if !self.ffmpeg_install_status.is_empty() {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.label(self.ffmpeg_install_status.clone());
                    }
                    ui.add_space(10.0);
                    if ui.button("Close").clicked() {
                        close_clicked = true;
                    }
                });
            });
        self.ffmpeg_install_open = open && !close_clicked;
    }

    fn show_about_dialog(&mut self, ctx: &egui::Context) {
        let pal = active_palette(ctx);
        if !self.about_open {
            return;
        }
        let mut open = self.about_open;
        egui::Window::new("About ChimeraCraftHD")
            .open(&mut open)
            .resizable(true)
            .default_size(Vec2::new(450.0, 520.0))
            .min_width(340.0)
            .min_height(260.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                // The person's attached picture, shown as the program's logo.
                if self.logo_texture.is_none() {
                    if let Some((rgba, w, h)) = logo_pixels() {
                        let img = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &rgba,
                        );
                        self.logo_texture = Some(ctx.load_texture(
                            "chimeracrafthd-logo",
                            img,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                if let Some(tex) = &self.logo_texture {
                    ui.add(egui::Image::new(egui::load::SizedTexture::new(
                        tex.id(),
                        Vec2::new(96.0, 96.0),
                    )));
                    ui.add_space(4.0);
                }
                ui.label("ChimeraCraftHD — queue, presets and watch folders for converting audio and video.");
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.add_space(4.0);
                ui.label("Licence: GNU General Public License v3 or later (GPL-3.0-or-later). ChimeraCraftHD is free software: you may share and change it under those terms. It comes with NO WARRANTY. The full licence text (LICENSE) is included with every download.");
                ui.hyperlink_to("Read the GPL v3 online", "https://www.gnu.org/licenses/gpl-3.0.html");
                ui.add_space(6.0);
                ui.label("How to use:");
                ui.label("• Click + in the Queue (or drag a file onto the window) to add a source.");
                ui.label("• Click Browse Files... in the Queue to open a folder the classic way: double-click folders to go into them, click files to tick them, then Add Selected to Queue. Search Files (Ctrl+F) instead searches inside a folder and its subfolders.");
                ui.label("• Click a preset on the right, then Apply Preset — or double-click it.");
                ui.label("• Click the green ▶ button to start the queue; Pause/Stop live in Encoding.");
                ui.label("• Add a Watch Folder and tick Auto-Encode Watch Folders to keep a folder queued.");
                ui.label("• For discs, open DVD & Blu-ray on the right (or Use DVD / Blu-ray limits in Export Settings) to pick a quality tier. The published DVD/Blu-ray/UHD limits are applied while encoding (combined video+sound ceilings, DVD AC-3 at 448 kbps, allowed picture sizes). For surround sound, pick 5.1 or 7.1 in Export Settings -> Audio, with lossless or high-bitrate codecs.");
                ui.label("• Splitting & authoring (Export Settings -> Disc splitting & authoring): split an encode to fit one disc per part (DVD-5/DVD-9/BD-25/BD-50/UHD BD-50/66/100) or into equal numbered parts, and/or export for Adobe Encore or DiscCraft as separate matching video and audio files with an _authoring.txt notes sheet to import together.");
                ui.label("• More formats: H.265, AV1, WebM, ProRes, DNxHR, AVCHD, FLAC, Opus and image sequences are in the Format list and the preset groups.");
                ui.label("• Dolby Atmos: open the Dolby Atmos preset group, or Export Settings -> Audio -> Dolby Atmos. MP4 uses E-AC-3 JOC (5.1.4/7.1.4 heights, up to 768 kbps); MKV/UHD Blu-ray copies TrueHD Atmos from the source.");
                ui.label("• Path Mapping (bottom-right): add From -> To folder rules so moved sources are relinked and outputs land in the mapped folder. Tick a rule on or off with its checkbox; the longest matching folder wins.");
                ui.label("• MTS/M2TS: camera AVCHD files (.mts) and transport streams (.m2ts) are first-class outputs (with AVCHD/Blu-ray limits), and adding an .mts file queues it as an MTS job. Quality “Stream Copy (No Re-encode)” remuxes a file into another container unchanged.");
                ui.label("• M2V: choose M2V (MPEG-2 Video) in the Format list (or the M2V preset group) for a video-only .m2v elementary stream for disc authoring — the sound is then supplied separately, as authoring programs expect. Files ending in .mts or .m2v queue up with the right format automatically.");
                ui.label("• FFmpeg: Help > Install FFmpeg shows whether ffmpeg is found, installs it in one click on Windows/macOS, links to ffmpeg.org, and copies the terminal install command.");
                ui.label("• Muxer (File menu or the Muxer toolbar button): mux picture, sound and subtitle tracks from several files into one file tsMuxer-style (with per-track delay and language), with output types MP4/MKV/MTS/M2TS/MPG/MOV and optional splitting by time, size or equal parts plus a chapters file; also split an existing file into numbered parts, join parts back into one file, combine a separate video file and sound file, or demux a file into its picture, sound and subtitle tracks — all by stream copy, nothing re-encoded.");
                ui.add_space(6.0);
                if self.ffmpeg_available {
                    ui.label("ffmpeg was found on this computer, so jobs are converted for real.");
                } else {
                    ui.label("ffmpeg was not found on this computer, so this is a preview: the queue, presets and progress work, and finished files are placeholders sized for the chosen settings (a 4K job comes out much bigger than 1080p). Install ffmpeg to convert for real.");
                    if ui.button("Install FFmpeg...").clicked() {
                        self.ffmpeg_install_open = true;
                        self.ffmpeg_install_status.clear();
                    }
                }
                });
            });
        self.about_open = open;
    }

    // ---------- tsMuxeR-style Muxer window ----------

    /// Longest input, in seconds (0 when unknown).
    fn mx_total_secs(&self) -> f32 {
        self.sp_mux_inputs.iter().map(|i| i.duration_secs).fold(0.0f32, f32::max)
    }

    /// The ticked tracks, as meta-file lines need them.
    fn mx_meta_tracks(&self) -> Vec<muxer::MetaTrack> {
        let mut v = Vec::new();
        let video = self
            .sp_mux_inputs
            .iter()
            .flat_map(|i| i.streams.iter())
            .find(|s| s.kind == "video" && s.width > 0)
            .map(|s| (s.width, s.height))
            .unwrap_or((0, 0));
        for input in &self.sp_mux_inputs {
            let ts = is_ts_path(&input.path);
            for st in input.streams.iter().filter(|s| s.selected) {
                v.push(muxer::MetaTrack {
                    kind: st.kind.clone(),
                    codec: st.codec.clone(),
                    path: input.path.clone(),
                    track_id: if st.track_id > 0 {
                        st.track_id
                    } else if ts {
                        0
                    } else {
                        st.index + 1
                    },
                    lang: st.language.clone(),
                    delay_ms: st.delay_ms,
                    width: video.0,
                    height: video.1,
                });
            }
        }
        v
    }

    /// Rebuild the meta text from the settings (when that box is ticked).
    fn mx_refresh_meta(&mut self) {
        if self.mx.settings.meta_auto {
            let tracks = self.mx_meta_tracks();
            let total = self.mx_total_secs();
            self.mx.settings.meta_text =
                muxer::build_meta(&tracks, &self.mx.settings, self.mx.out_mode, total);
        }
    }

    /// Give the output the ending that matches the chosen Output kind.
    fn mx_fix_output_ext(&mut self) {
        let out = self.sp_output.trim().to_string();
        if out.is_empty() {
            return;
        }
        match self.mx.out_mode.ext() {
            Some(ext) => {
                self.sp_output = Path::new(&out).with_extension(ext).to_string_lossy().to_string();
            }
            None => {
                // A folder: drop a file ending if one is there.
                let p = Path::new(&out);
                if p.extension().is_some() && !p.is_dir() {
                    self.sp_output = p.with_extension("").to_string_lossy().to_string();
                }
            }
        }
    }

    /// After inputs change: default the output next to the first input.
    fn mx_after_inputs_changed(&mut self) {
        if self.sp_output.trim().is_empty() {
            if let Some(first) = self.sp_mux_inputs.first() {
                let p = Path::new(&first.path);
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "output".into());
                let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                self.sp_output = match self.mx.out_mode.ext() {
                    Some(ext) => dir.join(format!("{}_muxed.{}", stem, ext)).to_string_lossy().to_string(),
                    None => dir.join(format!("{}_disc", stem)).to_string_lossy().to_string(),
                };
            }
        }
        if self.mx.sel_input.map(|i| i >= self.sp_mux_inputs.len()).unwrap_or(false) {
            self.mx.sel_input = None;
        }
        self.mx.sel_track = None;
    }

    /// Join a file onto the end of the first input (tsMuxeR's "join").
    fn mx_join_file(&mut self, path: String) {
        let path = path.trim().trim_matches('"').to_string();
        if path.is_empty() {
            self.sp_status = "Type or pick the file to join first.".into();
            return;
        }
        if self.sp_mux_inputs.is_empty() {
            self.add_mux_input(path);
            return;
        }
        if !self.sp_join_files.iter().any(|f| f == &path) {
            self.sp_join_files.push(path.clone());
            self.sp_status = format!("{} will be joined onto the end of {}.", file_name(&path), file_name(&self.sp_mux_inputs[0].path));
        }
    }

    /// Turn the window's state into one runnable task.
    fn mx_build_task(&mut self) -> Result<muxer::MuxTask, String> {
        self.mx_fix_output_ext();
        let out = self.sp_output.trim().to_string();
        if self.sp_probe_pending > 0 {
            return Err("Still reading the tracks in the input files - try again in a moment.".into());
        }
        if self.sp_mux_inputs.is_empty() {
            return Err("Add at least one input file first (add, or drag files onto the window).".into());
        }
        if out.is_empty() {
            return Err(format!("Type where the result should go ({}), or click Browse.", self.mx.out_mode.field_label()));
        }
        let first = self.sp_mux_inputs[0].path.clone();
        let label = format!("{}: {} -> {}", self.mx.out_mode.label(), file_name(&first), file_name(&out));
        if !self.mx.tsmuxer_checked {
            self.mx.tsmuxer = muxer::find_tsmuxer();
            self.mx.tsmuxer_checked = true;
        }
        if self.mx.tsmuxer.is_some() && self.sp_join_files.is_empty() {
            self.mx_refresh_meta();
            let meta = self.mx.settings.meta_text.clone();
            if meta.lines().filter(|l| !l.trim().is_empty()).count() < 2 {
                return Err("No ticked track can be muxed by tsMuxeR (AV1, Opus and a few others can't). Tick another track or use MKV with ffmpeg.".into());
            }
            return Ok(muxer::MuxTask::TsMuxer { label, meta, output: out });
        }
        if self.mx.out_mode.needs_tsmuxer() {
            return Err("Blu-ray ISO, Blu-ray folder and AVCHD folder are made by tsMuxeR, which is not installed. Install tsMuxeR (free), or click Save meta file and open it in tsMuxeR, or use the Blu-ray button and DiscCraft.".into());
        }
        let s = self.mx.settings.clone();
        if s.split == muxer::SplitMode::Chapters {
            return Err("Splitting at chapters needs tsMuxeR. Choose splitting by duration or by size instead.".into());
        }
        let split_by = match s.split {
            muxer::SplitMode::Duration => "time",
            muxer::SplitMode::Size => "size",
            _ => "none",
        };
        let mut job = SplitterJob {
            mode: "mux".into(),
            source: first.clone(),
            audio: String::new(),
            subtitle: String::new(),
            files: Vec::new(),
            output: out.clone(),
            split_by: split_by.into(),
            segment_secs: s.split_secs.max(1) as f32,
            parts: 2,
            size_mb: s.split_size_mb(),
            streams: Vec::new(),
            mux_inputs: self.sp_mux_inputs.clone(),
            chapters: String::new(),
            cut: s.cut_secs(),
        };
        if !self.sp_join_files.is_empty() {
            if self.sp_mux_inputs.len() > 1 {
                return Err("Joining works on one file at a time: remove the other inputs, join, then mux the joined file with them.".into());
            }
            job.mode = "join".into();
            job.files = std::iter::once(first.clone()).chain(self.sp_join_files.iter().cloned()).collect();
            return Ok(muxer::MuxTask::Ffmpeg { label, job });
        }
        if self.mx.out_mode == muxer::OutMode::Demux {
            let input = &self.sp_mux_inputs[0];
            job.mode = "demux".into();
            job.streams = input.streams.clone();
            return Ok(muxer::MuxTask::Ffmpeg { label, job });
        }
        // Chapters from the Blu-ray tab go into MKV and M2TS outputs.
        if self.mx.out_mode != muxer::OutMode::Ts && s.chapters != muxer::ChapterMode::None {
            let times = muxer::chapter_times(&s, self.mx_total_secs());
            if !times.is_empty() {
                let mut text = String::new();
                for (i, t) in times.iter().enumerate() {
                    text.push_str(&format!("CHAPTER{:02}={}\nCHAPTER{:02}NAME=Chapter {}\n", i + 1, muxer::fmt_clock(*t, true), i + 1, i + 1));
                }
                let p = std::env::temp_dir().join(format!("chimeracrafthd_chapters_{}_{}.txt", std::process::id(), unix_millis()));
                if std::fs::write(&p, text).is_ok() {
                    job.chapters = p.to_string_lossy().to_string();
                }
            }
        }
        if self.sp_mux_inputs.len() == 1 && !self.ffmpeg_available && split_by != "none" && is_ts_path(&first) {
            // Without ffmpeg, a transport stream can still be split by size.
            job.mode = "split".into();
            job.split_by = "size".into();
        }
        Ok(muxer::MuxTask::Ffmpeg { label, job })
    }

    fn mx_run_task(&mut self, task: muxer::MuxTask) {
        match task {
            muxer::MuxTask::Ffmpeg { job, .. } => {
                if job.mode == "demux" {
                    self.sp_streams = job.streams.clone();
                    self.sp_streams_source = job.source.clone();
                }
                self.sp_mode = job.mode.clone();
                self.start_splitter_job(job);
            }
            muxer::MuxTask::TsMuxer { meta, output, .. } => {
                let Some(exe) = self.mx.tsmuxer.clone() else {
                    self.sp_status = "tsMuxeR was not found.".into();
                    return;
                };
                self.sp_mode = "tsmuxer".into();
                self.sp_running = true;
                self.sp_progress = 0.0;
                self.sp_status = "tsMuxeR is muxing...".into();
                let (tx, rx) = mpsc::channel::<SplitMsg>();
                self.sp_rx = Some(rx);
                std::thread::spawn(move || muxer::run_tsmuxer(exe, meta, output, tx));
            }
        }
    }

    /// Start muxing: the queue when it has jobs, otherwise the current settings.
    fn mx_start(&mut self) {
        if self.sp_running {
            return;
        }
        if !self.mx.queue.is_empty() {
            self.mx.queue_running = true;
            let task = self.mx.queue.remove(0);
            self.mx_run_task(task);
            return;
        }
        match self.mx_build_task() {
            Ok(task) => self.mx_run_task(task),
            Err(e) => self.sp_status = e,
        }
    }

    /// A Muxer job ended: open the folder if asked, and run the next queued job.
    fn mx_after_finish(&mut self, ok: bool) {
        if ok && self.mx.settings.open_folder_when_done {
            let out = self.sp_output.trim().to_string();
            let dir = if Path::new(&out).is_dir() {
                out
            } else {
                Path::new(&out).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()
            };
            if !dir.is_empty() {
                let _ = bd::disccraft::open_folder(&dir);
            }
        }
        if self.mx.queue_running {
            if ok && !self.mx.queue.is_empty() {
                let task = self.mx.queue.remove(0);
                self.mx_run_task(task);
            } else {
                self.mx.queue_running = false;
            }
        }
    }

    fn mx_save_meta(&mut self) {
        self.mx_refresh_meta();
        let out = self.sp_output.trim();
        let path = if out.is_empty() {
            match self.sp_mux_inputs.first() {
                Some(i) => Path::new(&i.path).with_extension("meta"),
                None => {
                    self.sp_status = "Add an input or type an output name first, so the meta file has somewhere to go.".into();
                    return;
                }
            }
        } else if Path::new(out).is_dir() || self.mx.out_mode.ext().is_none() {
            PathBuf::from(format!("{}.meta", out.trim_end_matches(['\\', '/'])))
        } else {
            Path::new(out).with_extension("meta")
        };
        self.sp_status = match std::fs::write(&path, &self.mx.settings.meta_text) {
            Ok(()) => format!("Saved the meta file: {}", path.display()),
            Err(e) => format!("Could not save {}: {}", path.display(), e),
        };
    }

    fn mx_open_meta(&mut self) {
        let typed = self.sp_mux_input.trim().trim_matches('"').to_string();
        let out = self.sp_output.trim().to_string();
        let candidates = [
            PathBuf::from(&typed),
            Path::new(&out).with_extension("meta"),
            PathBuf::from(format!("{}.meta", out)),
        ];
        let Some(path) = candidates.iter().find(|p| p.extension().map(|e| e == "meta").unwrap_or(false) && p.is_file()) else {
            self.sp_status = "Type the .meta file's path in the File box (Input tab), then click Open meta file.".into();
            return;
        };
        match std::fs::read_to_string(path) {
            Ok(text) => {
                for p in muxer::meta_input_paths(&text) {
                    if !self.sp_mux_inputs.iter().any(|i| i.path == p) {
                        self.add_mux_input(p);
                    }
                }
                self.mx_after_inputs_changed();
                self.mx.settings.meta_auto = false;
                self.mx.settings.meta_text = text;
                self.sp_status = format!("Opened {} (the meta text is used as written; tick \"Build the meta file\" to rebuild it).", path.display());
            }
            Err(e) => self.sp_status = format!("Could not read {}: {}", path.display(), e),
        }
    }

    /// BDMV folder -> ISO: hand the folder to DiscCraft, which builds and burns the ISO.
    fn mx_build_iso(&mut self) {
        let f = self.mx.iso.folder.trim().trim_matches('"').to_string();
        let bdmv = Path::new(&f).join("BDMV");
        if f.is_empty() || !bdmv.is_dir() {
            self.mx.iso.status = "Choose the folder that contains BDMV (Browse...).".into();
            return;
        }
        let out = if self.mx.iso.output.trim().is_empty() {
            format!("{}.iso", f.trim_end_matches(['\\', '/']))
        } else {
            self.mx.iso.output.trim().to_string()
        };
        self.mx.iso.output = out.clone();
        let (disc, sectors, layers) = muxer::DISC_TYPES[self.mx.iso.disc.min(muxer::DISC_TYPES.len() - 1)];
        let sheet = serde_json::json!({
            "format": "chimeracrafthd-disccraft-handoff",
            "version": 1,
            "created_by": format!("ChimeraCraftHD {}", env!("CARGO_PKG_VERSION")),
            "action": "bdmv-to-iso",
            "bdmv_folder": f,
            "output_iso": out,
            "disc_type": disc,
            "free_sectors": sectors,
            "layers": layers,
            "layer_breaks": muxer::layer_breaks(sectors, layers),
            "disc_label": self.mx.iso.label.trim(),
        });
        let sheet_path = Path::new(&out).with_extension("disccraft.json");
        if let Err(e) = std::fs::write(&sheet_path, serde_json::to_string_pretty(&sheet).unwrap_or_default()) {
            self.mx.iso.status = format!("Could not write {}: {}", sheet_path.display(), e);
            return;
        }
        self.mx.iso.status = match bd::disccraft::find_disccraft() {
            Some(exe) => match bd::disccraft::launch(&exe, &sheet_path) {
                Ok(()) => format!("Opened DiscCraft to build {} (sheet: {}).", out, sheet_path.display()),
                Err(e) => e,
            },
            None => format!("Wrote {}. DiscCraft was not found - open that sheet from DiscCraft to build and burn the ISO.", sheet_path.display()),
        };
    }

    fn show_splitter_dialog(&mut self, ctx: &egui::Context) {
        if !self.splitter_open {
            return;
        }
        let pal = active_palette(ctx);
        if !self.mx.tsmuxer_checked {
            self.mx.tsmuxer = muxer::find_tsmuxer();
            self.mx.tsmuxer_checked = true;
        }
        self.mx_refresh_meta();
        const TABS: [&str; 7] = ["Input", "General", "Blu-ray", "Split & cut", "Subtitles", "About", "BDMV folder -> ISO"];
        const SIDE_W: f32 = 104.0;
        let mut open = true;
        let mut act_add = false;
        let mut act_add_queue = false;
        let mut act_add_typed = false;
        let mut act_join = false;
        let mut act_join_typed = false;
        let mut act_remove_input = false;
        let mut act_scan = false;
        let mut act_up = false;
        let mut act_down = false;
        let mut act_remove_track = false;
        let mut act_remove_all = false;
        let mut act_browse_out = false;
        let mut act_start = false;
        let mut act_queue_add = false;
        let mut act_save_meta = false;
        let mut act_open_meta = false;
        let mut act_iso_browse = false;
        let mut act_iso_build = false;
        let mut act_close = false;
        let mut new_sel_input: Option<usize> = None;
        let mut new_sel_track: Option<(usize, usize)> = None;
        let border = Stroke::new(1.0, pal.border);

        egui::Window::new("ChimeraCraftHD Muxer")
            .id(egui::Id::new("muxer_window"))
            .open(&mut open)
            // A fixed size that always fits on screen, so nothing inside
            // can push the window (and its buttons) past the edges.
            .fixed_size(Vec2::new(
                (ctx.screen_rect().width() - 40.0).clamp(640.0, 980.0),
                (ctx.screen_rect().height() - 80.0).clamp(480.0, 720.0),
            ))
            .default_pos(egui::pos2(
                ctx.screen_rect().center().x - (ctx.screen_rect().width() - 40.0).clamp(640.0, 980.0) / 2.0,
                40.0,
            ))
            .show(ctx, |ui| {
                let iso_tab = self.mx.tab == 6;
                // ---- tabs ----
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (i, name) in TABS.iter().enumerate() {
                        let sel = self.mx.tab == i;
                        let b = egui::Button::new(egui::RichText::new(*name).size(12.0).color(pal.text))
                            .fill(if sel { pal.selected_bg } else { pal.button_bg })
                            .stroke(Stroke::new(1.0, if sel { pal.focus_border } else { pal.border }));
                        if ui.add(b).clicked() {
                            self.mx.tab = i;
                        }
                    }
                });
                let lower_h = if iso_tab { 64.0 } else { 64.0 + 78.0 + 168.0 };
                let body_h = (ui.available_height() - lower_h).max(180.0);
                egui::Frame::none()
                    .stroke(border)
                    .rounding(3.0)
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(body_h);
                        ui.set_max_height(body_h);
                        egui::ScrollArea::vertical()
                            .id_source("mx_body")
                            .auto_shrink([false, false])
                            .show(ui, |ui| match self.mx.tab {
                                0 => {
                                    // ---- Input tab ----
                                    ui.label(egui::RichText::new("Input files:").color(pal.text));
                                    ui.horizontal_top(|ui| {
                                        let list_w = (ui.available_width() - SIDE_W - 14.0).max(240.0);
                                        egui::Frame::none().stroke(border).fill(pal.panel).inner_margin(egui::Margin::same(4.0)).show(ui, |ui| {
                                            ui.set_width(list_w - 8.0);
                                            ui.set_height(96.0);
                                            let ui = &mut ui.child_ui(ui.max_rect(), egui::Layout::top_down(egui::Align::Min));
                                            egui::ScrollArea::vertical().id_source("mx_inputs").auto_shrink([false, false]).show(ui, |ui| {
                                                if self.sp_mux_inputs.is_empty() {
                                                    ui.label(egui::RichText::new("Click add to choose files, or drag files onto this window.").size(11.0).color(pal.muted));
                                                }
                                                for (i, input) in self.sp_mux_inputs.iter().enumerate() {
                                                    let mut meta: Vec<String> = Vec::new();
                                                    if input.duration_secs > 0.0 {
                                                        meta.push(fmt_clock(input.duration_secs));
                                                    }
                                                    if input.size_bytes > 0 {
                                                        meta.push(fmt_bytes(input.size_bytes));
                                                    }
                                                    let text = if meta.is_empty() { input.path.clone() } else { format!("{}    ({})", input.path, meta.join(", ")) };
                                                    if ui.selectable_label(self.mx.sel_input == Some(i), egui::RichText::new(text).size(11.5)).clicked() {
                                                        new_sel_input = Some(i);
                                                    }
                                                    if !input.error.is_empty() {
                                                        ui.label(egui::RichText::new(format!("    {}", input.error)).size(10.5).color(pal.link));
                                                    }
                                                    if i == 0 {
                                                        for p in &self.sp_join_files {
                                                            ui.label(egui::RichText::new(format!("    + {}", p)).size(11.0).color(pal.muted));
                                                        }
                                                    }
                                                }
                                            });
                                        });
                                        ui.vertical(|ui| {
                                            ui.set_width(SIDE_W);
                                            let has = !self.sp_mux_inputs.is_empty();
                                            act_add |= side_button(ui, "add", true, SIDE_W).clicked();
                                            act_add_queue |= side_button(ui, "add from queue", !self.jobs.is_empty(), SIDE_W).clicked();
                                            act_join |= side_button(ui, "join", has, SIDE_W).clicked();
                                            ui.add_space(6.0);
                                            act_remove_input |= side_button(ui, "remove", self.mx.sel_input.is_some(), SIDE_W).clicked();
                                            act_scan |= side_button(ui, "scan tracks", has, SIDE_W).clicked();
                                        });
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label("File:");
                                        ui.add(egui::TextEdit::singleline(&mut self.sp_mux_input).desired_width((ui.available_width() - 2.0 * (SIDE_W * 0.5) - 20.0).max(160.0)).hint_text("Type or paste a file path"));
                                        act_add_typed |= ui.add_sized([SIDE_W * 0.5, 20.0], egui::Button::new("add")).clicked();
                                        act_join_typed |= ui.add_sized([SIDE_W * 0.5, 20.0], egui::Button::new("join")).clicked();
                                    });
                                    ui.add_space(4.0);
                                    ui.label(egui::RichText::new("Tracks:").color(pal.text));
                                    ui.horizontal_top(|ui| {
                                        let table_w = (ui.available_width() - SIDE_W - 14.0).max(300.0);
                                        egui::Frame::none().stroke(border).fill(pal.panel).inner_margin(egui::Margin::same(4.0)).show(ui, |ui| {
                                            let w = table_w - 8.0;
                                            ui.set_width(w);
                                            ui.set_height(138.0);
                                            let ui = &mut ui.child_ui(ui.max_rect(), egui::Layout::top_down(egui::Align::Min));
                                            let cols = [24.0, (w - 24.0) * 0.30, (w - 24.0) * 0.14, (w - 24.0) * 0.08];
                                            let info_w = (w - cols.iter().sum::<f32>() - 8.0).max(60.0);
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 0.0;
                                                table_cell(ui, cols[0], "", pal.muted, pal.header_bg, true);
                                                table_cell(ui, cols[1], "source file", pal.muted, pal.header_bg, true);
                                                table_cell(ui, cols[2], "codec", pal.muted, pal.header_bg, true);
                                                table_cell(ui, cols[3], "lang", pal.muted, pal.header_bg, true);
                                                table_cell(ui, info_w, "track info", pal.muted, pal.header_bg, true);
                                            });
                                            egui::ScrollArea::vertical().id_source("mx_tracks").auto_shrink([false, false]).show(ui, |ui| {
                                                let sel_track = self.mx.sel_track;
                                                for (i, input) in self.sp_mux_inputs.iter_mut().enumerate() {
                                                    let name = file_name(&input.path);
                                                    for (j, st) in input.streams.iter_mut().enumerate() {
                                                        let selected = sel_track == Some((i, j));
                                                        let fill = if selected { pal.selected_bg } else { Color32::TRANSPARENT };
                                                        let color = if st.selected { pal.text } else { pal.muted };
                                                        ui.horizontal(|ui| {
                                                            ui.spacing_mut().item_spacing.x = 0.0;
                                                            ui.allocate_ui(Vec2::new(cols[0], 18.0), |ui| {
                                                                ui.checkbox(&mut st.selected, "");
                                                            });
                                                            let mut clicked = false;
                                                            clicked |= table_cell(ui, cols[1], &name, color, fill, false).clicked();
                                                            clicked |= table_cell(ui, cols[2], &st.codec, color, fill, false).clicked();
                                                            clicked |= table_cell(ui, cols[3], &st.language, color, fill, false).clicked();
                                                            clicked |= table_cell(ui, info_w, &media_stream_label(st), color, fill, false).clicked();
                                                            if clicked {
                                                                new_sel_track = Some((i, j));
                                                            }
                                                        });
                                                    }
                                                }
                                            });
                                        });
                                        ui.vertical(|ui| {
                                            ui.set_width(SIDE_W);
                                            let has = self.mx.sel_track.is_some();
                                            act_up |= side_button(ui, "up", has, SIDE_W).clicked();
                                            act_down |= side_button(ui, "down", has, SIDE_W).clicked();
                                            ui.add_space(6.0);
                                            act_remove_track |= side_button(ui, "remove", has, SIDE_W).clicked();
                                            act_remove_all |= side_button(ui, "remove all", !self.sp_mux_inputs.is_empty(), SIDE_W).clicked();
                                        });
                                    });
                                    group_box(ui, "General track options", &pal, |ui| {
                                        match self.mx.sel_track {
                                            Some((i, j)) if i < self.sp_mux_inputs.len() && j < self.sp_mux_inputs[i].streams.len() => {
                                                let st = &mut self.sp_mux_inputs[i].streams[j];
                                                ui.horizontal(|ui| {
                                                    ui.label("Language:");
                                                    ui.add(egui::TextEdit::singleline(&mut st.language).desired_width(50.0));
                                                    ui.add_space(12.0);
                                                    ui.label("Delay, ms:");
                                                    ui.add(egui::DragValue::new(&mut st.delay_ms).clamp_range(-600000..=600000).speed(10.0));
                                                    ui.add_space(12.0);
                                                    ui.label(egui::RichText::new(media_stream_label(st)).size(11.0).color(pal.muted));
                                                });
                                            }
                                            _ => {
                                                ui.label(egui::RichText::new("Click a track to change its language or delay. Untick a track to leave it out.").size(11.0).color(pal.muted));
                                            }
                                        }
                                    });
                                }
                                1 => {
                                    // ---- General tab ----
                                    let s = &mut self.mx.settings;
                                    ui.columns(2, |cols| {
                                        group_box(&mut cols[0], "Bitrate", &pal, |ui| {
                                            ui.radio_value(&mut s.bitrate, muxer::BitrateMode::Vbr, "Mux VBR");
                                            ui.radio_value(&mut s.bitrate, muxer::BitrateMode::RestrictedVbr, "Restricted VBR");
                                            let restricted = s.bitrate == muxer::BitrateMode::RestrictedVbr;
                                            ui.add_enabled_ui(restricted, |ui| {
                                                labeled_number(ui, "Max bitrate, kbps", &mut s.max_kbps, 0.0..=200000.0);
                                                labeled_number(ui, "Min bitrate, kbps", &mut s.min_kbps, 0.0..=200000.0);
                                            });
                                            ui.radio_value(&mut s.bitrate, muxer::BitrateMode::Cbr, "Mux CBR");
                                            ui.add_enabled_ui(s.bitrate == muxer::BitrateMode::Cbr, |ui| {
                                                labeled_number(ui, "Bitrate, kbps", &mut s.cbr_kbps, 0.0..=200000.0);
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label("VBV Buffer size, ms");
                                                ui.add(egui::DragValue::new(&mut s.vbv_ms).clamp_range(1..=10000));
                                            });
                                        });
                                        group_box(&mut cols[1], "General", &pal, |ui| {
                                            ui.checkbox(&mut s.hdmv_ts, "Generate HDMV compatible TS");
                                            ui.checkbox(&mut s.open_folder_when_done, "Open the output folder when done");
                                            ui.label(egui::RichText::new("Muxing copies every track unchanged: nothing is re-encoded, so quality stays the same and it is quick.").size(11.0).color(pal.muted));
                                        });
                                    });
                                }
                                2 => {
                                    // ---- Blu-ray tab ----
                                    let total = self.sp_mux_inputs.iter().map(|i| i.duration_secs).fold(0.0f32, f32::max);
                                    let s = &mut self.mx.settings;
                                    ui.columns(2, |cols| {
                                        group_box(&mut cols[0], "Chapters", &pal, |ui| {
                                            ui.radio_value(&mut s.chapters, muxer::ChapterMode::None, "No chapters");
                                            ui.horizontal(|ui| {
                                                ui.radio_value(&mut s.chapters, muxer::ChapterMode::Every, "Insert chapter every");
                                                ui.add(egui::DragValue::new(&mut s.chapter_every_min).clamp_range(1..=600));
                                                ui.label("minutes");
                                            });
                                            ui.radio_value(&mut s.chapters, muxer::ChapterMode::Custom, "Custom chapters list");
                                            ui.label("Chapters:");
                                            if s.chapters == muxer::ChapterMode::Custom {
                                                ui.add(egui::TextEdit::multiline(&mut s.custom_chapters).desired_rows(8).desired_width(f32::INFINITY).hint_text("00:00:00.000\n00:05:00.000\n..."));
                                            } else {
                                                let times = muxer::chapter_times(s, total);
                                                egui::Frame::none().stroke(border).fill(pal.panel).inner_margin(egui::Margin::same(4.0)).show(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    egui::ScrollArea::vertical().id_source("mx_chapters").max_height(180.0).show(ui, |ui| {
                                                        if times.is_empty() {
                                                            ui.label(egui::RichText::new("(none)").color(pal.muted));
                                                        }
                                                        for t in times {
                                                            ui.label(egui::RichText::new(muxer::fmt_clock(t, true)).size(11.5));
                                                        }
                                                    });
                                                });
                                            }
                                        });
                                        group_box(&mut cols[1], "Options", &pal, |ui| {
                                            ui.checkbox(&mut s.force_v3, "Force BD-ROM V3 format");
                                            ui.horizontal(|ui| {
                                                ui.label("First MPLS file");
                                                ui.add(egui::DragValue::new(&mut s.first_mpls).clamp_range(0..=1999));
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label("First M2TS file");
                                                ui.add(egui::DragValue::new(&mut s.first_m2ts).clamp_range(0..=99999));
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label("Start mux time");
                                                ui.add(egui::TextEdit::singleline(&mut s.start_time).desired_width(110.0));
                                            });
                                            ui.label(egui::RichText::new("Chapters and these options are used for Blu-ray, AVCHD and M2TS outputs (chapters also for MKV).").size(11.0).color(pal.muted));
                                        });
                                    });
                                }
                                3 => {
                                    // ---- Split & cut tab ----
                                    let s = &mut self.mx.settings;
                                    group_box(ui, "Splitting", &pal, |ui| {
                                        ui.radio_value(&mut s.split, muxer::SplitMode::None, "No split");
                                        ui.horizontal(|ui| {
                                            ui.radio_value(&mut s.split, muxer::SplitMode::Duration, "Split by duration every");
                                            ui.add(egui::DragValue::new(&mut s.split_secs).clamp_range(1..=86400));
                                            ui.label("sec");
                                        });
                                        ui.horizontal(|ui| {
                                            ui.radio_value(&mut s.split, muxer::SplitMode::Size, "Split by size every");
                                            ui.add(egui::DragValue::new(&mut s.split_size).clamp_range(0.001..=10000.0).speed(0.05).max_decimals(3));
                                            egui::ComboBox::from_id_source("mx_split_unit").width(60.0).selected_text(if s.split_gb { "GB" } else { "MB" }).show_ui(ui, |ui| {
                                                ui.selectable_value(&mut s.split_gb, true, "GB");
                                                ui.selectable_value(&mut s.split_gb, false, "MB");
                                            });
                                        });
                                        ui.radio_value(&mut s.split, muxer::SplitMode::Chapters, "Split at chapters");
                                    });
                                    group_box(ui, "Cutting", &pal, |ui| {
                                        ui.checkbox(&mut s.cut_enabled, "Enable cutting");
                                        ui.add_enabled_ui(s.cut_enabled, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.add_sized([40.0, 18.0], egui::Label::new("Start"));
                                                ui.add(egui::TextEdit::singleline(&mut s.cut_start).desired_width(110.0));
                                                ui.label("(h:mm:ss.ms)");
                                            });
                                            ui.horizontal(|ui| {
                                                ui.add_sized([40.0, 18.0], egui::Label::new("End"));
                                                ui.add(egui::TextEdit::singleline(&mut s.cut_end).desired_width(110.0));
                                                ui.label("(h:mm:ss.ms)");
                                            });
                                        });
                                    });
                                }
                                4 => {
                                    // ---- Subtitles tab ----
                                    let s = &mut self.mx.settings;
                                    group_box(ui, "Default text based subtitles font", &pal, |ui| {
                                        egui::Grid::new("mx_sub_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                                            ui.label("Name:");
                                            ui.add(egui::TextEdit::singleline(&mut s.sub_font).desired_width(240.0));
                                            ui.end_row();
                                            ui.label("Size:");
                                            ui.add(egui::DragValue::new(&mut s.sub_size).clamp_range(8..=300));
                                            ui.end_row();
                                            ui.label("Color:");
                                            ui.add(egui::TextEdit::singleline(&mut s.sub_color).desired_width(120.0));
                                            ui.end_row();
                                            ui.label("Additional border, pixels:");
                                            ui.add(egui::DragValue::new(&mut s.sub_border).clamp_range(0..=50));
                                            ui.end_row();
                                            ui.label("Line spacing:");
                                            ui.add(egui::DragValue::new(&mut s.sub_line_spacing).clamp_range(0.5..=3.0).speed(0.05).max_decimals(2));
                                            ui.end_row();
                                            ui.label("Fade in/out animation:");
                                            egui::ComboBox::from_id_source("mx_fade").width(120.0).selected_text(s.sub_fade.clone()).show_ui(ui, |ui| {
                                                for f in ["None", "Fast", "Normal", "Slow"] {
                                                    ui.selectable_value(&mut s.sub_fade, f.to_string(), f);
                                                }
                                            });
                                            ui.end_row();
                                        });
                                    });
                                    group_box(ui, "Vertical position", &pal, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label("Bottom of screen - bottom offset, pixels:");
                                            ui.add(egui::DragValue::new(&mut s.sub_bottom).clamp_range(0..=500));
                                        });
                                    });
                                    ui.label(egui::RichText::new("These settings are used when tsMuxeR turns text (.srt) subtitles into Blu-ray picture subtitles. With ffmpeg, text subtitles are copied unchanged.").size(11.0).color(pal.muted));
                                }
                                5 => {
                                    // ---- About tab ----
                                    ui.label(egui::RichText::new("ChimeraCraftHD Muxer").size(15.0).strong().color(pal.text));
                                    ui.add_space(4.0);
                                    ui.label("Puts video, sound and subtitle tracks from several files together into one file, splits and cuts files, joins parts back together and takes files apart into their tracks. Every track is copied as it is, so nothing loses quality.");
                                    ui.add_space(6.0);
                                    ui.label(egui::RichText::new("Outputs").strong());
                                    ui.label("- TS, M2TS and MKV files, and Demux (each track to its own file): made with ffmpeg, or with tsMuxeR when it is installed.");
                                    ui.label("- Blu-ray ISO, Blu-ray folder and AVCHD folder: made with tsMuxeR. Burning is done by DiscCraft.");
                                    ui.add_space(6.0);
                                    ui.label(egui::RichText::new("On this computer").strong());
                                    ui.label(match &self.mx.tsmuxer {
                                        Some(p) => format!("- tsMuxeR: found ({})", p.display()),
                                        None => "- tsMuxeR: not found (put tsMuxeR next to ChimeraCraftHD, install it, or set TSMUXER_PATH)".to_string(),
                                    });
                                    ui.label(if self.ffmpeg_available { "- ffmpeg: found" } else { "- ffmpeg: not found (Help > Install FFmpeg)" });
                                }
                                _ => {
                                    // ---- BDMV folder -> ISO tab ----
                                    ui.label(egui::RichText::new("Turn a finished Blu-ray folder (BDMV, and CERTIFICATE if present) into a disc image, then burn it. Menus and every stream are kept exactly as they are - nothing is muxed again. ChimeraCraftHD prepares the job and DiscCraft builds and burns the ISO.").size(11.5).color(pal.muted));
                                    ui.add_space(6.0);
                                    let field_w = (ui.available_width() - 160.0 - 120.0).max(240.0);
                                    egui::Grid::new("mx_iso_grid").num_columns(3).spacing([10.0, 8.0]).show(ui, |ui| {
                                        ui.label("BDMV folder:");
                                        ui.add(egui::TextEdit::singleline(&mut self.mx.iso.folder).desired_width(field_w));
                                        act_iso_browse |= ui.add_sized([96.0, 20.0], egui::Button::new("Browse...")).clicked();
                                        ui.end_row();
                                        ui.label("Output ISO:");
                                        ui.add(egui::TextEdit::singleline(&mut self.mx.iso.output).desired_width(field_w).hint_text("next to the folder, as <folder>.iso"));
                                        ui.label("");
                                        ui.end_row();
                                        ui.label("Disc type:");
                                        let cur = muxer::DISC_TYPES[self.mx.iso.disc.min(muxer::DISC_TYPES.len() - 1)].0;
                                        egui::ComboBox::from_id_source("mx_iso_disc").width(field_w).selected_text(cur).show_ui(ui, |ui| {
                                            for (i, d) in muxer::DISC_TYPES.iter().enumerate() {
                                                ui.selectable_value(&mut self.mx.iso.disc, i, d.0);
                                            }
                                        });
                                        ui.label("");
                                        ui.end_row();
                                        ui.label("Disc label (optional):");
                                        ui.add(egui::TextEdit::singleline(&mut self.mx.iso.label).desired_width(field_w));
                                        ui.label("");
                                        ui.end_row();
                                    });
                                    let (_, sectors, layers) = muxer::DISC_TYPES[self.mx.iso.disc.min(muxer::DISC_TYPES.len() - 1)];
                                    let breaks = muxer::layer_breaks(sectors, layers);
                                    ui.label(if breaks.is_empty() {
                                        "Single-layer disc: no layer break.".to_string()
                                    } else {
                                        format!("Calculated layer break(s): {}", breaks.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(", "))
                                    });
                                    ui.add_space(6.0);
                                    act_iso_build |= ui.add_sized([220.0, 26.0], egui::Button::new("Build ISO")).clicked();
                                    if !self.mx.iso.status.is_empty() {
                                        ui.label(egui::RichText::new(&self.mx.iso.status).size(11.5));
                                    }
                                }
                            });
                    });

                if !iso_tab {
                    // ---- Output ----
                    group_box(ui, "Output", &pal, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for m in muxer::OutMode::ALL {
                                if ui.radio_value(&mut self.mx.out_mode, m, m.label()).changed() {
                                    // handled after the window (ending fix-up)
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([64.0, 20.0], egui::Label::new(self.mx.out_mode.field_label()));
                            ui.add(egui::TextEdit::singleline(&mut self.sp_output).desired_width((ui.available_width() - SIDE_W - 10.0).max(160.0)));
                            act_browse_out |= ui.add_sized([SIDE_W, 20.0], egui::Button::new("Browse")).clicked();
                        });
                    });
                    // ---- Meta file ----
                    group_box(ui, "Meta file", &pal, |ui| {
                        ui.checkbox(&mut self.mx.settings.meta_auto, "Build the meta file from the settings");
                        let auto = self.mx.settings.meta_auto;
                        egui::ScrollArea::vertical().id_source("mx_meta").max_height(104.0).show(ui, |ui| {
                            // Readable either way; editable only when the
                            // settings are not building it.
                            ui.add(
                                egui::TextEdit::multiline(&mut self.mx.settings.meta_text)
                                    .font(egui::TextStyle::Monospace)
                                    .interactive(!auto)
                                    .desired_rows(6)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    });
                }
                // ---- progress / status ----
                ui.horizontal(|ui| {
                    if self.sp_running || self.sp_progress > 0.0 {
                        ui.add(egui::ProgressBar::new(self.sp_progress).desired_width(220.0).show_percentage());
                    }
                    if !self.sp_status.is_empty() {
                        ui.label(egui::RichText::new(&self.sp_status).size(11.0).color(pal.text));
                    }
                });
                // ---- bottom bar ----
                ui.horizontal(|ui| {
                    let (native, english) = i18n::language_name(&self.gui_lang);
                    let lang_label = if native == english { english.to_string() } else { format!("{} ({})", native, english) };
                    ui.menu_button(format!("{}  \u{25BE}", lang_label), |ui| self.language_picker(ui));
                    ui.add_space(16.0);
                    let busy = self.sp_running;
                    if !iso_tab {
                        act_start |= ui.add_enabled(!busy, egui::Button::new("Start muxing").min_size(Vec2::new(120.0, 22.0))).clicked();
                    }
                    if !iso_tab {
                        act_queue_add |= ui.add(egui::Button::new("Add to queue").min_size(Vec2::new(96.0, 22.0))).clicked();
                    }
                    if ui.add(egui::Button::new(format!("Queue ({})...", self.mx.queue.len())).min_size(Vec2::new(86.0, 22.0))).clicked() {
                        self.mx.queue_open = !self.mx.queue_open;
                    }
                    if !iso_tab {
                        act_scan |= ui.add_enabled(!self.sp_mux_inputs.is_empty(), egui::Button::new("Scan").min_size(Vec2::new(64.0, 22.0))).clicked();
                        act_save_meta |= ui.add(egui::Button::new("Save meta file").min_size(Vec2::new(110.0, 22.0))).clicked();
                        act_open_meta |= ui.add(egui::Button::new("Open meta file").min_size(Vec2::new(110.0, 22.0))).clicked();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        act_close |= ui.add(egui::Button::new("Close").min_size(Vec2::new(64.0, 22.0))).clicked();
                    });
                });
            });

        // ---- the Muxer queue ----
        if self.mx.queue_open {
            let mut qopen = true;
            let mut remove_q: Option<usize> = None;
            let mut clear_q = false;
            let mut run_q = false;
            egui::Window::new("Muxer queue")
                .open(&mut qopen)
                .default_size(Vec2::new(520.0, 260.0))
                .resizable(true)
                .show(ctx, |ui| {
                    if self.mx.queue.is_empty() {
                        ui.label(egui::RichText::new("Nothing queued. Set up a mux and click Add to queue; Start muxing then runs the queue in order.").size(11.0).color(pal.muted));
                    }
                    for (i, t) in self.mx.queue.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}. {}", i + 1, t.label()));
                            if ui.small_button("remove").clicked() {
                                remove_q = Some(i);
                            }
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        run_q |= ui.add_enabled(!self.mx.queue.is_empty() && !self.sp_running, egui::Button::new("Run queue")).clicked();
                        clear_q |= ui.add_enabled(!self.mx.queue.is_empty(), egui::Button::new("Clear")).clicked();
                    });
                });
            if let Some(i) = remove_q {
                self.mx.queue.remove(i);
            }
            if clear_q {
                self.mx.queue.clear();
            }
            if run_q {
                self.mx_start();
            }
            self.mx.queue_open = qopen;
        }

        // ---- actions ----
        if let Some(i) = new_sel_input {
            self.mx.sel_input = Some(i);
        }
        if let Some(t) = new_sel_track {
            self.mx.sel_track = Some(t);
        }
        if act_add {
            self.open_browse(4);
        }
        if act_add_queue {
            self.add_mux_from_queue();
            self.mx_after_inputs_changed();
        }
        if act_add_typed {
            let p = self.sp_mux_input.trim().trim_matches('"').to_string();
            if !p.is_empty() {
                self.add_mux_input(p);
                self.sp_mux_input.clear();
                self.mx_after_inputs_changed();
            }
        }
        if act_join {
            self.open_browse(6);
        }
        if act_join_typed {
            let p = self.sp_mux_input.clone();
            self.mx_join_file(p);
            self.sp_mux_input.clear();
        }
        if act_remove_input {
            if let Some(i) = self.mx.sel_input.take() {
                if i < self.sp_mux_inputs.len() {
                    self.sp_mux_inputs.remove(i);
                    if i == 0 {
                        self.sp_join_files.clear();
                    }
                }
                self.mx_after_inputs_changed();
            }
        }
        if act_scan {
            for i in 0..self.sp_mux_inputs.len() {
                self.probe_mux_input(i);
            }
        }
        if let Some((i, j)) = self.mx.sel_track {
            if i < self.sp_mux_inputs.len() && j < self.sp_mux_inputs[i].streams.len() {
                let n = self.sp_mux_inputs[i].streams.len();
                if act_up && j > 0 {
                    self.sp_mux_inputs[i].streams.swap(j, j - 1);
                    self.mx.sel_track = Some((i, j - 1));
                } else if act_down && j + 1 < n {
                    self.sp_mux_inputs[i].streams.swap(j, j + 1);
                    self.mx.sel_track = Some((i, j + 1));
                } else if act_remove_track {
                    self.sp_mux_inputs[i].streams.remove(j);
                    self.mx.sel_track = None;
                }
            }
        }
        if act_remove_all {
            self.sp_mux_inputs.clear();
            self.sp_join_files.clear();
            self.mx.sel_input = None;
            self.mx.sel_track = None;
        }
        if act_browse_out {
            self.open_browse(5);
        }
        if act_iso_browse {
            self.open_browse(7);
        }
        if act_iso_build {
            self.mx_build_iso();
        }
        if act_save_meta {
            self.mx_save_meta();
        }
        if act_open_meta {
            self.mx_open_meta();
        }
        if act_queue_add {
            match self.mx_build_task() {
                Ok(task) => {
                    self.sp_status = format!("Added to the queue: {}", task.label());
                    self.mx.queue.push(task);
                }
                Err(e) => self.sp_status = e,
            }
        }
        if act_start {
            self.mx_start();
        }
        self.mx_fix_output_ext();
        self.splitter_open = open && !act_close;
    }
}

/// Small container-choice combo that rewrites the output file's ending
/// (MP4 / MKV / MTS / M2TS / MPG / MOV) for muxed results.
fn container_combo(ui: &mut egui::Ui, output: &mut String, id: &str) {
    let choices: [(&str, &str); 6] = [
        ("MP4", "mp4"),
        ("MKV", "mkv"),
        ("MTS (camera)", "mts"),
        ("M2TS", "m2ts"),
        ("MPG", "mpg"),
        ("MOV", "mov"),
    ];
    let cur_ext = path_ext_lower(output);
    let cur_label = choices
        .iter()
        .find(|(_, e)| *e == cur_ext)
        .map(|(l, _)| *l)
        .unwrap_or("File type");
    let mut chosen: Option<&'static str> = None;
    egui::ComboBox::from_id_source(id)
        .selected_text(cur_label)
        .width(175.0)
        .show_ui(ui, |ui| {
            for (label, ext) in choices {
                if ui.selectable_label(cur_ext == ext, label).clicked() {
                    chosen = Some(ext);
                }
            }
        });
    if let Some(ext) = chosen {
        if !output.trim().is_empty() {
            *output = Path::new(output.as_str())
                .with_extension(ext)
                .to_string_lossy()
                .to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The preview follows the encode position and never seeks past the end.
    #[test]
    fn preview_seeks_to_the_encode_position() {
        assert_eq!(preview_seek_secs(0.0, 0.5), 0.0);
        assert!((preview_seek_secs(120.0, 0.25) - 30.0).abs() < 1e-4);
        assert!((preview_seek_secs(120.0, 1.0) - 119.5).abs() < 1e-4);
        assert!((preview_seek_secs(120.0, 2.0) - 119.5).abs() < 1e-4);
        let pv = EncodePreview::default();
        assert_eq!(preview_caption(&pv, 0.42), "Preview  42%");
    }

    /// The program picture becomes real Windows icons at both sizes.
    #[cfg(target_os = "windows")]
    #[test]
    fn windows_icons_load() {
        let (big, small) = win_icon::loaded();
        assert!(big != 0 && small != 0, "icons failed: {big} {small}");
    }

    fn job(format: &str, quality: &str, acodec: &str, ach: &str, abr: u32, asr: u32, vbr: u32) -> Job {
        Job {
            source: "in.mp4".into(),
            format: format.into(),
            preset: "test".into(),
            output: "out.bin".into(),
            status: "Ready".into(),
            width: 1920,
            height: 1080,
            fps: "25 fps".into(),
            bitrate_kbps: vbr,
            export_video: true,
            export_audio: true,
            quality: quality.into(),
            audio_codec: acodec.into(),
            audio_channels: ach.into(),
            audio_bitrate_kbps: abr,
            audio_sample_rate: asr,
            split_mode: "Single file (no split)".into(),
            split_disc: "DVD-9 (8.5 GB)".into(),
            split_parts: 2,
            split_seconds: 0.0,
            authoring_export: "None".into(),
            use_gpu: false,
            gpu_engine: "Auto".into(),
        }
    }

    fn joined(args: &[String]) -> String {
        args.join(" ")
    }

    /// A reader that dribbles out a few bytes at a time, so a
    /// progress segment straddles read chunks (as a real pipe does).
    struct DribbleReader {
        data: Vec<u8>,
        pos: usize,
    }
    impl std::io::Read for DribbleReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let n = (self.data.len() - self.pos).min(buf.len()).min(5);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn ffmpeg_progress_arrives_on_carriage_returns() {
        // Regression test for the frozen progress bar: ffmpeg's
        // stats line ends with '\r', and a reader waiting for '\n'
        // (BufRead::lines) reported nothing until the encode ended.
        let input = "frame=   25 time=00:00:01.00 bitrate=1000k\r\
                     frame=   50 time=00:00:02.00 bitrate=1000k\r\
                     out_time_us=3000000\nprogress=continue\n";
        let mut seen_secs: Vec<f32> = Vec::new();
        let mut durations: Vec<f32> = Vec::new();
        let reader = DribbleReader {
            data: input.as_bytes().to_vec(),
            pos: 0,
        };
        let kept_going = pump_ffmpeg_progress(reader, &mut |segment| {
            if let Some(s) = ffmpeg_segment_secs(segment) {
                seen_secs.push(s);
            }
            if let Some(d) = ffmpeg_segment_duration(segment) {
                durations.push(d);
            }
            true
        });
        assert!(kept_going);
        assert_eq!(seen_secs, vec![1.0, 2.0, 3.0]);
        assert!(durations.is_empty());
    }

    #[test]
    fn ffmpeg_progress_parsers_read_both_report_styles() {
        // -progress block values are microseconds even when the
        // key says "ms".
        assert_eq!(ffmpeg_segment_secs("out_time_us=1500000"), Some(1.5));
        assert_eq!(ffmpeg_segment_secs("out_time_ms=2500000"), Some(2.5));
        // Stats line: the last time= in a piece is the newest.
        assert_eq!(
            ffmpeg_segment_secs("frame=1 time=00:00:01.00  time=00:01:00.50 bitrate=x"),
            Some(60.5)
        );
        assert_eq!(ffmpeg_segment_secs("no progress here"), None);
        // Length from ffmpeg's own header, for when no probe ran.
        assert_eq!(
            ffmpeg_segment_duration("  Duration: 01:02:03.25, start: 0.000000, bitrate: 1 kb/s"),
            Some(3723.25)
        );
        assert_eq!(ffmpeg_segment_duration("Stream #0:0: Video: h264"), None);
    }

    #[test]
    fn real_encode_clock_advances_and_bar_never_rewinds() {
        // Regression test: in a real (ffmpeg) encode the elapsed
        // clock used to stay at zero, and a stray lower report
        // could rewind the bar.
        let mut app = App::new(None, false, false, false, false, false, false, false, false, false, false);
        let mut j = job("H.264", "Target Bitrate (1-Pass)", "AAC", "Stereo (2.0)", 256, 48000, 8000);
        j.status = "Encoding".into();
        app.jobs = vec![j];
        app.selected_job = Some(0);
        app.current = Some(0);
        app.simulated = false;
        app.queue_running = true;
        let (tx, rx) = mpsc::channel();
        app.rx = Some(rx);
        tx.send(EncodeMsg::Progress(0.4)).unwrap();
        tx.send(EncodeMsg::Progress(0.3)).unwrap(); // stray lower report
        app.tick_encoding(0.5);
        assert!((app.elapsed - 0.5).abs() < 0.001, "elapsed {}", app.elapsed);
        assert!((app.progress - 0.4).abs() < 0.001, "progress {}", app.progress);
        tx.send(EncodeMsg::Progress(0.9)).unwrap();
        app.tick_encoding(0.25);
        assert!((app.elapsed - 0.75).abs() < 0.001, "elapsed {}", app.elapsed);
        assert!((app.progress - 0.9).abs() < 0.001, "progress {}", app.progress);
        // Paused: neither clock nor bar moves.
        app.paused = true;
        app.tick_encoding(1.0);
        assert!((app.elapsed - 0.75).abs() < 0.001);
    }

    #[test]
    fn splash_stays_up_long_enough_and_uses_the_picture() {
        assert!(SPLASH_TOTAL > 2.0, "the splash should stay up long enough to watch");
        let (rgba, w, h) = splash_logo_pixels().expect("the splash picture should decode");
        assert!(w > 0 && h > 0);
        assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
    }

    #[test]
    fn attached_logo_decodes() {
        let (rgba, w, h) = logo_pixels().expect("the attached picture should decode");
        assert!(w > 0 && h > 0);
        assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
    }

    #[test]
    fn blu_ray_uses_h264_mpegts_and_caps_bitrate() {
        let j = job("Blu-ray", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000, 90000);
        let a = joined(&build_ffmpeg_args(&j, "out.m2ts", 0, ""));
        assert!(a.contains("libx264"), "{}", a);
        assert!(a.contains("-b:v 40000k"), "{}", a);
        assert!(a.contains("mpegts"), "{}", a);
        assert!(a.contains("ac3"), "{}", a);
        assert!(a.contains("-ac 6"), "{}", a);
        assert!(a.contains("640k"), "{}", a);
    }

    #[test]
    fn dvd_caps_bitrate_and_forces_48khz() {
        let mut j = job("MPEG-2 DVD", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 448, 96000, 20000);
        j.width = 720;
        j.height = 576;
        let a = joined(&build_ffmpeg_args(&j, "out.mpg", 0, ""));
        assert!(a.contains("mpeg2video"), "{}", a);
        assert!(a.contains("8000k"), "{}", a);
        assert!(a.contains("scale=720:576"), "{}", a);
        assert!(a.contains("-ar 48000"), "{}", a);
    }

    #[test]
    fn lossless_multichannel_has_no_audio_bitrate() {
        let j = job("FLAC Audio (Lossless)", "Highest Quality (VBR)", "FLAC Lossless", "5.1 Surround", 0, 96000, 8000);
        let a = joined(&build_ffmpeg_args(&j, "out.flac", 0, ""));
        assert!(a.contains("flac"), "{}", a);
        assert!(a.contains("-ac 6"), "{}", a);
        assert!(a.contains("96000"), "{}", a);
        assert!(!a.contains("-b:a"), "{}", a);
        assert!(a.contains("-vn"), "{}", a);
    }

    #[test]
    fn two_pass_args_silent_first_pass() {
        let j = job("Blu-ray", "Target Bitrate (2-Pass)", "LPCM Lossless (Blu-ray)", "5.1 Surround", 0, 48000, 40000);
        let a1 = joined(&build_ffmpeg_args(&j, "out.m2ts", 1, "log"));
        assert!(a1.contains("-pass 1"), "{}", a1);
        assert!(a1.contains("null"), "{}", a1);
        assert!(a1.contains("-an"), "{}", a1);
        let a2 = joined(&build_ffmpeg_args(&j, "out.m2ts", 2, "log"));
        assert!(a2.contains("-pass 2"), "{}", a2);
        // Blu-ray PCM in an .m2ts must be pcm_bluray: generic
        // pcm_s24le is refused by the muxer or written unplayably.
        assert!(a2.contains("pcm_bluray"), "{}", a2);
        assert!(!a2.contains("pcm_s24le"), "{}", a2);
    }

    #[test]
    fn gpu_pick_prefers_nvenc_and_honours_the_chosen_family() {
        let avail: Vec<String> = [
            "h264_qsv",
            "h264_nvenc",
            "hevc_nvenc",
            "av1_amf",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        // Auto: NVIDIA first.
        assert_eq!(
            pick_gpu_encoder("libx264", "Auto", &avail).as_deref(),
            Some("h264_nvenc")
        );
        // Explicit choices are honoured...
        assert_eq!(
            pick_gpu_encoder("libx264", "Intel (Quick Sync)", &avail).as_deref(),
            Some("h264_qsv")
        );
        assert_eq!(
            pick_gpu_encoder("libaom-av1", "AMD (AMF)", &avail).as_deref(),
            Some("av1_amf")
        );
        // ...and never silently substituted with another family.
        assert_eq!(pick_gpu_encoder("libx264", "AMD (AMF)", &avail), None);
        // Formats without a hardware encoder stay on the processor.
        assert_eq!(pick_gpu_encoder("mpeg2video", "Auto", &avail), None);
        assert_eq!(pick_gpu_encoder("libx264", "Auto", &[]), None);
    }

    #[test]
    fn gpu_hw_encoder_listing_is_parsed() {
        let listing = " V..... libx264              libx264 H.264\n \
                       V....D h264_nvenc           NVIDIA NVENC\n \
                       V..... hevc_qsv             Intel QSV\n \
                       A....D aac                  AAC\n";
        let found = parse_hw_encoders(listing);
        assert_eq!(found, vec!["h264_nvenc".to_string(), "hevc_qsv".to_string()]);
    }

    #[test]
    fn gpu_nvenc_uses_constant_quality_or_target_bitrate() {
        let mut j = job("H.264", "High Quality (VBR)", "AAC", "Stereo (2.0)", 256, 48000, 8000);
        j.use_gpu = true;
        let a = joined(&build_ffmpeg_args_gpu(&j, "out.mp4", 0, "", Some("h264_nvenc")));
        assert!(a.contains("-c:v h264_nvenc"), "{}", a);
        assert!(a.contains("-cq 16"), "{}", a);
        assert!(a.contains("-preset p5"), "{}", a);
        assert!(!a.contains("libx264"), "{}", a);

        j.quality = "Target Bitrate (1-Pass)".into();
        let a = joined(&build_ffmpeg_args_gpu(&j, "out.mp4", 0, "", Some("h264_nvenc")));
        assert!(a.contains("-b:v 8000k"), "{}", a);
        assert!(!a.contains("-cq"), "{}", a);
    }

    #[test]
    fn gpu_qsv_uses_global_quality_and_two_pass_choice_is_single_pass() {
        let mut j = job("H.264", "Target Bitrate (2-Pass)", "AAC", "Stereo (2.0)", 256, 48000, 8000);
        j.use_gpu = true;
        // A two-pass choice on the graphics card is a single pass at
        // the target bitrate: no -pass bookkeeping is emitted.
        let a = joined(&build_ffmpeg_args_gpu(&j, "out.mp4", 0, "", Some("h264_qsv")));
        assert!(a.contains("-c:v h264_qsv"), "{}", a);
        assert!(a.contains("-b:v 8000k"), "{}", a);
        assert!(!a.contains("-pass"), "{}", a);

        j.quality = "High Quality (VBR)".into();
        let a = joined(&build_ffmpeg_args_gpu(&j, "out.mp4", 0, "", Some("h264_qsv")));
        assert!(a.contains("-global_quality 16"), "{}", a);
    }

    #[test]
    fn gpu_off_keeps_the_processor_encoder() {
        // The test helper job has GPU off; the plain builder must
        // never pick a hardware encoder on its own.
        let j = job("H.264", "High Quality (VBR)", "AAC", "Stereo (2.0)", 256, 48000, 8000);
        assert!(!j.use_gpu);
        let a = joined(&build_ffmpeg_args(&j, "out.mp4", 0, ""));
        assert!(a.contains("libx264"), "{}", a);
        assert!(!a.contains("_nvenc"), "{}", a);
    }

    #[test]
    fn blu_ray_pcm_is_pcm_bluray_and_hfr_gets_level_42() {
        // The Doctor Who test file: 1080p50 with stereo sound, encoded
        // to Blu-ray with lossless PCM sound.
        let mut j = job("Blu-ray", "Target Bitrate (1-Pass)", "LPCM Lossless (Blu-ray)", "5.1 Surround", 0, 48000, 25000);
        let a = joined(&build_ffmpeg_args(&j, "out.m2ts", 0, ""));
        assert!(a.contains("-c:a pcm_bluray"), "{}", a);
        assert!(a.contains("-level 4.1"), "25 fps stays Level 4.1: {}", a);
        // Kept at its own 50 fps rate, 1080p needs Level 4.2.
        j.fps = "50 fps".into();
        let a50 = joined(&build_ffmpeg_args(&j, "out.m2ts", 0, ""));
        assert!(a50.contains("-level 4.2"), "50 fps 1080p needs Level 4.2: {}", a50);
        assert!(a50.contains("pcm_bluray"), "{}", a50);
    }

    #[test]
    fn authoring_audio_file_keeps_plain_pcm() {
        // The separate audio file of an authoring export is a .wav:
        // plain PCM belongs there, not Blu-ray PCM.
        let mut j = job("Blu-ray", "Target Bitrate (2-Pass)", "LPCM Lossless (Blu-ray)", "5.1 Surround", 0, 48000, 25000);
        j.export_video = false;
        let a = joined(&build_ffmpeg_args(&j, "out_audio.wav", 0, ""));
        assert!(a.contains("-c:a pcm_s24le"), "{}", a);
        assert!(!a.contains("pcm_bluray"), "{}", a);
    }

    #[test]
    fn uhd_uses_hevc_main10_and_extensions_match() {
        let j = job("Blu-ray UHD 4K", "Target Bitrate (1-Pass)", "TrueHD Lossless (copy from source)", "7.1 Surround", 0, 48000, 80000);
        let a = joined(&build_ffmpeg_args(&j, "out.m2ts", 0, ""));
        assert!(a.contains("libx265"), "{}", a);
        assert!(a.contains("yuv420p10le"), "{}", a);
        assert!(a.contains("-c:a copy"), "{}", a);
        assert_eq!(format_ext("Blu-ray UHD 4K"), "m2ts");
        assert_eq!(format_ext("WebM (VP9)"), "webm");
        assert_eq!(format_ext("Apple ProRes"), "mov");
        assert_eq!(format_ext("MPEG-2 DVD"), "mpg");
        assert_eq!(format_ext("FLAC Audio (Lossless)"), "flac");
    }

    #[test]
    fn atmos_streaming_uses_eac3_joc_layout_and_bitrate() {
        let j = job("Atmos MP4 (E-AC-3 JOC)", "Target Bitrate (1-Pass)", "Dolby Atmos (E-AC-3 JOC)", "Atmos 5.1.4", 768, 48000, 12000);
        let a = joined(&build_ffmpeg_args(&j, "out.mp4", 0, ""));
        assert!(a.contains("-c:a eac3"), "{}", a);
        assert!(a.contains("-channel_layout 5.1.4"), "{}", a);
        assert!(a.contains("-ar 48000"), "{}", a);
        assert!(a.contains("-b:a 768k"), "{}", a);
        assert_eq!(format_ext("Atmos MP4 (E-AC-3 JOC)"), "mp4");
        assert_eq!(channel_count("Atmos 7.1.4"), 8);
        assert!(!audio_is_lossless("Dolby Atmos (E-AC-3 JOC)"));
    }

    #[test]
    fn atmos_truehd_copies_audio_unchanged_to_mkv() {
        let j = job("Atmos MKV (TrueHD)", "Target Bitrate (2-Pass)", "Dolby Atmos (TrueHD, copy from source)", "Atmos 7.1.4", 0, 48000, 25000);
        let a = joined(&build_ffmpeg_args(&j, "out.mkv", 0, ""));
        assert!(a.contains("-c:a copy"), "{}", a);
        assert!(!a.contains("-b:a"), "{}", a);
        assert_eq!(format_ext("Atmos MKV (TrueHD)"), "mkv");
        let (codec, ch, abr, _rate) = default_audio_for_format("Atmos MKV (TrueHD)");
        assert_eq!(codec, "Dolby Atmos (TrueHD, copy from source)");
        assert_eq!(ch, "Atmos 7.1.4");
        assert_eq!(abr, 0);
    }

    #[test]
    fn path_mapping_longest_prefix_scope_and_boundary() {
        let rules = vec![
            PathMapping { from: r"D:\".into(), to: r"E:\Moved".into(), scope: "Source and output".into(), enabled: true },
            PathMapping { from: r"D:\bbctomb".into(), to: r"D:\Videos".into(), scope: "Source and output".into(), enabled: true },
            PathMapping { from: r"C:\Out".into(), to: r"D:\Rendered".into(), scope: "Output files only".into(), enabled: true },
            PathMapping { from: r"D:\off".into(), to: r"D:\on".into(), scope: "Source and output".into(), enabled: false },
        ];
        // Longest matching From wins for sources and outputs.
        assert_eq!(map_path_with_rules(r"D:\bbctomb\Episode 1.mp4", &rules, false), r"D:\Videos\Episode 1.mp4");
        assert_eq!(map_path_with_rules(r"D:\bbctomb\Episode 1_1.mp4", &rules, true), r"D:\Videos\Episode 1_1.mp4");
        // Output-only rule does not touch source paths.
        assert_eq!(map_path_with_rules(r"C:\Out\clip.mp4", &rules, false), r"C:\Out\clip.mp4");
        assert_eq!(map_path_with_rules(r"C:\Out\clip.mp4", &rules, true), r"D:\Rendered\clip.mp4");
        // Folder boundary: D:\bbctomb must not rewrite D:\bbctomb2 (the
        // D:\ rule does, by longest-prefix among matches).
        assert_eq!(map_path_with_rules(r"D:\bbctomb2\clip.mp4", &rules, false), r"E:\Moved\bbctomb2\clip.mp4");
        // Disabled rules are ignored.
        assert_eq!(map_path_with_rules(r"D:\off\clip.mp4", &rules, false), r"E:\Moved\off\clip.mp4");
    }

    #[test]
    fn dark_palette_is_solid_blue() {
        // The dark (OS-dark) palette is the person's deep blue
        // (panel #001c36), fully opaque, with a dark blue menu bar
        // and pale text; the light (OS-light) palette is pale blue,
        // also opaque. Blue really is blue: the blue channel leads.
        let d = dark_palette();
        assert_eq!(d.panel, Color32::from_rgb(0x00, 0x1c, 0x36), "dark panel {:?}", d.panel);
        assert_eq!(d.panel.a(), UI_ALPHA, "dark panel alpha {:?}", d.panel);
        assert_eq!(d.bg.a(), UI_ALPHA, "dark bg alpha {:?}", d.bg);
        assert_eq!(d.title_bg.a(), UI_ALPHA, "dark title alpha {:?}", d.title_bg);
        assert!(d.panel.b() > d.panel.g() && d.panel.g() > d.panel.r(), "dark panel is blue {:?}", d.panel);
        assert!(d.title_bg.b() > 20 && d.title_bg.r() < 30, "dark menu bar is dark blue {:?}", d.title_bg);
        assert!(d.menubar_text.r() > 200, "dark menu text is pale {:?}", d.menubar_text);
        let l = light_palette();
        assert_eq!(l.panel.a(), UI_ALPHA, "light panel alpha {:?}", l.panel);
        assert!(l.panel.r() > 200, "light panel is pale {:?}", l.panel);
        assert!(l.panel.b() > l.panel.r(), "light panel is pale blue {:?}", l.panel);
        assert!(l.title_bg.r() > 180, "light menu bar is pale {:?}", l.title_bg);
        assert!(l.title_text.r() < 60, "light menu text is dark {:?}", l.title_text);
    }

    #[test]
    fn blue_palettes_values_and_gold_outlines() {
        // The blue palettes below are already the exact on-screen
        // values (factor 1.0, fully opaque). The focused-panel
        // outline is the original's gold in both looks; links are
        // gold too, darkened in the light look to stay readable.
        assert_eq!(BLUE_AFTER_DARKENING, 1.0);
        let s = darkened_blue(Color32::from_rgb(100, 200, 240));
        assert_eq!((s.r(), s.g(), s.b()), (100, 200, 240));
        assert_eq!(s.a(), 255, "scaling keeps the colour's own opacity");
        let d = dark_palette();
        assert_eq!(d.panel, Color32::from_rgb(0x00, 0x1c, 0x36), "dark panel {:?}", d.panel);
        assert_eq!(d.button_bg, Color32::from_rgb(0x00, 0x14, 0x28), "dark button {:?}", d.button_bg);
        assert_eq!(d.focus_border, Color32::from_rgb(0xb8, 0x8a, 0x1e));
        assert_eq!(d.link, Color32::from_rgb(0xd9, 0xa4, 0x41));
        assert_eq!(d.text, Color32::from_rgb(0xd9, 0xe8, 0xf4));
        let l = light_palette();
        assert_eq!(l.panel, Color32::from_rgb(0xea, 0xf3, 0xfa), "light panel {:?}", l.panel);
        assert_eq!(l.focus_border, Color32::from_rgb(0xa6, 0x7c, 0x00));
    }

    #[test]
    fn ui_scale_steps_and_clamping() {
        // Scalable GUI: sizes step through the offered steps, stay
        // inside 75%..200%, and nonsense falls back to 100%.
        assert_eq!(clamp_ui_scale(1.0), 1.0);
        assert_eq!(clamp_ui_scale(0.1), 0.75);
        assert_eq!(clamp_ui_scale(9.0), 2.0);
        assert_eq!(clamp_ui_scale(f32::NAN), 1.0);
        assert_eq!(next_ui_scale_up(1.0), 1.1);
        assert_eq!(next_ui_scale_up(1.12), 1.25);
        assert_eq!(next_ui_scale_up(2.0), 2.0);
        assert_eq!(next_ui_scale_down(1.0), 0.9);
        assert_eq!(next_ui_scale_down(1.12), 1.1);
        assert_eq!(next_ui_scale_down(0.75), 0.75);
        assert!(UI_SCALE_PRESETS.contains(&1.0), "100% is a quick pick");
        assert!(UI_SCALE_PRESETS.contains(&1.5), "150% is a quick pick");
    }

    #[test]
    fn link_text_and_palette_follows_windows_theme() {
        // Gold link text like the original queue links: bright gold
        // on the dark grey look, dark gold on pale panels (bright
        // gold would vanish there).
        let d = dark_palette();
        assert_eq!(d.link, Color32::from_rgb(0xd9, 0xa4, 0x41), "dark link text {:?}", d.link);
        let l = light_palette();
        assert_eq!(l.link, Color32::from_rgb(0x7a, 0x52, 0x00), "light link text {:?}", l.link);
        assert_ne!(l.link, d.link);
        // The dark flag follows the chosen look.
        assert!(palette_for_dark(true).dark);
        assert!(!palette_for_dark(false).dark);
        // On Windows, with no preview override, the active palette
        // must match the Windows app theme in the registry.
        #[cfg(target_os = "windows")]
        if std::env::var_os("MEDIA_ENCODER_THEME").is_none() {
            if let Some(light) = windows_apps_use_light_theme() {
                let pal = active_palette(&egui::Context::default());
                assert_eq!(pal.dark, !light, "palette {:?} vs Windows light={light}", pal.dark);
            }
        }
    }

    #[test]
    fn fills_are_opaque_in_both_schemes() {
        // The retry picture showed the old 80% see-through panels
        // ghosting, so every large fill in BOTH palettes is now fully
        // opaque (UI_ALPHA = 255), while text stays fully opaque too.
        assert_eq!(UI_ALPHA, 255);
        let d = dark_palette();
        assert_eq!(d.panel.a(), UI_ALPHA, "dark panel {:?}", d.panel);
        assert_eq!(d.bg.a(), UI_ALPHA, "dark bg {:?}", d.bg);
        assert_eq!(d.button_bg.a(), UI_ALPHA, "dark button {:?}", d.button_bg);
        assert_eq!(d.title_bg.a(), UI_ALPHA, "dark title {:?}", d.title_bg);
        assert_eq!(d.text.a(), 255, "dark text stays opaque");
        // Dark buttons are darker than the panels, lighter on hover.
        assert!(d.button_bg.b() < d.panel.b(), "dark button_bg {:?}", d.button_bg);
        assert!(d.button_hover.b() > d.button_bg.b(), "dark button_hover {:?}", d.button_hover);
        assert!(d.button_active.b() > d.button_hover.b(), "dark button_active {:?}", d.button_active);
        let l = light_palette();
        assert_eq!(l.button_bg.a(), UI_ALPHA, "light button {:?}", l.button_bg);
        assert_eq!(l.panel.a(), UI_ALPHA, "light panel {:?}", l.panel);
        assert_eq!(l.title_bg.a(), UI_ALPHA, "light title {:?}", l.title_bg);
        assert_eq!(l.text.a(), 255, "light text stays opaque");
        assert!(l.button_bg.b() < l.panel.b(), "light button {:?} panel {:?}", l.button_bg, l.panel);
        // The two schemes really are different looks: dark OS = dark
        // panels, light OS = pale panels.
        assert!(d.panel.r() == 0x00 && d.panel.b() == 0x36 && l.panel.r() > 200, "dark blue {:?} vs light blue {:?}", d.panel, l.panel);
    }

    #[test]
    fn mp4_4k_estimate_is_bigger_than_1080p_and_source() {
        // A 1-hour film at 1080p / 8000 kbps + 256 kbps audio.
        let info = MediaInfo { duration_secs: 3600.0, width: 1920, height: 1080 };
        let src_size = 3600u64 * (8000 + 256) * 1000 / 8;
        let mut hd = job("H.264", "Target Bitrate (1-Pass)", "AAC", "Stereo (2.0)", 256, 48000, 8000);
        let hd_size = estimated_output_bytes(&hd, &info, src_size);
        assert_eq!(hd_size, src_size);
        // Same film taken to 4K with the bitrate scaled for the pixels
        // (as Export Settings now does): about 4x, never the same size.
        hd.width = 3840;
        hd.height = 2160;
        hd.bitrate_kbps = 32000;
        let uhd_size = estimated_output_bytes(&hd, &info, src_size);
        assert!(uhd_size > src_size * 3, "4k {} vs src {}", uhd_size, src_size);
        assert_ne!(uhd_size, src_size);
        // Quality (CRF/VBR) mode: 4K pixels cost about 4x 1080p pixels.
        let mut crf_hd = job("H.264", "High Quality (VBR)", "AAC", "Stereo (2.0)", 256, 48000, 8000);
        let crf_hd_size = estimated_output_bytes(&crf_hd, &info, src_size);
        crf_hd.width = 3840;
        crf_hd.height = 2160;
        let crf_uhd_size = estimated_output_bytes(&crf_hd, &info, src_size);
        assert!(
            crf_uhd_size > crf_hd_size * 3,
            "crf 4k {} vs 1080p {}",
            crf_uhd_size, crf_hd_size
        );
        // And the real ffmpeg args for that 4K MP4 re-encode the video
        // scaled to 3840x2160 (never a stream copy of the source).
        let a = joined(&build_ffmpeg_args(&hd, "film_4k.mp4", 0, ""));
        assert!(a.contains("scale=3840:2160"), "{}", a);
        assert!(a.contains("-c:v libx264"), "{}", a);
        assert!(a.contains("-b:v 32000k"), "{}", a);
        assert!(!a.contains("mpegts"), "{}", a);
    }

    #[test]
    fn mp4_box_reader_finds_duration_and_dimensions() {
        fn bx(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
            v.extend_from_slice(typ);
            v.extend_from_slice(payload);
            v
        }
        // mvhd v0: timescale 600 at payload offset 12, duration 25200 (=42s) at 16.
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&600u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&25200u32.to_be_bytes());
        // tkhd: width/height are the last 8 bytes (16.16 fixed point).
        let mut tkhd = vec![0u8; 92];
        tkhd[84..88].copy_from_slice(&(1920u32 << 16).to_be_bytes());
        tkhd[88..92].copy_from_slice(&(1080u32 << 16).to_be_bytes());
        let mut bytes = bx(b"ftyp", b"isomisomiso2");
        bytes.extend(bx(
            b"moov",
            &[
                bx(b"mvhd", &mvhd),
                bx(b"trak", &bx(b"tkhd", &tkhd)),
            ]
            .concat(),
        ));
        let path = std::env::temp_dir().join(format!(
            "media_encoder_mp4probe_{}.mp4",
            std::process::id()
        ));
        std::fs::write(&path, &bytes).unwrap();
        let info = probe_mp4(&path);
        let _ = std::fs::remove_file(&path);
        assert!((info.duration_secs - 42.0).abs() < 0.01, "{:?}", info);
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
    }

    #[test]
    fn preview_output_is_sized_for_settings_not_a_source_copy() {
        let dir = std::env::temp_dir();
        let src = dir.join(format!("media_encoder_src_{}.mp4", std::process::id()));
        let dst = dir.join(format!("media_encoder_out_{}.mp4", std::process::id()));
        std::fs::write(&src, vec![7u8; 1000]).unwrap();
        let mut j = job("H.264", "Target Bitrate (1-Pass)", "AAC", "Stereo (2.0)", 256, 48000, 32000);
        j.source = src.to_string_lossy().to_string();
        j.output = dst.to_string_lossy().to_string();
        j.width = 3840;
        j.height = 2160;
        let info = MediaInfo { duration_secs: 10.0, width: 1920, height: 1080 };
        let target = estimated_output_bytes(&j, &info, 1000);
        assert!(target > 10_000_000, "target {}", target);
        assert!(write_preview_output(&j, &info, target));
        let written = std::fs::metadata(&dst).unwrap().len();
        let mut head = [0u8; 256];
        {
            let mut f = std::fs::File::open(&dst).unwrap();
            let n = f.read(&mut head).unwrap();
            assert!(String::from_utf8_lossy(&head[..n]).contains("3840x2160"));
        }
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dst);
        assert_eq!(written, target);
        assert_ne!(written, 1000, "preview output must not be a copy of the source");
    }

    #[test]
    fn dvd_ac3_is_capped_at_448_and_total_at_9800() {
        // DVD-Video AC-3 ceiling is 448 kbps (not Blu-ray's 640).
        let mut j = job("MPEG-2 DVD", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000, 7000);
        j.width = 720;
        j.height = 576;
        j.fps = "25 fps".into();
        let a = joined(&build_ffmpeg_args(&j, "out.mpg", 0, ""));
        assert!(a.contains("-b:a 448k"), "{}", a);
        assert!(!a.contains("640k"), "{}", a);
        assert_eq!(effective_video_bitrate(&j), 7000);
        // 5.1 PCM 24-bit/48k audio (~6,912 kbps) leaves only 2,888 kbps of
        // video under the 9,800 combined DVD ceiling.
        let pcm = job("MPEG-2 DVD", "Target Bitrate (1-Pass)", "WAV PCM 24-bit", "5.1 Surround", 0, 48000, 8000);
        assert_eq!(job_audio_kbps_estimate(&pcm), 6912);
        assert_eq!(effective_video_bitrate(&pcm), 9800 - 6912);
        let a2 = joined(&build_ffmpeg_args(&pcm, "out.mpg", 0, ""));
        assert!(a2.contains("-b:v 2888k"), "{}", a2);
    }

    #[test]
    fn blu_ray_total_cap_and_spec_frame_sizes() {
        // Blu-ray combined ceiling 48,000: 7.1 LPCM 24-bit/96k sound
        // (18,432 kbps) pulls a 40,000 kbps video target down.
        let mut j = job("Blu-ray", "Target Bitrate (1-Pass)", "LPCM Lossless (Blu-ray)", "7.1 Surround", 0, 96000, 40000);
        // 96 kHz x 24-bit x 8 channels = 18,432 kbps of raw PCM.
        assert_eq!(job_audio_kbps_estimate(&j), 18432);
        assert_eq!(effective_video_bitrate(&j), 48000 - 18432);
        // Allowed picture sizes are snapped to the disc spec.
        assert_eq!(spec_frame_size("MPEG-2 DVD", 1920, 1080, "25 fps"), (720, 576));
        assert_eq!(spec_frame_size("MPEG-2 DVD", 1920, 1080, "29.97 fps"), (720, 480));
        assert_eq!(spec_frame_size("Blu-ray", 3840, 2160, "25 fps"), (1920, 1080));
        assert_eq!(spec_frame_size("Blu-ray UHD 4K", 3840, 2160, "23.976 fps"), (3840, 2160));
        assert_eq!(spec_frame_size("H.264", 1920, 1080, "25 fps"), (1920, 1080));
        j.width = 3840;
        j.height = 2160;
        let a = joined(&build_ffmpeg_args(&j, "out.m2ts", 0, ""));
        assert!(a.contains("scale=1920:1080"), "{}", a);
    }

    #[test]
    fn fit_bitrate_keeps_a_title_on_one_disc() {
        // Two hours at DVD-9 size: the fitted total must stay inside the
        // usable capacity (4% overhead already allowed for in the fit).
        let mut j = job("MPEG-2 DVD", "Target Bitrate (2-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000, 8000);
        j.width = 720;
        j.height = 576;
        let cap = disc_capacity_bytes("DVD-9 (8.5 GB)");
        assert!(cap > 7_000_000_000 && cap < 8_500_000_000, "{}", cap);
        let fit = fit_bitrate_kbps(&j, 7200.0, cap);
        assert!(fit > 100 && fit <= 8000, "fit {}", fit);
        assert!(fit + 448 <= 9800, "fit {}", fit);
        let bytes = (fit as u64 + 448) * 1000 * 7200 / 8;
        assert!(bytes <= cap, "bytes {} cap {}", bytes, cap);
        // BD-50 for a 2-hour 1080p title also fits under the 40,000 cap.
        let bd = job("Blu-ray", "Target Bitrate (2-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000, 25000);
        let fit_bd = fit_bitrate_kbps(&bd, 7200.0, disc_capacity_bytes("BD-50 (50 GB)"));
        assert!(fit_bd > 25000 && fit_bd <= 40000, "fit_bd {}", fit_bd);
        assert_eq!(fit_bitrate_kbps(&bd, 0.0, cap), 0);
    }

    #[test]
    fn splitting_by_disc_and_by_parts() {
        let mut j = job("MPEG-2 DVD", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000, 8000);
        j.split_mode = "Split to fit disc size".into();
        j.split_disc = "DVD-9 (8.5 GB)".into();
        // 8,000 video + 448 audio = 8,448 kbps: one DVD-9 part holds about
        // 7,905 MB usable, roughly 7,480 s; a 4-hour title needs 2 parts.
        let seg = split_seconds_for(&j, 14400.0);
        assert!(seg > 7000.0 && seg < 8000.0, "seg {}", seg);
        assert_eq!(split_part_count(&j, 14400.0), 2);
        assert_eq!(split_output_pattern(r"D:\Films\Episode 1_1.mpg"), r"D:\Films\Episode 1_1_%03d.mpg");
        assert_eq!(split_part_path(r"D:\Films\Episode 1_1_video.mpg", 1), r"D:\Films\Episode 1_1_video_001.mpg");
        let a = joined(&build_ffmpeg_args(&{ let mut s = j.clone(); s.split_seconds = seg; s }, r"D:\Films\Episode 1_1_%03d.mpg", 0, ""));
        assert!(a.contains("-f segment"), "{}", a);
        assert!(a.contains("-segment_time"), "{}", a);
        assert!(a.contains("mpeg"), "{}", a);
        assert!(!a.contains("-movflags"), "{}", a);
        // Equal parts: 3 hours in 2 -> 5,400 s segments.
        let mut e = j.clone();
        e.split_mode = "Split into equal parts".into();
        e.split_parts = 2;
        assert!((split_seconds_for(&e, 10800.0) - 5400.0).abs() < 0.01);
        assert_eq!(split_part_count(&e, 10800.0), 2);
        // No split -> no segmenting.
        let mut n = j.clone();
        n.split_mode = "Single file (no split)".into();
        assert_eq!(split_seconds_for(&n, 3600.0), 0.0);
        assert_eq!(split_part_count(&n, 3600.0), 1);
    }

    #[test]
    fn authoring_export_separate_streams_and_manifest() {
        let mut j = job("MPEG-2 DVD", "Target Bitrate (2-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 448, 48000, 7000);
        j.width = 720;
        j.height = 576;
        j.fps = "25 fps".into();
        j.output = r"D:\Films\Episode 1_1.mpg".into();
        j.authoring_export = "DiscCraft".into();
        assert_eq!(authoring_video_path(&j.output, &j.format), r"D:\Films\Episode 1_1_video.mpg");
        assert_eq!(authoring_audio_path(&j.output, &j.audio_codec), r"D:\Films\Episode 1_1_audio.ac3");
        assert_eq!(authoring_video_ext("Blu-ray"), "m2ts");
        assert_eq!(authoring_audio_ext("WAV PCM 24-bit"), "wav");
        // Video-only and audio-only encodes of the same job.
        let mut vj = j.clone();
        vj.export_audio = false;
        let va = joined(&build_ffmpeg_args(&vj, &authoring_video_path(&j.output, &j.format), 0, ""));
        assert!(va.contains("-an"), "{}", va);
        assert!(!va.contains("-c:a"), "{}", va);
        assert!(va.contains("scale=720:576"), "{}", va);
        let mut aj = j.clone();
        aj.export_video = false;
        let aa = joined(&build_ffmpeg_args(&aj, &authoring_audio_path(&j.output, &j.audio_codec), 0, ""));
        assert!(aa.contains("-vn"), "{}", aa);
        assert!(aa.contains("ac3"), "{}", aa);
        assert!(aa.contains("448k"), "{}", aa);
        // Manifest names both files, the authoring target and the spec.
        let m = authoring_manifest_text(&j, 3600.0);
        assert!(m.contains("DiscCraft"), "{}", m);
        assert!(m.contains("Episode 1_1_video.mpg"), "{}", m);
        assert!(m.contains("Episode 1_1_audio.ac3"), "{}", m);
        assert!(m.contains("720x576"), "{}", m);
        // Encore Blu-ray variant: .m2ts video + .ac3 audio.
        let b = job("Blu-ray", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 640, 48000, 25000);
        assert_eq!(authoring_video_path("film.m2ts", &b.format), "film_video.m2ts");
        assert_eq!(authoring_audio_path("film.m2ts", &b.audio_codec), "film_audio.ac3");
    }

    #[test]
    fn discraft_and_encore_presets_carry_split_and_authoring() {
        let rows = default_preset_rows();
        let find = |name: &str| rows.iter().find(|r| r.name == name).expect(name);
        let dc = find("DVD PAL for DiscCraft (split to fit DVD-9)");
        assert_eq!(dc.authoring_export, "DiscCraft");
        assert_eq!(dc.split_mode, "Split to fit disc size");
        assert_eq!(dc.split_disc, "DVD-9 (8.5 GB)");
        assert_eq!(dc.audio_bitrate_kbps, 448);
        let dc_bd = find("Blu-ray 1080p for DiscCraft (split to fit BD-50)");
        assert_eq!(dc_bd.split_disc, "BD-50 (50 GB)");
        let en = find("Blu-ray 1080p for Adobe Encore");
        assert_eq!(en.authoring_export, "Adobe Encore");
        assert_eq!(en.audio_bitrate_kbps, 640);
        let uhd = find("UHD Blu-ray for DiscCraft (split to fit BD-100)");
        assert_eq!(uhd.split_disc, "UHD BD-100 (100 GB)");
        // Every DVD preset respects the DVD AC-3 ceiling of 448 kbps.
        for r in rows.iter().filter(|r| r.format.to_lowercase().contains("dvd")) {
            if r.audio_codec.to_lowercase().contains("ac-3") {
                assert!(r.audio_bitrate_kbps <= 448, "{} {}", r.name, r.audio_bitrate_kbps);
            }
        }
    }

    #[test]
    fn real_ffmpeg_split_and_authoring_end_to_end() {
        // Skips (passes) when ffmpeg is not on this machine; where it is,
        // this drives the real encode path (run_ffmpeg_encode) for a
        // DiscCraft authoring export split into 2 equal parts.
        let Some(ff) = find_tool("ffmpeg") else { return };
        let probe = find_tool("ffprobe").unwrap_or_default();
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_e2e_{}", std::process::id());
        let src = dir.join(format!("{}_src.mpg", stem));
        let made = std::process::Command::new(&ff)
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc=size=720x576:rate=25:duration=12",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=12",
                "-c:v", "mpeg2video", "-b:v", "7000k", "-c:a", "ac3", "-b:a", "448k", "-ar", "48000",
                &src.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let mut j = job("MPEG-2 DVD", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "Stereo (2.0)", 448, 48000, 7000);
        j.source = src.to_string_lossy().to_string();
        j.output = dir.join(format!("{}_1.mpg", stem)).to_string_lossy().to_string();
        j.width = 720;
        j.height = 576;
        j.fps = "25 fps".into();
        j.split_mode = "Split into equal parts".into();
        j.split_parts = 2;
        j.authoring_export = "DiscCraft".into();
        let (tx, rx) = mpsc::channel();
        run_ffmpeg_encode(j.clone(), tx, &ff, &probe);
        let mut ok = None;
        while let Ok(msg) = rx.recv_timeout(Duration::from_millis(200)) {
            if let EncodeMsg::Finished(f) = msg {
                ok = Some(f);
                break;
            }
        }
        assert_eq!(ok, Some(true));
        let vp0 = split_part_path(&authoring_video_path(&j.output, &j.format), 0);
        let vp1 = split_part_path(&authoring_video_path(&j.output, &j.format), 1);
        let ap0 = split_part_path(&authoring_audio_path(&j.output, &j.audio_codec), 0);
        assert!(Path::new(&vp0).exists(), "{}", vp0);
        assert!(Path::new(&vp1).exists(), "{}", vp1);
        assert!(Path::new(&ap0).exists(), "{}", ap0);
        let manifest = std::fs::read_to_string(authoring_path(&j.output, "authoring", "txt")).unwrap();
        assert!(manifest.contains("DiscCraft"), "{}", manifest);
        assert!(manifest.contains("_video_000.mpg"), "{}", manifest);
        for f in [vp0, vp1, ap0, split_part_path(&authoring_audio_path(&j.output, &j.audio_codec), 1)] {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(authoring_path(&j.output, "authoring", "txt"));
        let _ = std::fs::remove_file(src);
    }

    #[test]
    fn real_ffmpeg_progress_updates_during_encode() {
        // The frozen-bar regression, end to end: progress messages
        // must arrive during a real encode (several distinct,
        // increasing values before Finished), not just at the end.
        // ffprobe is deliberately withheld so the length has to
        // come from ffmpeg's own header, as in the reported bug.
        let Some(ff) = find_tool("ffmpeg") else { return };
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_progress_{}", std::process::id());
        let src = dir.join(format!("{}_src.mpg", stem));
        let made = std::process::Command::new(&ff)
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc=size=1280x720:rate=25:duration=20",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=20",
                "-c:v", "mpeg2video", "-b:v", "8000k", "-c:a", "ac3", "-b:a", "256k", "-ar", "48000",
                &src.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let mut j = job("H.264", "Target Bitrate (1-Pass)", "AAC", "Stereo (2.0)", 256, 48000, 8000);
        j.source = src.to_string_lossy().to_string();
        j.output = dir.join(format!("{}_out.mp4", stem)).to_string_lossy().to_string();
        j.width = 1280;
        j.height = 720;
        let (tx, rx) = mpsc::channel();
        let ff_owned = ff.clone();
        let handle = std::thread::spawn(move || {
            run_ffmpeg_encode(j, tx, &ff_owned, "");
        });
        let mut seen: Vec<f32> = Vec::new();
        let mut finished: Option<bool> = None;
        while let Ok(msg) = rx.recv_timeout(Duration::from_secs(120)) {
            match msg {
                EncodeMsg::Progress(p) => seen.push(p),
                EncodeMsg::Note(_) => {}
                EncodeMsg::Finished(ok) => {
                    finished = Some(ok);
                    break;
                }
            }
        }
        let _ = handle.join();
        assert_eq!(finished, Some(true));
        assert!(
            seen.len() >= 2,
            "expected progress during the encode, got {:?}",
            seen
        );
        assert!(
            seen.windows(2).all(|w| w[1] >= w[0]),
            "progress went backwards: {:?}",
            seen
        );
        assert!(
            seen.iter().any(|p| *p < 0.99),
            "no intermediate progress before the end: {:?}",
            seen
        );
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(dir.join(format!("{}_out.mp4", stem)));
    }

    #[test]
    fn real_gpu_encode_finishes_and_reports_the_card() {
        // End to end on a machine whose ffmpeg lists a hardware
        // encoder: a GPU job must finish (on the card, or on the
        // processor if the card refuses) and must report that the
        // graphics card was used/attempted. Machines whose ffmpeg
        // has no hardware encoder skip, as do machines without
        // ffmpeg at all.
        let Some(ff) = find_tool("ffmpeg") else { return };
        if pick_gpu_encoder("libx264", "Auto", &detect_hw_encoders(&ff)).is_none() {
            return;
        }
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_gpu_{}", std::process::id());
        let src = dir.join(format!("{}_src.mpg", stem));
        let made = std::process::Command::new(&ff)
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=25:duration=3",
                "-c:v", "mpeg2video", "-b:v", "2000k", "-an",
                &src.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let mut j = job("H.264", "Target Bitrate (1-Pass)", "AAC", "Stereo (2.0)", 128, 48000, 2000);
        j.source = src.to_string_lossy().to_string();
        let out_path = dir.join(format!("{}_out.mp4", stem));
        j.output = out_path.to_string_lossy().to_string();
        j.width = 640;
        j.height = 360;
        j.export_audio = false;
        j.use_gpu = true;
        j.gpu_engine = "Auto".into();
        let (tx, rx) = mpsc::channel();
        let ff_owned = ff.clone();
        let handle = std::thread::spawn(move || {
            run_ffmpeg_encode(j, tx, &ff_owned, "");
        });
        let mut notes: Vec<String> = Vec::new();
        let mut finished: Option<bool> = None;
        while let Ok(msg) = rx.recv_timeout(Duration::from_secs(120)) {
            match msg {
                EncodeMsg::Progress(_) => {}
                EncodeMsg::Note(n) => notes.push(n),
                EncodeMsg::Finished(ok) => {
                    finished = Some(ok);
                    break;
                }
            }
        }
        let _ = handle.join();
        assert_eq!(finished, Some(true), "notes: {:?}", notes);
        assert!(
            notes.iter().any(|n| n.contains("graphics card")),
            "expected a graphics-card note, got {:?}",
            notes
        );
        assert!(
            std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0) > 0,
            "GPU encode wrote no output"
        );
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&out_path);
    }

    #[test]
    fn real_gpu_failure_falls_back_to_the_processor() {
        // ffmpeg's encoder list is not proof a device exists (this
        // PC's ffmpeg lists AMD AMF but has no AMD card): choosing
        // that family must still finish the file — on the card where
        // one truly exists, otherwise on the regular processor.
        let Some(ff) = find_tool("ffmpeg") else { return };
        if pick_gpu_encoder("libx264", "AMD (AMF)", &detect_hw_encoders(&ff)).is_none() {
            return;
        }
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_gpu_fallback_{}", std::process::id());
        let src = dir.join(format!("{}_src.mpg", stem));
        let made = std::process::Command::new(&ff)
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=25:duration=2",
                "-c:v", "mpeg2video", "-b:v", "2000k", "-an",
                &src.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let mut j = job("H.264", "Target Bitrate (1-Pass)", "AAC", "Stereo (2.0)", 128, 48000, 2000);
        j.source = src.to_string_lossy().to_string();
        let out_path = dir.join(format!("{}_out.mp4", stem));
        j.output = out_path.to_string_lossy().to_string();
        j.width = 640;
        j.height = 360;
        j.export_audio = false;
        j.use_gpu = true;
        j.gpu_engine = "AMD (AMF)".into();
        let (tx, rx) = mpsc::channel();
        let ff_owned = ff.clone();
        let handle = std::thread::spawn(move || {
            run_ffmpeg_encode(j, tx, &ff_owned, "");
        });
        let mut finished: Option<bool> = None;
        while let Ok(msg) = rx.recv_timeout(Duration::from_secs(120)) {
            if let EncodeMsg::Finished(ok) = msg {
                finished = Some(ok);
                break;
            }
        }
        let _ = handle.join();
        assert_eq!(finished, Some(true));
        assert!(std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0) > 0);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&out_path);
    }

    #[test]
    fn preview_split_and_authoring_write_part_files() {
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_split_{}", std::process::id());
        let src = dir.join(format!("{}.mp4", stem));
        std::fs::write(&src, vec![3u8; 2000]).unwrap();
        let info = MediaInfo { duration_secs: 3600.0, width: 1920, height: 1080 };
        // Split preview: 2 equal parts of a 1-hour encode.
        let mut j = job("MPEG-2 DVD", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "Stereo (2.0)", 192, 48000, 7000);
        j.source = src.to_string_lossy().to_string();
        j.output = dir.join(format!("{}_1.mpg", stem)).to_string_lossy().to_string();
        j.split_mode = "Split into equal parts".into();
        j.split_parts = 2;
        let target = estimated_output_bytes(&j, &info, 2000);
        assert!(write_preview_output(&j, &info, target));
        let p0 = split_part_path(&j.output, 0);
        let p1 = split_part_path(&j.output, 1);
        assert_eq!(std::fs::metadata(&p0).unwrap().len(), target / 2);
        assert_eq!(std::fs::metadata(&p1).unwrap().len(), target - target / 2);
        let _ = std::fs::remove_file(&p0);
        let _ = std::fs::remove_file(&p1);
        // Authoring preview: separate video/audio files + manifest.
        let mut a = j.clone();
        a.split_mode = "Single file (no split)".into();
        a.authoring_export = "Adobe Encore".into();
        assert!(write_preview_output(&a, &info, target));
        let vp = authoring_video_path(&a.output, &a.format);
        let ap = authoring_audio_path(&a.output, &a.audio_codec);
        let mp = authoring_path(&a.output, "authoring", "txt");
        assert!(std::fs::metadata(&vp).unwrap().len() > 0);
        assert!(std::fs::metadata(&ap).unwrap().len() > 0);
        let manifest = std::fs::read_to_string(&mp).unwrap();
        assert!(manifest.contains("Adobe Encore"), "{}", manifest);
        for f in [&vp, &ap, &mp] {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(&src);
    }

    #[test]
    fn mts_and_m2ts_formats_ext_caps_and_args() {
        // Endings: camera files stay .mts, transport streams .m2ts.
        assert_eq!(format_ext("MTS (AVCHD)"), "mts");
        assert_eq!(format_ext("M2TS Transport Stream"), "m2ts");
        assert_eq!(format_ext("MKV (Matroska)"), "mkv");
        assert!(is_ts_format("MTS (AVCHD)"));
        assert!(is_disc_format("MTS (AVCHD)"));
        assert!(is_disc_format("M2TS Transport Stream"));
        // .mts/.m2ts sources are video files for search/browse.
        assert_eq!(extension_category(Path::new("clip.mts")), 0);
        assert_eq!(extension_category(Path::new("clip.m2ts")), 0);
        // AVCHD ceiling: 24,000 kbps video, 40,000 combined.
        assert_eq!(disc_bitrate_cap("MTS (AVCHD)"), 24000);
        assert_eq!(disc_total_cap("MTS (AVCHD)"), 40000);
        assert_eq!(disc_bitrate_cap("M2TS Transport Stream"), 40000);
        let (acodec, ach, abr, _ar) = default_audio_for_format("MTS (AVCHD)");
        assert_eq!(acodec, "AC-3 (Dolby Digital)");
        assert_eq!(ach, "5.1 Surround");
        assert_eq!(abr, 384);
        let j = job("MTS (AVCHD)", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000, 90000);
        let a = joined(&build_ffmpeg_args(&j, "cam.mts", 0, ""));
        assert!(a.contains("-c:v libx264"), "{}", a);
        assert!(a.contains("-b:v 24000k"), "{}", a);
        assert!(a.contains("-profile:v high"), "{}", a);
        assert!(a.contains("-level 4.1"), "{}", a);
        assert!(a.contains("-f mpegts"), "{}", a);
        assert!(a.contains("-c:a ac3"), "{}", a);
        // Splitting an MTS encode numbers .mts parts via mpegts segments.
        let mut s = j.clone();
        s.split_seconds = 600.0;
        let sa = joined(&build_ffmpeg_args(&s, "cam_%03d.mts", 0, ""));
        assert!(sa.contains("-f segment"), "{}", sa);
        assert!(sa.contains("-segment_format mpegts"), "{}", sa);
        // Presets exist for MTS output and for stream-copy remuxes.
        let rows = default_preset_rows();
        let mts = rows.iter().find(|r| r.name == "MTS AVCHD 1080p50 (AC-3)").expect("mts preset");
        assert_eq!(mts.format, "MTS (AVCHD)");
        assert_eq!(mts.audio_bitrate_kbps, 384);
        let remux = rows.iter().find(|r| r.name == "Remux MTS to MKV (stream copy)").expect("remux preset");
        assert_eq!(remux.quality, "Stream Copy (No Re-encode)");
        assert_eq!(remux.format, "MKV (Matroska)");
        let p25 = rows.iter().find(|r| r.name == "MTS AVCHD 1080p25 (AC-3)").expect("mts 1080p25 preset");
        assert_eq!(p25.format, "MTS (AVCHD)");
        assert_eq!(p25.bitrate, "20000 kbps");
    }

    #[test]
    fn m2v_format_is_video_only_mpeg2_elementary_stream() {
        // .m2v ending, picture encoded as MPEG-2, and never any sound.
        assert_eq!(format_ext("M2V (MPEG-2 Video)"), "m2v");
        assert_eq!(video_encoder_for_format("M2V (MPEG-2 Video)"), "mpeg2video");
        assert!(is_m2v_format("M2V (MPEG-2 Video)"));
        assert!(!is_m2v_format("MTS (AVCHD)"));
        assert_eq!(extension_category(Path::new("clip.m2v")), 0);
        assert!(FORMATS.contains(&"M2V (MPEG-2 Video)"));
        let j = job("M2V (MPEG-2 Video)", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "5.1 Surround", 384, 48000, 8000);
        let a = joined(&build_ffmpeg_args(&j, "movie.m2v", 0, ""));
        assert!(a.contains("-c:v mpeg2video"), "{}", a);
        assert!(a.contains("-b:v 8000k"), "{}", a);
        assert!(a.contains("-f mpeg2video"), "{}", a);
        assert!(a.contains("-an"), "{}", a);
        assert!(!a.contains("-c:a"), "{}", a);
        assert!(!a.contains("ac3"), "{}", a);
        // No size charge for sound that is never written.
        assert_eq!(job_audio_kbps_estimate(&j), 0);
        // Splitting an .m2v encode numbers .m2v parts via the raw muxer.
        let mut s = j.clone();
        s.split_seconds = 600.0;
        let sa = joined(&build_ffmpeg_args(&s, "movie_%03d.m2v", 0, ""));
        assert!(sa.contains("-segment_format mpeg2video"), "{}", sa);
        assert_eq!(container_segment_format("a.m2v"), Some("mpeg2video"));
        // Presets and the settings note exist.
        let rows = default_preset_rows();
        let pal = rows.iter().find(|r| r.name == "M2V DVD PAL 720x576").expect("m2v pal preset");
        assert_eq!(pal.format, "M2V (MPEG-2 Video)");
        assert_eq!(pal.frame_size, "720x576");
        let hd = rows.iter().find(|r| r.name == "M2V Broadcast HD 1080i").expect("m2v hd preset");
        assert_eq!(hd.bitrate, "20000 kbps");
        assert!(disc_limit_note("M2V (MPEG-2 Video)").unwrap().contains("video-only"));
    }

    #[test]
    fn real_ffmpeg_m2v_and_mts_end_to_end() {
        // Skips (passes) without ffmpeg. Where it is installed, drives
        // the real encode path for an .m2v (video-only MPEG-2) and an
        // .mts (AVCHD) output and probes what came out.
        let Some(ff) = find_tool("ffmpeg") else { return };
        let probe = find_tool("ffprobe").unwrap_or_default();
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_m2v_{}", std::process::id());
        let src = dir.join(format!("{}_src.mpg", stem));
        let made = std::process::Command::new(&ff)
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc=size=720x576:rate=25:duration=3",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=3",
                "-c:v", "mpeg2video", "-b:v", "7000k", "-c:a", "ac3", "-b:a", "448k", "-ar", "48000",
                &src.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let run = |j: Job| -> bool {
            let (tx, rx) = mpsc::channel();
            run_ffmpeg_encode(j, tx, &ff, &probe);
            let mut ok = None;
            while let Ok(msg) = rx.recv_timeout(Duration::from_millis(200)) {
                if let EncodeMsg::Finished(f) = msg {
                    ok = Some(f);
                    break;
                }
            }
            ok == Some(true)
        };
        let probe_text = |path: &Path| -> String {
            if probe.is_empty() {
                return String::new();
            }
            std::process::Command::new(&probe)
                .args([
                    "-v", "error", "-show_entries",
                    "format=format_name:stream=codec_type,codec_name", "-of", "csv=p=0",
                ])
                .arg(path)
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .unwrap_or_default()
        };
        // .m2v: even with sound ticked on, the file is picture-only.
        let mut mv = job("M2V (MPEG-2 Video)", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "Stereo (2.0)", 448, 48000, 8000);
        mv.source = src.to_string_lossy().to_string();
        mv.output = dir.join(format!("{}_1.m2v", stem)).to_string_lossy().to_string();
        mv.width = 720;
        mv.height = 576;
        mv.fps = "25 fps".into();
        assert!(run(mv.clone()), "m2v encode failed");
        assert!(Path::new(&mv.output).exists(), "{}", mv.output);
        let info = probe_text(Path::new(&mv.output));
        if !info.is_empty() {
            assert!(info.contains("mpeg2video"), "{}", info);
            assert!(!info.contains("audio"), "m2v must have no sound track: {}", info);
        }
        // .mts: AVCHD picture + AC-3 sound in an MPEG transport stream.
        let mut mj = job("MTS (AVCHD)", "Target Bitrate (1-Pass)", "AC-3 (Dolby Digital)", "Stereo (2.0)", 256, 48000, 16000);
        mj.source = src.to_string_lossy().to_string();
        mj.output = dir.join(format!("{}_1.mts", stem)).to_string_lossy().to_string();
        mj.width = 1280;
        mj.height = 720;
        mj.fps = "25 fps".into();
        assert!(run(mj.clone()), "mts encode failed");
        assert!(Path::new(&mj.output).exists(), "{}", mj.output);
        let info = probe_text(Path::new(&mj.output));
        if !info.is_empty() {
            assert!(info.contains("h264"), "{}", info);
            assert!(info.contains("ac3"), "{}", info);
            assert!(info.contains("mpegts"), "{}", info);
        }
        for f in [&mv.output, &mj.output] {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(&src);
    }

    #[test]
    fn real_bluray_encode_of_hfr_source_end_to_end() {
        // A 50 fps 1080p source with stereo sound (the Doctor Who
        // Blu-ray test file) encodes, at its own rate, to a Blu-ray
        // .m2ts whose sound is real Blu-ray PCM and whose H.264
        // level fits the frame rate. Skips (passes) without ffmpeg.
        let Some(ff) = find_tool("ffmpeg") else { return };
        let probe = find_tool("ffprobe").unwrap_or_default();
        if probe.is_empty() {
            return;
        }
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_bluray_{}", std::process::id());
        let src = dir.join(format!("{}_src.mkv", stem));
        let made = std::process::Command::new(&ff)
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc=size=1920x1080:rate=50:duration=2",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=2",
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "23",
                "-c:a", "aac", "-ac", "2", "-ar", "48000",
                &src.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let mut j = job("Blu-ray", "Match Source", "LPCM Lossless (Blu-ray)", "Stereo (2.0)", 0, 48000, 25000);
        j.source = src.to_string_lossy().to_string();
        j.output = dir.join(format!("{}_1.m2ts", stem)).to_string_lossy().to_string();
        j.fps = "var. fps".into();
        let (tx, rx) = mpsc::channel();
        run_ffmpeg_encode(j.clone(), tx, &ff, &probe);
        let mut ok = None;
        while let Ok(msg) = rx.recv_timeout(Duration::from_millis(200)) {
            if let EncodeMsg::Finished(f) = msg {
                ok = Some(f);
                break;
            }
        }
        assert_eq!(ok, Some(true), "Blu-ray encode of the 50 fps source failed");
        assert!(Path::new(&j.output).is_file(), "{}", j.output);
        let info = std::process::Command::new(&probe)
            .args([
                "-v", "error", "-show_entries",
                "stream=codec_type,codec_name,level,r_frame_rate", "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(&j.output)
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .unwrap_or_default();
        assert!(info.contains("pcm_bluray"), "sound must be Blu-ray PCM: {}", info);
        assert!(info.contains("level=42"), "50 fps 1080p needs H.264 Level 4.2: {}", info);
        assert!(info.contains("r_frame_rate=50/1"), "kept at source rate: {}", info);
        let _ = std::fs::remove_file(&j.output);
        let _ = std::fs::remove_file(&src);
    }

    #[test]
    fn ffmpeg_install_helpers_offer_a_command_and_the_download_page() {
        assert_eq!(FFMPEG_DOWNLOAD_PAGE, "https://www.ffmpeg.org/download.html");
        assert!(!ffmpeg_install_command_text().is_empty());
        assert!(!ffmpeg_install_instructions().is_empty());
        #[cfg(target_os = "windows")]
        {
            assert!(ffmpeg_install_command_text().contains("winget"));
            let (exe, args) = ffmpeg_install_action().expect("winget action");
            assert_eq!(exe, "winget");
            assert!(args.iter().any(|a| *a == "Gyan.FFmpeg"));
        }
    }

    #[test]
    fn stream_copy_remux_copies_streams_and_keeps_size() {
        assert!(is_stream_copy_quality("Stream Copy (No Re-encode)"));
        assert!(!is_stream_copy_quality("Target Bitrate (1-Pass)"));
        let mut j = job("MKV (Matroska)", "Stream Copy (No Re-encode)", "Copy from source (unchanged)", "5.1 Surround", 0, 48000, 8000);
        j.source = "Holiday.mts".into();
        let a = joined(&build_ffmpeg_args(&j, "Holiday.mkv", 0, ""));
        assert!(a.contains("-c:v copy"), "{}", a);
        assert!(a.contains("-c:a copy"), "{}", a);
        assert!(!a.contains("scale="), "{}", a);
        assert!(!a.contains("-b:v"), "{}", a);
        assert!(!a.contains("libx264"), "{}", a);
        // The estimate for a remux is the source size itself.
        let info = MediaInfo { duration_secs: 3600.0, width: 1920, height: 1080 };
        assert_eq!(estimated_output_bytes(&j, &info, 123456789), 123456789);
        assert_eq!(audio_encoder_for_codec("Copy from source (unchanged)"), "copy");
    }

    #[test]
    fn splitter_arg_builders() {
        let split = joined(&build_split_copy_args("Holiday.mts", "Holiday_%03d.mts", 600.0));
        assert!(split.contains("-c copy"), "{}", split);
        assert!(split.contains("-f segment"), "{}", split);
        assert!(split.contains("-segment_time 600"), "{}", split);
        assert!(split.contains("-segment_format mpegts"), "{}", split);
        assert!(split.contains("-reset_timestamps 1"), "{}", split);
        let list = concat_list_text(&[
            r"D:\Films\Holiday_000.mts".into(),
            "it's a clip.mts".into(),
        ]);
        assert!(list.contains("file 'D:\\Films\\Holiday_000.mts'"), "{}", list);
        assert!(list.contains("'\\''"), "{}", list);
        let join = joined(&build_join_copy_args("list.txt", "Holiday_joined.mts"));
        assert!(join.contains("-f concat -safe 0"), "{}", join);
        assert!(join.contains("-c copy"), "{}", join);
        let comb = joined(&build_combine_copy_args("Film_video.m2ts", "Film_video_audio.ac3", "Film_combined.mkv"));
        assert!(comb.contains("-map 0:v:0"), "{}", comb);
        assert!(comb.contains("-map 1:a:0"), "{}", comb);
        assert!(comb.contains("-c copy"), "{}", comb);
        // Combine with a subtitle track joins all three inputs.
        let comb_sub = joined(&build_combine_copy_args_with_subtitle(
            "Film_video.m2ts",
            "Film_audio.ac3",
            "Film.sup",
            "Film.mkv",
        ));
        assert!(comb_sub.contains("-i Film.sup"), "{}", comb_sub);
        assert!(comb_sub.contains("-map 2:s:0"), "{}", comb_sub);
        assert_eq!(elementary_stream_format("video", "h264"), ("h264", Some("h264")));
        assert_eq!(elementary_stream_format("audio", "ac3"), ("ac3", Some("ac3")));
        assert_eq!(elementary_stream_format("audio", "aac").1, Some("adts"));
        assert_eq!(
            elementary_stream_format("subtitle", "hdmv_pgs_subtitle"),
            ("sup", Some("sup"))
        );
        assert_eq!(elementary_stream_format("audio", "mlp"), ("mka", None));
        assert_eq!(container_segment_format("a.mts"), Some("mpegts"));
        assert_eq!(container_segment_format("a.mkv"), Some("matroska"));
        assert_eq!(container_segment_format("a.mp4"), Some("mp4"));
        assert_eq!(container_segment_format("a.xyz"), None);
        // 100 MB file of 1000 s, 10 MB parts -> 100 s segments.
        assert!((segment_secs_for_part_size(100_000_000, 1000.0, 10_000_000) - 100.0).abs() < 0.01);
        assert_eq!(segment_secs_for_part_size(0, 1000.0, 1000), 0.0);
    }

    fn mux_input(path: &str, streams: Vec<MediaStream>) -> MuxInput {
        MuxInput {
            path: path.into(),
            streams,
            duration_secs: 100.0,
            size_bytes: 1_000_000,
            error: String::new(),
        }
    }

    fn track(index: u32, kind: &str, codec: &str, lang: &str, delay: i64) -> MediaStream {
        MediaStream {
            index,
            kind: kind.into(),
            codec: codec.into(),
            width: 0,
            height: 0,
            channels: 0,
            language: lang.into(),
            selected: true,
            delay_ms: delay,
            track_id: 0,
        }
    }

    #[test]
    fn mux_args_copy_every_ticked_track_with_its_delay_and_language() {
        let inputs = vec![
            mux_input(
                r"D:\Videos\Film_video.m2ts",
                vec![
                    track(0, "video", "h264", "", 0),
                    track(1, "audio", "ac3", "eng", 250),
                ],
            ),
            mux_input(
                r"D:\Videos\Film_subtitle.sup",
                vec![track(0, "subtitle", "hdmv_pgs_subtitle", "deu", 0)],
            ),
        ];
        let a = joined(&build_mux_args(&inputs, "", r"D:\Videos\Film_muxed.m2ts"));
        // The same file opens twice: its tracks have different delays.
        assert_eq!(
            a.matches("-i D:\\Videos\\Film_video.m2ts").count(),
            2,
            "{}",
            a
        );
        assert!(a.contains("-itsoffset 0.250"), "{}", a);
        assert!(a.contains("-map 0:0"), "{}", a);
        assert!(a.contains("-map 1:1"), "{}", a);
        assert!(a.contains("-map 2:0"), "{}", a);
        assert!(a.contains("-c copy"), "{}", a);
        assert!(a.contains("-metadata:s:a:0 language=eng"), "{}", a);
        assert!(a.contains("-metadata:s:s:0 language=deu"), "{}", a);
        assert!(a.ends_with("D:\\Videos\\Film_muxed.m2ts"), "{}", a);
        assert!(!a.contains("-movflags"), "{}", a);
        let mp4 = joined(&build_mux_args(&inputs, "", "out.mp4"));
        assert!(mp4.contains("-movflags +faststart"), "{}", mp4);
    }

    #[test]
    fn mux_args_normalise_negative_delays_and_skip_unticked_tracks() {
        let mut inputs = vec![mux_input(
            "a.mkv",
            vec![
                track(0, "video", "h264", "", -500),
                track(1, "audio", "aac", "", 0),
            ],
        )];
        inputs[0].streams[1].selected = false;
        let a = joined(&build_mux_args(&inputs, "", "out.mkv"));
        assert!(!a.contains("-itsoffset"), "{}", a);
        assert!(a.contains("-map 0:0"), "{}", a);
        assert!(!a.contains("-map 0:1"), "{}", a);
        // A mixed set keeps the relative 500 ms: earliest at 0, later 0.5 s.
        let inputs = vec![
            mux_input("a.mkv", vec![track(0, "video", "h264", "", -500)]),
            mux_input("b.ac3", vec![track(0, "audio", "ac3", "", 0)]),
        ];
        let a = joined(&build_mux_args(&inputs, "", "out.mkv"));
        assert!(a.contains("-itsoffset 0.500 -i b.ac3"), "{}", a);
        assert!(!a.contains("-itsoffset -"), "{}", a);
    }

    #[test]
    fn mux_segment_args_split_like_tsmuxer() {
        let inputs = vec![mux_input(
            "a.m2ts",
            vec![track(0, "video", "h264", "", 0)],
        )];
        let a = joined(&build_mux_segment_args(
            &inputs,
            "",
            r"D:\V\a_%03d.m2ts",
            600.0,
        ));
        assert!(a.contains("-f segment"), "{}", a);
        assert!(a.contains("-segment_time 600"), "{}", a);
        assert!(a.contains("-segment_format mpegts"), "{}", a);
        assert!(a.contains("-reset_timestamps 1"), "{}", a);
        assert!(!a.contains("-movflags"), "{}", a);
        assert!(a.ends_with(r"D:\V\a_%03d.m2ts"), "{}", a);
    }

    #[test]
    fn tsmuxer_chapters_become_ffmetadata() {
        let text = "CHAPTER01=00:00:00.000\nCHAPTER01NAME=Intro\nCHAPTER02=00:01:00.000\nCHAPTER02NAME=Second\n";
        let meta = chapter_metadata_text(text, 120.0).unwrap();
        assert!(meta.starts_with(";FFMETADATA1"), "{}", meta);
        assert!(meta.contains("START=0\nEND=60000"), "{}", meta);
        assert!(meta.contains("title=Intro"), "{}", meta);
        assert!(meta.contains("START=60000\nEND=120000"), "{}", meta);
        let already = ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\n";
        assert_eq!(chapter_metadata_text(already, 10.0).unwrap(), already);
        assert!(chapter_metadata_text("hello", 10.0).is_none());
        assert_eq!(parse_hhmmss("01:02:03.500"), Some(3723.5));
        assert_eq!(parse_hhmmss("02:03"), Some(123.0));
        assert!(mux_output_suggestion(r"D:\V\Film.m2ts").ends_with("Film_muxed.m2ts"));
        assert_eq!(fmt_clock(3725.0), "1:02:05");
        assert_eq!(fmt_clock(65.0), "1:05");
    }

    #[test]
    fn stream_listing_and_demux_names() {
        let flat = "streams.stream.0.index=0\nstreams.stream.0.codec_name=\"h264\"\nstreams.stream.0.codec_type=\"video\"\nstreams.stream.0.width=1920\nstreams.stream.0.height=1080\nstreams.stream.1.index=1\nstreams.stream.1.codec_name=\"ac3\"\nstreams.stream.1.codec_type=\"audio\"\nstreams.stream.1.channels=6\nstreams.stream.1.tags.language=\"eng\"\nstreams.stream.2.index=2\nstreams.stream.2.codec_name=\"hdmv_pgs_subtitle\"\nstreams.stream.2.codec_type=\"subtitle\"\nstreams.stream.2.tags.language=\"eng\"\n";
        let streams = parse_streams_flat(flat);
        assert_eq!(streams.len(), 3);
        assert_eq!(streams[0].kind, "video");
        assert_eq!(streams[0].width, 1920);
        assert_eq!(streams[1].channels, 6);
        assert_eq!(streams[1].language, "eng");
        let names = demux_output_paths(r"D:\Films\Film.mts", r"D:\Out", &streams);
        assert!(names[0].ends_with("Film_video.h264"), "{:?}", names);
        assert!(names[1].ends_with("Film_audio_1.ac3"), "{:?}", names);
        assert!(names[2].ends_with("Film_subtitle_1.sup"), "{:?}", names);
        // Unticked streams get no file.
        let mut off = streams.clone();
        off[1].selected = false;
        let names2 = demux_output_paths(r"D:\Films\Film.mts", r"D:\Out", &off);
        assert!(names2[1].is_empty(), "{:?}", names2);
        assert!(names2[2].ends_with("Film_subtitle_1.sup"), "{:?}", names2);
        // ffmpeg -i fallback listing.
        let text = "  Stream #0:0[0x1011]: Video: h264 (High) ([27][0][0][0] / 0x001B), yuv420p, 1920x1080 [SAR 1:1 DAR 16:9], 25 fps\n  Stream #0:1(eng): Audio: ac3 ([129][0][0][0] / 0x0081), 48000 Hz, 5.1(side), fltp, 448 kb/s\n  Stream #0:2(eng): Subtitle: hdmv_pgs_subtitle ([144][0][0][0] / 0x0090)\n";
        let f = parse_streams_ffmpeg(text);
        assert_eq!(f.len(), 3, "{:?}", f);
        assert_eq!(f[0].codec, "h264");
        assert_eq!((f[0].width, f[0].height), (1920, 1080));
        assert_eq!(f[1].channels, 6);
        assert_eq!(f[1].language, "eng");
        assert_eq!(f[2].kind, "subtitle");
    }

    #[test]
    fn ts_byte_split_and_join_round_trip() {
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_tssplit_{}", std::process::id());
        let src = dir.join(format!("{}.mts", stem));
        // 100 TS packets (188 bytes each) with a visible byte pattern.
        let mut bytes: Vec<u8> = Vec::new();
        for i in 0..(188u32 * 100) {
            bytes.push((i % 251) as u8);
        }
        std::fs::write(&src, &bytes).unwrap();
        let src_s = src.to_string_lossy().to_string();
        // Ask for ~5000-byte parts: rounded up to whole packets (27*188).
        let parts = split_ts_file(&src_s, 5000).unwrap();
        assert_eq!(parts.len(), 4, "{:?}", parts);
        assert_eq!(std::fs::metadata(&parts[0]).unwrap().len(), 27 * 188);
        assert_eq!(std::fs::metadata(&parts[3]).unwrap().len(), 19 * 188);
        // Numbered-part discovery finds them in order from any part.
        assert_eq!(find_numbered_parts(&parts[0]), parts);
        assert_eq!(collect_named_parts(&src_s), parts);
        assert!(joined_output_path(&parts[0]).ends_with(&format!("{}_joined.mts", stem)));
        // Joining the parts back together reproduces the original bytes.
        let joined_path = dir.join(format!("{}_joined.mts", stem));
        join_files_binary(&parts, &joined_path.to_string_lossy()).unwrap();
        assert_eq!(std::fs::read(&joined_path).unwrap(), bytes);
        for f in &parts {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_file(&joined_path);
        let _ = std::fs::remove_file(&src);
    }

    #[test]
    fn real_ffmpeg_muxer_window_mux_with_cut_and_pids() {
        // Skips (passes) without ffmpeg. With it: a camera-style .mts is
        // probed (tracks get their PIDs for the tsMuxeR meta file), then
        // muxed to MKV with the Split & cut tab's cut (2 s .. 6 s).
        let Some(ff) = find_tool("ffmpeg") else { return };
        let probe = find_tool("ffprobe").unwrap_or_default();
        let dir = std::env::temp_dir();
        let src = dir.join(format!("media_encoder_mxcut_{}.mts", std::process::id()));
        let out = dir.join(format!("media_encoder_mxcut_{}.mkv", std::process::id()));
        let made = std::process::Command::new(&ff)
            .args([
                "-y", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=25:duration=10",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=10",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "25",
                "-c:a", "ac3", "-ar", "48000",
            ])
            .arg(&src)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !made {
            return;
        }
        let src_s = src.to_string_lossy().to_string();
        let streams = probe_streams(&src_s, &probe, &ff).expect("streams");
        if !probe.is_empty() {
            // ffmpeg's own .mts files put video on PID 0x100, audio on 0x101.
            assert!(streams.iter().any(|s| s.kind == "video" && s.track_id == 0x100), "{:?}", streams);
            assert!(streams.iter().any(|s| s.kind == "audio" && s.track_id == 0x101), "{:?}", streams);
        }
        let input = MuxInput { path: src_s.clone(), streams, duration_secs: 10.0, size_bytes: 0, error: String::new() };
        let job = SplitterJob {
            mode: "mux".into(),
            source: src_s.clone(),
            audio: String::new(),
            subtitle: String::new(),
            files: Vec::new(),
            output: out.to_string_lossy().to_string(),
            split_by: "none".into(),
            segment_secs: 0.0,
            parts: 1,
            size_mb: 1,
            streams: Vec::new(),
            mux_inputs: vec![input],
            chapters: String::new(),
            cut: Some((2.0, 6.0)),
        };
        let (tx, rx) = mpsc::channel();
        run_splitter_job(job, ff.clone(), probe.clone(), tx);
        let done = rx.try_iter().find_map(|m| match m {
            SplitMsg::Done(ok, msg) => Some((ok, msg)),
            _ => None,
        });
        let (ok, msg) = done.expect("finished");
        assert!(ok, "{}", msg);
        let d = probe_duration_secs(&out.to_string_lossy(), &probe);
        assert!(d > 3.0 && d < 5.5, "cut length {}", d);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn real_ffmpeg_split_join_combine_mts_end_to_end() {
        // Skips (passes) when ffmpeg is not on this machine; where it
        // is, this drives the real splitter/muxer (run_splitter_job):
        // make a camera-style .mts, split it by time (stream copy),
        // join the parts back, and combine a video-only + audio-only
        // pair the other way.
        let Some(ff) = find_tool("ffmpeg") else { return };
        let probe = find_tool("ffprobe").unwrap_or_default();
        let dir = std::env::temp_dir();
        let stem = format!("media_encoder_spx_{}", std::process::id());
        let src = dir.join(format!("{}.mts", stem));
        let run = |args: &[&str]| {
            std::process::Command::new(&ff)
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        let made = run(&[
            "-y", "-f", "lavfi", "-i", "testsrc=size=1280x720:rate=25:duration=12",
            "-f", "lavfi", "-i", "sine=frequency=440:duration=12",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "25",
            "-c:a", "ac3", "-b:a", "384k", "-ar", "48000",
            &src.to_string_lossy(),
        ]);
        if !made {
            return;
        }
        let drain = |job: SplitterJob| -> (bool, String) {
            let (tx, rx) = mpsc::channel::<SplitMsg>();
            run_splitter_job(job, ff.clone(), probe.clone(), tx);
            let mut last = (false, String::new());
            while let Ok(msg) = rx.recv_timeout(Duration::from_secs(30)) {
                match msg {
                    SplitMsg::Progress(_) => {}
                    SplitMsg::Done(ok, m) => {
                        last = (ok, m);
                        break;
                    }
                }
            }
            last
        };
        // Split every 5 seconds by stream copy.
        let base = src.to_string_lossy().to_string();
        let (ok, msg) = drain(SplitterJob {
            mode: "split".into(),
            source: base.clone(),
            audio: String::new(),
            subtitle: String::new(),
            files: Vec::new(),
            output: base.clone(),
            split_by: "time".into(),
            segment_secs: 5.0,
            parts: 2,
            size_mb: 700,
            streams: Vec::new(),
            mux_inputs: Vec::new(),
            chapters: String::new(),
            cut: None,
        });
        assert!(ok, "split failed: {}", msg);
        let parts = collect_named_parts(&base);
        assert!(parts.len() >= 2, "parts {:?} ({})", parts, msg);
        // Join the parts back into one file and probe it.
        let joined_p = dir.join(format!("{}_joined.mts", stem));
        let joined_s = joined_p.to_string_lossy().to_string();
        let (ok2, msg2) = drain(SplitterJob {
            mode: "join".into(),
            source: String::new(),
            audio: String::new(),
            subtitle: String::new(),
            files: parts.clone(),
            output: joined_s.clone(),
            split_by: "time".into(),
            segment_secs: 600.0,
            parts: 2,
            size_mb: 700,
            streams: Vec::new(),
            mux_inputs: Vec::new(),
            chapters: String::new(),
            cut: None,
        });
        assert!(ok2, "join failed: {}", msg2);
        assert!(joined_p.is_file());
        if !probe.is_empty() {
            let dur = probe_duration_secs(&joined_s, &probe);
            assert!(dur > 9.0, "joined duration {}", dur);
        }
        // Combine a video-only file + the sound from the same source.
        let vonly = dir.join(format!("{}_video.mts", stem));
        let aonly = dir.join(format!("{}_audio.ac3", stem));
        let combined = dir.join(format!("{}_combined.mkv", stem));
        assert!(run(&[
            "-y", "-i", &src.to_string_lossy(), "-an", "-c", "copy",
            &vonly.to_string_lossy(),
        ]));
        assert!(run(&[
            "-y", "-i", &src.to_string_lossy(), "-vn", "-c", "copy",
            &aonly.to_string_lossy(),
        ]));
        let (ok3, msg3) = drain(SplitterJob {
            mode: "combine".into(),
            source: vonly.to_string_lossy().to_string(),
            audio: aonly.to_string_lossy().to_string(),
            subtitle: String::new(),
            files: Vec::new(),
            output: combined.to_string_lossy().to_string(),
            split_by: "time".into(),
            segment_secs: 600.0,
            parts: 2,
            size_mb: 700,
            streams: Vec::new(),
            mux_inputs: Vec::new(),
            chapters: String::new(),
            cut: None,
        });
        assert!(ok3, "combine failed: {}", msg3);
        if !probe.is_empty() {
            let out = std::process::Command::new(&probe)
                .args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0", &combined.to_string_lossy()])
                .output();
            if let Ok(out) = out {
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                assert!(s.contains("video") && s.contains("audio"), "streams: {}", s);
            }
        }
        // Mux: the tsMuxer-style input list puts the picture file and the
        // sound file into one file (the sound shifted by a delay).
        let vs = probe_streams(&vonly.to_string_lossy(), &probe, &ff).expect("video tracks");
        let as_ = probe_streams(&aonly.to_string_lossy(), &probe, &ff).expect("audio tracks");
        let muxed = dir.join(format!("{}_muxed.mkv", stem));
        let (ok5, msg5) = drain(SplitterJob {
            mode: "mux".into(),
            source: String::new(),
            audio: String::new(),
            subtitle: String::new(),
            files: Vec::new(),
            output: muxed.to_string_lossy().to_string(),
            split_by: "none".into(),
            segment_secs: 0.0,
            parts: 2,
            size_mb: 700,
            streams: Vec::new(),
            mux_inputs: vec![
                MuxInput {
                    path: vonly.to_string_lossy().to_string(),
                    streams: vs,
                    ..Default::default()
                },
                MuxInput {
                    path: aonly.to_string_lossy().to_string(),
                    streams: as_,
                    ..Default::default()
                },
            ],
            chapters: String::new(),
            cut: None,
        });
        assert!(ok5, "mux failed: {}", msg5);
        if !probe.is_empty() {
            let out = std::process::Command::new(&probe)
                .args(["-v", "error", "-show_entries", "stream=codec_type", "-of", "csv=p=0", &muxed.to_string_lossy()])
                .output();
            if let Ok(out) = out {
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                assert!(s.contains("video") && s.contains("audio"), "muxed streams: {}", s);
            }
        }
        for f in &parts {
            let _ = std::fs::remove_file(f);
        }
        // Demux: list the streams inside the source and extract them all.
        let streams = probe_streams(&base, &probe, &ff).expect("stream list");
        assert!(streams.iter().any(|s| s.kind == "video"), "{:?}", streams);
        assert!(streams.iter().any(|s| s.kind == "audio"), "{:?}", streams);
        let demux_dir = dir.join(format!("{}_demux", stem));
        let (ok4, msg4) = drain(SplitterJob {
            mode: "demux".into(),
            source: base.clone(),
            audio: String::new(),
            subtitle: String::new(),
            files: Vec::new(),
            output: demux_dir.to_string_lossy().to_string(),
            split_by: "time".into(),
            segment_secs: 600.0,
            parts: 2,
            size_mb: 700,
            streams: streams.clone(),
            mux_inputs: Vec::new(),
            chapters: String::new(),
            cut: None,
        });
        assert!(ok4, "demux failed: {}", msg4);
        let extracted: Vec<std::path::PathBuf> = std::fs::read_dir(&demux_dir)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        assert!(extracted.len() >= 2, "extracted {:?} ({})", extracted, msg4);
        for f in &extracted {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_dir(&demux_dir);
        for f in [
            &src,
            &joined_p,
            &vonly,
            &aonly,
            &combined,
            &muxed,
        ] {
            let _ = std::fs::remove_file(f);
        }
    }
}
