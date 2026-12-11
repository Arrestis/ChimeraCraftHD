//! Subtitle parsing: SRT and ASS/SSA into timed events for PGS encoding.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleEvent {
    pub start_ms: u64,
    pub end_ms: u64,
    /// Already wrapped lines, tags removed.
    pub lines: Vec<String>,
}

impl SubtitleEvent {
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

/// Strip SRT HTML-ish tags and ASS override blocks, decode entities.
fn clean_text(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => {
                // skip to '>' (SRT styling tags)
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n == '>' {
                        break;
                    }
                }
            }
            '{' => {
                // skip to '}' (ASS override tags)
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n == '}' {
                        break;
                    }
                }
            }
            '\\' => match chars.peek().copied() {
                Some('N') | Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('h') => {
                    chars.next();
                    out.push(' ');
                }
                _ => out.push('\\'),
            },
            '&' => {
                let mut ent = String::new();
                while let Some(&n) = chars.peek() {
                    if n == ';' || ent.len() > 6 {
                        chars.next();
                        break;
                    }
                    ent.push(n);
                    chars.next();
                }
                match ent.as_str() {
                    "amp" => out.push('&'),
                    "lt" => out.push('<'),
                    "gt" => out.push('>'),
                    "nbsp" => out.push(' '),
                    _ => {
                        out.push('&');
                        out.push_str(&ent);
                    }
                }
            }
            _ => out.push(c),
        }
    }
    out
}

fn event_from(start_ms: u64, end_ms: u64, text: &str) -> Option<SubtitleEvent> {
    let clean = clean_text(text);
    let lines: Vec<String> = clean
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let end_ms = if end_ms <= start_ms {
        start_ms + 1000
    } else {
        end_ms
    };
    Some(SubtitleEvent {
        start_ms,
        end_ms,
        lines,
    })
}

/// Parse a `.srt` file.
pub fn parse_srt(text: &str) -> Vec<SubtitleEvent> {
    let mut events = Vec::new();
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for block in normalized.split("\n\n") {
        let block = block.trim_matches('\n');
        if block.trim().is_empty() {
            continue;
        }
        let mut lines = block.lines();
        let mut timing: Option<(u64, u64)> = None;
        let mut body: Vec<&str> = Vec::new();
        for line in lines.by_ref() {
            if line.contains("-->") {
                let mut parts = line.split("-->");
                let a = parts.next().unwrap_or("").trim();
                let b = parts
                    .next()
                    .unwrap_or("")
                    .trim()
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                if let (Some(s), Some(e)) = (
                    super::chapters::parse_timestamp(a),
                    super::chapters::parse_timestamp(b),
                ) {
                    timing = Some((s, e));
                    body.extend(lines.by_ref());
                    break;
                }
            }
        }
        if let Some((s, e)) = timing {
            if let Some(ev) = event_from(s, e, &body.join("\n")) {
                events.push(ev);
            }
        }
    }
    events.sort_by_key(|e| e.start_ms);
    events
}

/// Parse `h:mm:ss.cc` (ASS centiseconds).
fn parse_ass_time(s: &str) -> Option<u64> {
    let t = s.trim();
    let parts: Vec<&str> = t.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: u64 = parts[0].parse().ok()?;
    let m: u64 = parts[1].parse().ok()?;
    let (sec, cs) = match parts[2].split_once('.') {
        Some((a, b)) => (a, b),
        None => (parts[2], "0"),
    };
    let s: u64 = sec.parse().ok()?;
    let cs: u64 = format!("{:0<2}", cs.chars().take(2).collect::<String>())
        .parse()
        .ok()?;
    Some(((h * 60 + m) * 60 + s) * 1000 + cs * 10)
}

/// Parse `.ass` / `.ssa`.
pub fn parse_ass(text: &str) -> Vec<SubtitleEvent> {
    let mut events = Vec::new();
    let mut in_events = false;
    let mut fmt: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_events = line.eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Format:") {
            fmt = rest.split(',').map(|s| s.trim().to_lowercase()).collect();
            continue;
        }
        if let Some(rest) = line.strip_prefix("Dialogue:") {
            let n = fmt.len().max(1);
            let parts: Vec<&str> = rest.splitn(n, ',').collect();
            let idx = |name: &str, default: usize| {
                fmt.iter().position(|f| f == name).unwrap_or(default)
            };
            let start = parts.get(idx("start", 1)).and_then(|s| parse_ass_time(s));
            let end = parts.get(idx("end", 2)).and_then(|s| parse_ass_time(s));
            let text = parts.get(idx("text", n - 1)).copied().unwrap_or("");
            if let (Some(s), Some(e)) = (start, end) {
                if let Some(ev) = event_from(s, e, text) {
                    events.push(ev);
                }
            }
        }
    }
    events.sort_by_key(|e| e.start_ms);
    events
}

/// Parse by extension, with a content sniff as fallback.
pub fn parse_subtitles(path: &str, text: &str) -> Vec<SubtitleEvent> {
    let lower = path.to_lowercase();
    if lower.ends_with(".ass") || lower.ends_with(".ssa") {
        parse_ass(text)
    } else if lower.ends_with(".srt") {
        parse_srt(text)
    } else if text.contains("[Events]") {
        parse_ass(text)
    } else {
        parse_srt(text)
    }
}

/// Shift every event by `offset_ms` (positive = later), dropping events
/// that would start before zero, and keeping at least 200 ms duration.
pub fn apply_offset(events: &mut [SubtitleEvent], offset_ms: i64) {
    if offset_ms == 0 {
        return;
    }
    for ev in events.iter_mut() {
        let shift = |t: u64| -> u64 {
            let v = t as i64 + offset_ms;
            v.max(0) as u64
        };
        ev.start_ms = shift(ev.start_ms);
        ev.end_ms = shift(ev.end_ms).max(ev.start_ms + 200);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_with_index_tags_and_multiline() {
        let srt = "1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Hello</i> &amp; welcome\r\nsecond line\r\n\r\n2\r\n00:00:04,000 --> 00:00:05,000\r\nBye\r\n";
        let ev = parse_srt(srt);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].start_ms, 1000);
        assert_eq!(ev[0].end_ms, 3500);
        assert_eq!(ev[0].lines, vec!["Hello & welcome", "second line"]);
        assert_eq!(ev[1].text(), "Bye");
    }

    #[test]
    fn srt_without_index_and_with_dot_millis() {
        let srt = "00:00:02.000 --> 00:00:03.000\nHi\n";
        let ev = parse_srt(srt);
        assert_eq!(ev[0].start_ms, 2000);
    }

    #[test]
    fn ass_events_with_override_tags_and_commas() {
        let ass = "[Script Info]\nTitle: t\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.50,0:00:04.00,Default,,0,0,0,,{\\i1}Hello, world\\Nsecond{\\i0}\n";
        let ev = parse_ass(ass);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].start_ms, 1500);
        assert_eq!(ev[0].end_ms, 4000);
        assert_eq!(ev[0].lines, vec!["Hello, world", "second"]);
    }

    #[test]
    fn offset_clamps_at_zero() {
        let mut ev = vec![SubtitleEvent {
            start_ms: 500,
            end_ms: 1500,
            lines: vec!["x".into()],
        }];
        apply_offset(&mut ev, -1000);
        assert_eq!(ev[0].start_ms, 0);
        assert!(ev[0].end_ms >= 200);
    }

    #[test]
    fn sniffing_picks_the_right_parser() {
        let ass = "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:02.00,Hi\n";
        let ev = parse_subtitles("captions.txt", ass);
        assert_eq!(ev.len(), 1);
    }
}
