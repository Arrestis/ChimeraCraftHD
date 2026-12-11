# ChimeraCraftHD

A free, open-source media encoder with a DTS-HD and Dolby Atmos audio suite built in. Grown out of
[ChimeraCraft](https://github.com/Arrestis/ChimeraCraft); written in Rust with [egui](https://github.com/emilk/egui).

![The media encoder](docs/media-encoder.png)

The **HD Audio** tab recreates an HD audio authoring suite: Encoder, Dolby Atmos, StreamPlayer and StreamTools.

![The HD Audio tab](docs/hd-audio.png)

Not made or endorsed by DTS or Dolby.

## Download

Everything is on the [releases page](https://github.com/Arrestis/ChimeraCraftHD/releases/latest).

| Computer | File ending in |
|---|---|
| Windows 10 or 11, most PCs | `windows-x64.msi` (or `.zip`, nothing to install) |
| Windows 10, 32-bit | `windows-x86.msi` or `.zip` |
| Windows 11 on ARM (Snapdragon) | `windows-arm64.msi` or `.zip` |
| Mac, Intel or Apple silicon, macOS 11 or later | `macos-universal.dmg` (smaller ones: `macos-apple-silicon`, `macos-intel`) |
| Debian, Ubuntu, Mint, Pop!_OS, Raspberry Pi OS | `.deb` |
| Fedora, RHEL, Rocky, Alma, openSUSE | `.rpm` |
| Arch, Manjaro, EndeavourOS | `.pkg.tar.zst` |
| Any other desktop Linux with glibc (not Alpine) | `.AppImage` or `.tar.gz` |

Linux files come for `x64` (most PCs), `x86` (32-bit PCs), `arm64` (64-bit Raspberry Pi and ARM laptops) and `armhf` (32-bit Raspberry Pi 2
and later). The 32-bit versions can run short of memory on feature-length HD audio.

The programs aren't signed. Windows: choose **More info > Run anyway**. Mac: after the first try, choose **Open Anyway** in System
Settings > Privacy & Security.

## Build it

With [Rust](https://rustup.rs) installed:

    cargo run                     # opens the window
    cargo test --workspace        # all tests

On Linux, install `libasound2-dev` and `pkg-config` first. A development build started with no options opens its window as a separate
process and finishes with 0, like the DTS launcher; `--gui <options>` runs the window directly.

[FFmpeg](https://ffmpeg.org) is optional, and needed for converting media, Dolby Atmos, other kinds of input file, and real DTS cores.

## How the tabs work together

- **Edit > Open Selected in HD Audio** sends the sound of the selected queue file to the HD Audio encoder.
- **Add to Muxer** in the HD Audio queue sends finished files to the Muxer, to join with video.
- HD Audio encodes carry on while the other tab shows, and closing the program asks first. Playback stops when you leave the tab.

## Open source

Everything here is free software under the GNU GPL, version 3 or later (`LICENSE`); every library it uses has an open-source license
too. The HD Audio part holds no DTS or Dolby code: it's written from the public ETSI standards TS 102 114 (DTS), TS 102 366 and
TS 103 420 (Dolby Digital Plus and Atmos). DTS and Dolby are trademarks of their owners, who may hold patents on the formats.

| Output | Status |
|---|---|
| DTS-HD Master Audio, 48 and 96 kHz | Real. FFmpeg decodes every sample exactly. A DTS core is added at 48 kHz when FFmpeg is installed. |
| DTS Digital Surround and ES Matrix | Real, through FFmpeg, for mono, stereo, 4.0 (L R Ls Rs), 5.0 and 5.1. |
| Master Audio at 192 kHz, High Resolution, 96/24, ES Discrete, Express | Stand-in. Plays in this program only. |
| Dolby Atmos (Dolby Digital Plus) | Real. Checked with an independent decoder. Unsigned: Dolby-certified equipment plays it as ordinary surround. |
| Atmos master (DAMF) | For Dolby's own encoder. Not yet tried with it. |

None of this has been tried on DTS or Dolby hardware.

## Structure

| Where | What it holds |
|---|---|
| `src/` | the media encoder; `src/launch.rs` starts the program, `src/hd_tab.rs` is the HD Audio tab |
| `hd-suite/src/formats.rs`, `timecode.rs`, `settings.rs` | the suite's rules, timecode and settings |
| `hd-suite/src/audio.rs`, `autoimport.rs`, `import.rs` | input files |
| `hd-suite/src/xll.rs` | real DTS-HD Master Audio frames |
| `hd-suite/src/joc.rs`, `atmos.rs` | the Dolby Atmos encoder, Atmos masters |
| `hd-suite/src/codec.rs` | `FrameCodec`, the plug-in point for a DTS library, and the stand-in |
| `hd-suite/src/container.rs`, `streamtools.rs`, `pbr.rs` | stream files and the stream tools |
| `hd-suite/src/encode.rs`, `queue.rs`, `folder.rs` | encoding, the job queue, batch mode |
| `hd-suite/src/player.rs`, `external.rs` | playback; FFmpeg and AAF (placeholder tracks for now) |
| `hd-suite/src/ui/` | the tab's screens |

`MECHANICS.md` lists the original's rules and where each was read. `MIGRATION.md` is about the Blu-ray engine.
