# What the original does, and where it was read

The original is a 3.5 KB launcher (`dtshd.exe`) that starts a job queue (`DtsJobQueue.exe`) and a Java
program (`DTSEncoder.jar`), prints nothing and exits with 0. The rules below come from those parts.

| File | Short name below |
|---|---|
| dtshd.exe | launcher |
| DTSEncConfig.dll | config |
| DTSEncoder.jar | encoder |
| DTSToolFramewrk.exe | tools (decompiled where an address is given) |
| DtsJobQueue.exe / DTSHDVerify.exe | queue / verify (texts only) |
| conf/*.properties | conf |
| html user guide (an older edition) | guide |

## Launcher (launcher 0x401000)
Starts both programs with two CreateProcess calls, ignores its arguments, returns 0.
The rebuild first watches its window for 4 seconds, so that a start isn't taken for a failure.

## Starting values
- Suite: Blu-ray, Master Audio, 48000 Hz, layout 31 (7.1 Lss/Rss/Lsr/Rsr), 1509 kbps (config 0x10006060).
- Surround-only mode: DVD, Digital Surround, 48000, layout 19 (5.1), 1509 kbps (config 0x10001df0).

Choosing DVD always sets the stream type to Digital Surround first (config 0x10001e40, setEncConfigDestFormat).
The surround-only start is applied when that mode is switched on (config 0x10001df0, initEncConfig).

## Preferences (encoder UserPreferences$Member static initializer)
Auto Drive Space Check off, Auto Verify off, Auto PBR Analysis on, Broadcast WAVE Support off, all 7.1 layouts off, folder-based off.
Max Concurrent Encodes: the original starts at half the processors (encoder ConcurrentEncodesMenu). The request asks for cores - 1, so the build uses that.

## Drive space check (encoder DriveSpaceValidator.checkStorageRequirements)
Room needed = combined size of the input files x 8 / 10. The original warns and lets you go on; the build refuses and says how to switch the check off.

## Settings files (encoder TemplateSaveLoad, Downmix51Panel, Downmix20Panel, DownmixOptionsPanel: saveSettingsIntoFile)
Java properties. `settingsCompatibility` must be 2.5 or the file is refused. Stream types are stored by picture name
(DTS_MasterAudio.jpg and so on: Constants$StreamType), layouts and destinations by their menu text, bit rate in bit/s.
Downmix levels are tenths of a dB, -600 meaning off; phase is yes/no. The build reads and writes these (`hd-suite/src/props.rs`).

## When a choice stops being valid (config 0x10001c10)
Destination, stream type, layout and bit rate go to the **last** valid entry (the largest); sample rate to the **first**.
Menus list layouts largest first, so this is also "the first valid layout" the person sees.
The surround-only mode starts on DVD instead of the last destination, matching 0x10001df0.

## Bit rates, by number (config 0x100014c0), kbps
1 48, 2 64, 3 96, 4 128, 5 192, 6 255, 7 256, 8 318, 9 384, 10 447, 11 510, 12 639, 13 754, 14 768, 15 960,
16 1152, 17 1234, 18 1344, 19 1509, 20 2046, 21 2304, 22 2559, 23 2814, 24 3018, 25 3456, 26 3840, 27 4224,
28 4608, 29 4992, 30 5376, 31 5760. Number 0 is "no core" (lossless only).

## Stream types per destination (config 0x100060a0, 0x100060f0, 0x10006280, 0x100063c0, 0x100064b0)
Blu-ray 2-6; Secondary 1; DVD 2-4; Music Disc 2 and 4; Digital Delivery 1-6.
(1 Express, 2 Digital Surround, 3 96/24, 4 ES, 5 High Resolution, 6 Master Audio: encoder Constants$StreamType.)

## Sample rates (config 0x10001f40, 0x10002810, 0x10002ab0, 0x10002c80)
Express, Surround, ES: 48000. 96/24: 96000. High Resolution: 48000, 96000. Master Audio: 48000, 96000, 192000
(Digital Delivery: no 192000). Music Disc: 44100, plus 88200 for Surround.

## Layouts (names: encoder Constants$ChannelLayout; rules: config 0x10002000, 0x10002890, 0x10002b40, 0x10002d30)
Express 1-3. Surround 6-19 (DVD 4-19). 96/24 4-21 without 1.1 (DVD keeps 1.1). ES 20-23.
High Resolution at 48 kHz 10-31, at 96 kHz 6-31. Master Audio 4-31, at 192 kHz 6-19. Music Disc at 88.2 kHz 6, 7, 9.
Layout 8 is never offered. 24, 25, 26, 27, 29 and 30 are hidden unless "Display all 7.1" is on.

## Bit rates per combination (config 0x10002210, 0x10002900, 0x10002bf0, 0x10002f10)
Written out in `hd-suite/src/formats.rs`, function `bit_rates`.

## Checks before an encode (encoder validators)
- Lossless 6.x Matrix must be pre-mixed; pre-mixed and phase shift exclude each other (AudioSettingsValidator).
- DVD, 96 kHz, 754 kbps refuses Lt/Rt and mono. 6.x Discrete needs -31 dBFS. 96/24 core refuses Downmix to 2.0.
- 6.1 Discrete needs the Legacy Matrix outside DVD and Music Disc; lossy encodes need six equal 5.1 levels (DownmixSettingsValidator).
- Encode From/To order, drop-frame values, the 23:59:59:00 limit, Reference not after Start (TimecodesValidator).
- Same bit depth and sample rate, mono can't replace stereo (InputFilesValidator).

## Downmix defaults (conf/downmix51.properties, downmix20.properties)
Tenths of a dB; -600 means off. Copied as numbers into `Downmix::for_layout`.

## Stream tools (texts in tools; rules in guide 6.1-6.7)
Cuts fall on stream frames; Master Audio joins need 1 s of identical audio on both sides and equal reference times;
PBR analysis refuses lossy streams; smoothed files can't be edited. Core frames are 2012 bytes at 1509 kbps and 512 samples (guide, table 6-1).

## Peak bit rate (tools 0x403650, 0x418f30, 0x41c7f0, 0x41bc50, 0x41cea0, 0x41cdd0, 0x41ebe0)
- A frame's rate = (core bytes + extension bytes) x 8 / frame length (0x41bc50).
- Peak = largest single frame, / 1000, rounded up (0x41cea0). Average = (bits / time + 500) / 1000, rounded up (0x41cdd0, constant 0x4a7070).
- The graph has one value per timecode frame: the largest frame from floor(t1 / length) to floor(t2 / length) - 1, / 1000 rounded down (0x418f30, 0x403650). Frame 0 doesn't count.
- `.dtspbr`: the frame rate (" DROP" added for drop-frame, 0x40e6a0), then `timecode,kbps` lines.
- Every stretch at the peak is reported, from its first timecode to the first lower one (0x403650). Estimated: how the original's rounding makes "at the peak" true; the build compares with the graph's own highest value.

## Joining (tools 0x40b7d0 before the join, 0x40c0b0 the join itself)
- Streams are put in time order. Errors: same times 0x20, no common time 0x0e, overlap too short 0x1d, not identical 0x1c.
- The overlap must be at least the sample rate less 10 samples, that is 1 second (0x40b7d0). The join falls at the first pair of identical frames in it (0x40c0b0).
- The build follows the request instead: the person picks the join time, with 1 second of identical audio on both sides.

## Timecode order (encoder TimecodesValidator.validate)
Encode From >= Start; Encode To <= End; Encode From < Encode To; Reference <= Start; drop-frame rate and ";" must agree; at most 23:59:59:00.

## Estimated (looked for, not found)
- The coded audio itself. Master Audio follows the published DTS standard (`hd-suite/src/xll.rs`); types without a real encoder use this project's stand-in (`hd-suite/src/codec.rs`).
- Frame sizes of Express (4096 samples) and of 96/192 kHz streams (1024/2048).
- AAF automation.
- Meter colours and fall-back speed.
