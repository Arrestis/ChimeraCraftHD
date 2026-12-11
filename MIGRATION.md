# Blu-ray authoring engine - migration plan

This documents the engine upgrade that lives in `src/bd/`. It is an
**additive** layer: the existing queue, presets, watch folders, splitter and
export settings keep their public behaviour and configuration fields. The
new Blu-ray, lacing, subtitle and chapter options are opt-in through the
`Blu-ray Authoring` window.

## 1. Audit: replaced vs. extended

| Area | Before | After | Backward compatibility |
|---|---|---|---|
| Flat encode settings (`Job`) | One struct with format, quality, audio labels | `bd::config::BdProject` typed tree | `LegacyEncodeSettings` mirrors the old fields; `BdProject::from_legacy` maps them |
| Stream pairing | AC-3/TrueHD handled as separate labels | `bd::lacing` native TrueHD+AC-3 lacer / paired mode | Old labels still select the track; lacing is opt-in |
| Chapters | Free text passed to ffmpeg | `bd::chapters` parses 4 formats and aligns to IDR | Muxer path unchanged; the Blu-ray path is new |
| Subtitles | Copied/muxed as-is | `bd::subtitles` + `bd::pgs` convert SRT/ASS to PGS | Existing muxing path unchanged |
| Audio | ffmpeg CLI only | Native WAV decode / sinc resample / LPCM BE writer, plus FFmpeg library probe | ffmpeg queue path unchanged |
| Video | ffmpeg CLI (`libx264` wrapper) | Direct libx264 runtime integration + encode plan fallback | ffmpeg path unchanged |
| Authoring output | Notes/manifest text | serde JSON manifest + tsMuxeR `.meta` | Existing authoring export still works |

Nothing was removed. The old `Job` fields (`format`, `quality`,
`audio_codec`, `audio_channels`, `bitrate_kbps`, ...) keep their meaning and
are mapped by the adapter.

## 2. Module map

| Module | Responsibility | Replaces |
|---|---|---|
| `bd::config` | Typed, serde project config; validation; level/VBV/GOP rules; legacy adapter | ad-hoc string fields |
| `bd::x264` | libx264 loaded at runtime (opaque API); parameter validation and SPS/PPS headers; x265 probe | shelling out for parameter knowledge |
| `bd::ffmpeg` | FFmpeg library probe, encoder availability, codec argument builders | hand-written codec strings |
| `bd::audio` | WAV decode, polyphase Kaiser-windowed sinc resampler, 16/24-bit big-endian PCM, track preparation | ad-hoc audio pairing |
| `bd::lacing` | AC-3 frame parser, TrueHD block splitter, interleaved `.thd+ac3`, paired streams + sync CSV | external pairing tools |
| `bd::chapters` | Chapter formats, IDR scan, keyframe alignment, chapter writer | free-text chapters |
| `bd::subtitles` | SRT/ASS parsing, offsets | none (new) |
| `bd::pgs` | PGS `.sup` encoder: font raster, RLE, PCS/WDS/PDS/ODS/END | none (new) |
| `bd::manifest` | serde manifest, tsMuxeR `.meta` generator | notes text file |
| `bd::pipeline` | End-to-end authoring run into a folder | manual steps |
| `bd::ui` | The in-app Blu-ray Authoring window | none (new) |

## 3. Cargo dependencies and FFI

```toml
[dependencies]
# already present
eframe = "0.27.2"
egui = "0.27.2"
clap = { version = "4.0", features = ["derive"] }
image = "0.24"
# added for the Blu-ray engine
serde = { version = "1", features = ["derive"] } # typed config + manifest
serde_json = "1"                                # manifest on disk
libloading = "0.8"                              # runtime-loaded libx264/libx265/FFmpeg
ab_glyph = "0.2"                                # text rasterising for PGS bitmaps
```

No native library is linked at build time:

- **libx264 / libx265** are opened at runtime (`libx264.dll`,
  `libx264.so.164`, ... or `$X264_LIBRARY` / `$X265_LIBRARY`). Only the
  opaque-pointer API is used (`x264_param_alloc`, `x264_param_parse`,
  `x264_encoder_open`, `x264_encoder_headers`), never the layout of
  `x264_param_t`, so it is safe across x264 versions.
- **FFmpeg** (`avcodec`, `avformat`, `avutil`, `swresample`) is probed the
  same way for its version and encoder list.
- When a library is missing the pipeline writes a complete encode plan and
  (optionally) copies an elementary stream, so authoring output is never
  empty. The UI shows which engines are ready.

Build: `cargo build` (Rust 1.70+). Tests: `cargo test`.

## 4. Typed configuration

```rust
use chimeracraft::bd::config::{BdProject, VideoCodec, AudioCodec};

let mut p = BdProject::demo();
p.video.codec = VideoCodec::X264;   // strict HD Blu-ray default
p.video.bitrate_kbps = 25_000;
p.video.level = "4.1".into();
p.audio[0].codec = AudioCodec::TrueHd;
p.audio[0].core_source = "main_core.ac3".into();
p.lacing.mode = LacingMode::Interleave;
let errors = p.validate();
let notes = p.notes();
```

Every struct is `#[serde(default)]`, so a manifest written by an older
build still loads and new fields fall back to their defaults.

## 5. Video engine

`VideoConfig::x264_params()` produces the Blu-ray set:

- `nal-hrd=vbr`, `vbv-maxrate`/`vbv-bufsize`/`vbv-init=0.9`
- `profile high`, `level 4.1`, `slices 4`, `aud 1`, `pic-struct 1`
- framerate-locked GOP (`keyint = min-keyint = round(fps)`, `scenecut 0`,
  closed GOP), `bframes`, `ref`
- two-pass VBR (`pass`, `stats`) or CRF/ABR
- BT.709 colour tags

Level ceilings are checked in `VideoConfig::validate()` (H.264 Level 4.1
with the disc's 40 Mbps HD cap, VBV buffer 30 Mbit). UHD uses the
`libx265` path (`VideoCodec::X265`).

**Known limit:** frame-level x264 encoding needs `x264_picture_t`, whose
layout is version-dependent; we deliberately do not guess it. With libx264
present the app validates the parameter set against the real encoder and
writes its SPS/PPS. Frames are encoded by the existing FFmpeg queue path
or by the in-app plan.

## 6. Audio and lacing

- Native PCM path: RIFF/WAVE decode (PCM 8/16/24/32, float 32/64,
  WAVE_FORMAT_EXTENSIBLE) -> polyphase windowed-sinc resample to 48/96 kHz
  -> 16/24-bit big-endian LPCM.
- AC-3 frames are parsed exactly (sync, `fscod`, `frmsizecod`, bitrate
  table, 1536 samples) and validated.
- TrueHD is split into blocks at major-sync boundaries; AC-3 is the clock.
  `lace_interleaved` writes `.thd+ac3`; `lace_paired` keeps the streams
  separate and writes `sync.csv` (frame, time, offsets).
- `AudioTrackConfig` adds language, role, per-track offset (written to the
  meta as `timeshift`), bitrate and channel count. TrueHD is documented as
  5.1-max; LPCM carries 7.1.

## 7. Chapters, subtitles, authoring

- Chapters: OGM/tsMuxeR, ffmetadata, plain text; IDR scan of an H.264
  Annex-B stream; snap to previous/nearest/next keyframe; collisions move
  forward; warnings for <1 s spacing.
- Subtitles: SRT and ASS parsing, offsets, line wrapping, PGS encoding
  with PCS/WDS/PDS/ODS/END segments and 90 kHz timestamps.
- Output: elementary/laced/subtitle streams, chapter list,
  `<disc>.manifest.json` (serde) and `<disc>.meta` for tsMuxeR.

## 8. UI and workflow

`File > Blu-ray Authoring...` (or the `Blu-ray` button in the queue
toolbar) opens four tabs: Video, Audio, Subtitles & Chapters, Output. The
Build button runs `bd::pipeline::run` and shows every file written,
warning and error. `--screenshot <png>` still works, and `--test-bd` opens
the window for picture checks.

## 9. Verification

- `cargo test` covers config validation and JSON round-trips, AC-3 parsing
  and lacing byte-preservation, TrueHD block splitting, chapter formats and
  alignment, SRT/ASS parsing, PGS RLE/segment order/timing, WAV round-trip,
  resampling, PCM byte order, meta generation and the pipeline end to end.
- The screenshot check confirms the app still starts and draws.

## 10. Remaining limits

- Full libx264/libx265 frame encoding needs the encoder's picture struct;
  the app integrates the parameter/headers side and plans frames for
  FFmpeg. This is stated in the UI.
- FFmpeg library audio encoding is probed and argument-mapped; the native
  PCM/AC-3/TrueHD path works without it.
- PGS text uses a system font (or a chosen font file); no styling beyond
  size, wrapping and a drop shadow.
- Authoring files are read into memory; very large sources need the
  streaming upgrade planned for a later round.
