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

/// "When I say `from`, write `to`": a name in its own spelling, or a longer text.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

fn letters(s: &str) -> String {
    search_key(s).replace(' ', "")
}

/// Applies the user's replacements to whole words. Punctuation after the words stays.
pub fn replace(words: &[Word], rules: &[Replacement]) -> Vec<Word> {
    let rules: Vec<(String, &str)> = rules.iter().map(|r| (letters(&r.from), r.to.as_str())).filter(|(f, _)| !f.is_empty()).collect();
    if rules.is_empty() {
        return words.to_vec();
    }
    let (mut out, mut i) = (Vec::with_capacity(words.len()), 0);
    while i < words.len() {
        let mut said = String::new();
        let mut best = None;
        for (n, w) in words[i..].iter().take(10).enumerate() {
            said.push_str(&letters(&w.text));
            if let Some((_, to)) = rules.iter().find(|(f, _)| *f == said) {
                best = Some((n, *to));
            }
        }
        if let Some((n, to)) = best {
            let last = &words[i + n];
            let end: String = last.text.chars().rev().take_while(|c| ".,،؟?!؛;:".contains(*c)).collect::<Vec<_>>().into_iter().rev().collect();
            let text = if to.ends_with(['.', '؟', '?', '!']) { to.to_string() } else { format!("{to}{end}") };
            out.push(Word { text, end: last.end, ..words[i].clone() });
            i += n + 1;
        } else {
            out.push(words[i].clone());
            i += 1;
        }
    }
    out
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

/// The whole text corrected by hand: every segment keeps its time and gets the words that now stand in its place.
pub fn corrected(segs: &[Segment], text: &str) -> Vec<Segment> {
    let old: Vec<(usize, &str)> = segs.iter().enumerate().flat_map(|(i, s)| s.text.split_whitespace().map(move |w| (i, w))).collect();
    let new: Vec<&str> = text.split_whitespace().collect();
    let same = |(a, b): &(&(usize, &str), &&str)| a.1 == **b;
    let head = old.iter().zip(&new).take_while(same).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(same).count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    // Longest common subsequence of what is between.
    let width = b.len() + 1;
    let mut common = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i * width + j] = if a[i].1 == b[j] { common[(i + 1) * width + j + 1] + 1 } else { common[(i + 1) * width + j].max(common[i * width + j + 1]) };
        }
    }
    let mut parts: Vec<Vec<&str>> = vec![Vec::new(); segs.len()];
    old[..head].iter().for_each(|(s, w)| parts[*s].push(w));
    let (mut i, mut j) = (0, 0);
    while j < b.len() {
        if i < a.len() && a[i].1 == b[j] {
            parts[a[i].0].push(b[j]);
            (i, j) = (i + 1, j + 1);
        } else if i < a.len() && common[(i + 1) * width + j] > common[i * width + j + 1] {
            i += 1;
        } else {
            // A new word stands where the next old one was.
            let at = a.get(i).or(a.last()).or(old.get(head.saturating_sub(1))).map_or(0, |(s, _)| *s);
            if let Some(p) = parts.get_mut(at) {
                p.push(b[j]);
            }
            j += 1;
            if i < a.len() && a.len() - i > b.len() - j {
                i += 1;
            }
        }
    }
    old[old.len() - tail..].iter().for_each(|(s, w)| parts[*s].push(w));
    let mut out: Vec<Segment> = Vec::new();
    for (s, words) in segs.iter().zip(parts) {
        let text = words.join(" ");
        if !text.is_empty() {
            let words = if text == s.text { s.words.clone() } else { Vec::new() };
            out.push(Segment { text, words, ..s.clone() });
        }
    }
    out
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
    fn corrections_keep_the_times() {
        let words = |t: f32, s: &str| s.split(' ').map(|x| w(x, t, t + 0.1)).collect::<Vec<_>>();
        let segs: Vec<Segment> = [(0.0, "سلام دنیا خوبی"), (5.0, "این متن قلط است"), (9.0, "پایان کار")]
            .map(|(t, s)| Segment { start: t, end: t + 1.0, text: s.into(), para: t == 0.0, words: words(t, s) })
            .to_vec();
        let texts = |x: &str| corrected(&segs, x).iter().map(|s| (s.start, s.text.clone(), s.words.is_empty())).collect::<Vec<_>>();
        let same = |t: f32, s: &str| (t, s.to_string(), false);
        assert_eq!(texts("سلام دنیا خوبی\nاین متن غلط است پایان کار"), [same(0.0, "سلام دنیا خوبی"), (5.0, "این متن غلط است".into(), true), same(9.0, "پایان کار")]);
        assert_eq!(texts("سلام دنیا خوبی پایان کار"), [same(0.0, "سلام دنیا خوبی"), same(9.0, "پایان کار")]);
        assert_eq!(texts("سلام دنیا خوبی این متن قلط است پایان کار خوب ما"), [same(0.0, "سلام دنیا خوبی"), same(5.0, "این متن قلط است"), (9.0, "پایان کار خوب ما".into(), true)]);
        assert_eq!(texts("چیز دیگر").iter().map(|t| t.1.as_str()).collect::<Vec<_>>().join(" "), "چیز دیگر");
        assert!(texts("").is_empty() && corrected(&[], "x").is_empty());
    }

    #[test]
    fn replacements() {
        let rule = |f: &str, t: &str| Replacement { from: f.into(), to: t.into() };
        let rules = [rule("داکر", "Docker"), rule("داکر کامپوز", "docker compose"), rule("امضای من", "با احترام\nعلی"), rule(" ", "x")];
        let run = |s: &str| join_words(&replace(&s.split(' ').map(|x| w(x, 0.0, 1.0)).collect::<Vec<_>>(), &rules));
        assert_eq!(run("داكر، را نصب کن"), " Docker، را نصب کن");
        assert_eq!(run("با دا کر کامپوز."), " با docker compose.");
        assert_eq!(run("امضای من"), " با احترام\nعلی");
        assert_eq!(run("داکرها"), " داکرها");
    }

    #[test]
    fn one_spelling() {
        assert_eq!(search_key("مي‌شود، كِتاب ۱۲٣!"), search_key("می شود کتاب 123"));
    }
}
