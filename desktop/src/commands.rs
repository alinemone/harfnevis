//! What is said to the program rather than written: punctuation, new lines, "delete that".

use harfnevis::text::{Replacement, Word, join_words, replace, search_key};

const SIGNS: &[(&str, &str)] = &[
    ("خط بعد", "\n"),
    ("خط بعدی", "\n"),
    ("خط جدید", "\n"),
    ("new line", "\n"),
    ("پاراگراف بعد", "\n\n"),
    ("پاراگراف بعدی", "\n\n"),
    ("پاراگراف جدید", "\n\n"),
    ("new paragraph", "\n\n"),
    ("علامت سوال", "؟"),
    ("question mark", "?"),
    ("علامت تعجب", "!"),
    ("exclamation mark", "!"),
    ("علامت ویرگول", "،"),
    ("علامت نقطه", "."),
    ("علامت دو نقطه", ":"),
];
const DELETE: &[&str] = &["پاکش کن", "پاک کن", "حذفش کن", "delete that", "scratch that"];

pub fn is_sign(c: char) -> bool {
    ".,،؟?!:".contains(c)
}

/// The whole sentence says to delete the one before.
pub fn is_delete(words: &[Word]) -> bool {
    let said = search_key(&join_words(words)).replace(' ', "");
    DELETE.iter().any(|d| search_key(d).replace(' ', "") == said)
}

/// The sentence as text, with the spoken signs in place.
pub fn write(words: &[Word]) -> String {
    let signs: Vec<Replacement> = SIGNS.iter().map(|(f, t)| Replacement { from: (*f).into(), to: (*t).into() }).collect();
    let mut out = String::new();
    let mut glue = false;
    for w in replace(words, &signs) {
        let sign = SIGNS.iter().map(|(_, t)| *t).filter(|t| w.text.starts_with(t)).max_by_key(|t| t.len());
        // A sign that was said replaces what the recognizer put there by itself; a "." of a word alone stays.
        if let Some(sign) = sign.filter(|s| w.text.trim_start_matches(*s).chars().all(is_sign)) {
            if !sign.starts_with('\n') {
                out.truncate(out.trim_end_matches(|c| c == ' ' || is_sign(c)).len());
            }
            out.push_str(sign);
            glue = sign.starts_with('\n');
        } else {
            if !w.join && !glue {
                out.push(' ');
            }
            out.push_str(&w.text);
            glue = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<Word> {
        s.split(' ').map(|t| Word { text: t.into(), start: 0.0, end: 0.0, join: false }).collect()
    }

    #[test]
    fn signs_and_lines() {
        assert_eq!(write(&words("سلام خط بعد. حالت چطوره علامت سؤال.")), " سلام\nحالت چطوره؟");
        assert_eq!(write(&words("one, new paragraph two exclamation mark three.")), " one,\n\ntwo! three.");
        assert_eq!(write(&words("این یک خط است.")), " این یک خط است.");
        assert!(is_delete(&words("پاکش کن.")) && is_delete(&words("پاک‌ش کن")) && !is_delete(&words("آن را پاک کن")));
    }
}
