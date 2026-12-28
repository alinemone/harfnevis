//! Recognized words -> readable text, subtitle-sized segments, export formats and search keys.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
    /// Written without a space before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub join: bool,
}

impl From<tinyasr::Word> for Word {
    fn from(w: tinyasr::Word) -> Word {
        let r = |x: f32| (x * 100.0).round() / 100.0;
        Word { text: w.text, start: r(w.start), end: r(w.end), join: w.join }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub start: f32,
    pub end: f32,
    pub text: String,
    /// Starts a new paragraph.
    #[serde(default)]
    pub para: bool,
    #[serde(default)]
    pub words: Vec<Word>,
}

/// The words as written, with the space before the first one (so pieces can be appended to each other).
pub fn join_words(words: &[Word]) -> String {
    let mut s = String::new();
    for w in words {
        if !w.join {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

/// Splits at sentence ends, paragraphs, pauses over 1 s, and 7 s of length (a comfortable subtitle).
pub fn segments(words: &[Word]) -> Vec<Segment> {
    fn flush(cur: &mut Vec<Word>, para: &mut bool, out: &mut Vec<Segment>) {
        let text = join_words(cur).split_whitespace().collect::<Vec<_>>().join(" ");
        if let (Some(first), Some(last), false) = (cur.first(), cur.last(), text.is_empty()) {
            out.push(Segment { start: first.start, end: last.end, text, para: *para, words: cur.clone() });
            *para = false;
        }
        cur.clear();
    }
    let (mut out, mut cur, mut para) = (Vec::new(), Vec::<Word>::new(), true);
    for w in words {
        // The paragraph model adds line breaks as words of their own.
        if w.text.trim().is_empty() {
            flush(&mut cur, &mut para, &mut out);
            para = para || w.text.contains('\n');
            continue;
        }
        if let (Some(first), Some(last)) = (cur.first(), cur.last())
            && !w.join
            && (w.start - last.end > 1.0 || w.end - first.start > 7.0)
        {
            flush(&mut cur, &mut para, &mut out);
        }
        cur.push(w.clone());
        if w.text.trim_end().ends_with(['.', '?', '!', '؟', '۔', '。', '？', '！']) {
            flush(&mut cur, &mut para, &mut out);
        }
    }
    flush(&mut cur, &mut para, &mut out);
    out
}

pub fn plain(segs: &[Segment]) -> String {
    let mut s = String::new();
    for g in segs {
        if !s.is_empty() {
            s.push_str(if g.para { "\n\n" } else { " " });
        }
        s.push_str(&g.text);
    }
    s
}

fn stamp(t: f32, sep: char) -> String {
    let ms = (f64::from(t.max(0.0)) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{sep}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn srt(segs: &[Segment]) -> String {
    segs.iter().enumerate().map(|(i, s)| format!("{}\n{} --> {}\n{}\n\n", i + 1, stamp(s.start, ','), stamp(s.end, ','), s.text)).collect()
}

pub fn vtt(segs: &[Segment]) -> String {
    let body: String = segs.iter().map(|s| format!("{} --> {}\n{}\n\n", stamp(s.start, '.'), stamp(s.end, '.'), s.text.replace("-->", "→"))).collect();
    format!("WEBVTT\n\n{body}")
}

/// Export by file extension: txt, srt, vtt, json.
pub fn export(segs: &[Segment], format: &str) -> Option<String> {
    Some(match format {
        "txt" => plain(segs) + "\n",
        "srt" => srt(segs),
        "vtt" => vtt(segs),
        "json" => serde_json::to_string_pretty(segs).unwrap_or_default(),
        _ => return None,
    })
}

/// One spelling for search: Arabic letters and digits as Persian/ASCII ones, no diacritics, half-space as space.
pub fn search_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'ي' | 'ى' => out.push('ی'),
            'ك' => out.push('ک'),
            'ة' | 'ۀ' => out.push('ه'),
            'أ' | 'إ' | 'ٱ' | 'آ' => out.push('ا'),
            'ؤ' => out.push('و'),
            '\u{64b}'..='\u{655}' | '\u{670}' | '\u{640}' => {}
            '۰'..='۹' => out.push((b'0' + (c as u32 - '۰' as u32) as u8) as char),
            '٠'..='٩' => out.push((b'0' + (c as u32 - '٠' as u32) as u8) as char),
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, start: f32, end: f32) -> Word {
        Word { text: text.into(), start, end, join: false }
    }

    #[test]
    fn splits_and_exports() {
        let nl = Word { text: "\n\n".into(), start: 1.0, end: 1.0, join: true };
        let s = segments(&[w("سلام", 0.0, 0.5), w("دنیا.", 0.5, 1.0), nl, w("بعد", 3661.5, 3662.0), w("مکث", 3664.0, 3664.5)]);
        assert_eq!(s.iter().map(|s| (s.text.as_str(), s.para)).collect::<Vec<_>>(), [("سلام دنیا.", true), ("بعد", true), ("مکث", false)]);
        assert_eq!(plain(&s), "سلام دنیا.\n\nبعد مکث");
        assert!(srt(&s).contains("2\n01:01:01,500 --> 01:01:02,000\nبعد\n"));
    }

    #[test]
    fn long_sentences_are_cut() {
        let words: Vec<Word> = (0..40).map(|i| w("کلمه", i as f32 * 0.5, i as f32 * 0.5 + 0.4)).collect();
        assert!(segments(&words).iter().all(|s| s.end - s.start <= 7.0));
    }

    #[test]
    fn one_spelling() {
        assert_eq!(search_key("مي‌شود، كِتاب ۱۲٣!"), search_key("می شود کتاب 123"));
    }
}
