//! SQL as it is spoken -> SQL as it is written: "select star from users where id equals five".

/// Helps the recognizer to hear SQL rather than everyday English.
pub const VOCABULARY: &[&str] = &[
    "select star from", "select", "from", "where", "inner join", "left join", "right join", "group by", "order by", "having", "limit", "offset", "distinct",
    "insert into", "values", "update", "set", "delete from", "is null", "is not null", "equals", "underscore", "underline", "asterisk", "varchar", "coalesce", "descending",
    "ascending", "semicolon", "open paren", "close paren", "count star", "between", "union all", "primary key", "create table", "alter table",
];

/// Spoken words and what they stand for; the longest match wins.
const PHRASES: &[(&str, &str)] = &[
    ("star", "*"),
    ("asterisk", "*"),
    ("comma", ","),
    ("dot", "."),
    ("point", "."),
    ("semicolon", ";"),
    ("semi colon", ";"),
    ("underscore", "_"),
    ("under score", "_"),
    ("underscores", "_"),
    ("under a score", "_"),
    ("under the score", "_"),
    ("underline", "_"),
    ("underlined", "_"),
    ("under line", "_"),
    ("under a line", "_"),
    ("under the line", "_"),
    ("percent", "%"),
    ("percent sign", "%"),
    ("plus", "+"),
    ("minus", "-"),
    ("slash", "/"),
    ("divided by", "/"),
    ("equals", "="),
    ("equal", "="),
    ("equals to", "="),
    ("equal to", "="),
    ("is equal to", "="),
    ("not equal", "<>"),
    ("not equals", "<>"),
    ("not equal to", "<>"),
    ("is not equal to", "<>"),
    ("greater than", ">"),
    ("is greater than", ">"),
    ("greater than or equal to", ">="),
    ("greater than or equal", ">="),
    ("greater or equal", ">="),
    ("greater than equal", ">="),
    ("is greater than or equal to", ">="),
    ("is greater than or equal", ">="),
    ("is less than or equal to", "<="),
    ("is less than or equal", "<="),
    ("less than", "<"),
    ("is less than", "<"),
    ("less than or equal to", "<="),
    ("less than or equal", "<="),
    ("less or equal", "<="),
    ("less than equal", "<="),
    ("open paren", "("),
    ("open parenthesis", "("),
    ("open parentheses", "("),
    ("open bracket", "("),
    ("close paren", ")"),
    ("close parenthesis", ")"),
    ("close parentheses", ")"),
    ("close bracket", ")"),
    ("closed paren", ")"),
    ("closed parenthesis", ")"),
    ("quote", "'"),
    ("single quote", "'"),
    ("open quote", "'"),
    ("close quote", "'"),
    ("unquote", "'"),
    ("descending", "desc"),
    ("ascending", "asc"),
    // what the recognizer tends to hear instead
    ("select all from", "select * from"),
    ("select start from", "select * from"),
    ("select a star from", "select * from"),
    ("select a start from", "select * from"),
    ("select stars from", "select * from"),
    ("select the star from", "select * from"),
    ("select store from", "select * from"),
    ("selector from", "select * from"),
    ("isno", "is null"),
    ("is no", "is null"),
    ("is nul", "is null"),
    ("is not no", "is not null"),
    ("order buy", "order by"),
    ("group buy", "group by"),
];

const FUNCTIONS: &[&str] = &["count", "sum", "avg", "min", "max", "lower", "upper", "length", "coalesce", "round", "concat", "cast", "date", "now", "abs"];

fn number(word: &str) -> Option<u64> {
    const SMALL: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen",
        "seventeen", "eighteen", "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    SMALL.iter().position(|w| *w == word).map(|i| i as u64).or_else(|| TENS.iter().position(|w| *w == word).map(|i| (i as u64 + 2) * 10))
}

/// A number spoken at the start of `words`: its value and how many words it takes.
fn spoken_number(words: &[String]) -> Option<(u64, usize)> {
    let (mut total, mut part, mut used) = (0, number(words.first()?)?, 1);
    while let Some(w) = words.get(used) {
        match w.as_str() {
            "hundred" if (1..100).contains(&part) => part *= 100,
            "thousand" if part > 0 && total % 1_000_000 == 0 => (total, part) = (total + part * 1000, 0),
            "million" if part > 0 && total == 0 => (total, part) = (part * 1_000_000, 0),
            "and" if part >= 100 && part % 100 == 0 && words.get(used + 1).is_some_and(|n| number(n).is_some_and(|n| n > 0)) => {}
            w => match number(w) {
                Some(n) if n > 0 && (part == 0 && total > 0 || part >= 100 && part.is_multiple_of(100) || part >= 20 && part % 100 >= 20 && part.is_multiple_of(10) && n < 10) => part += n,
                _ => break,
            },
        }
        used += 1;
    }
    Some((total + part, used))
}

/// Words next to which a comma can only be the recognizer's punctuation, not part of a list.
const CLAUSES: &[&str] = &[
    "select", "from", "where", "and", "or", "order", "group", "by", "having", "limit", "offset", "join", "inner", "left", "right", "on", "set", "values", "union", "",
];

/// The words without the punctuation that the recognizer adds for reading. Commas stay where a list may be meant:
/// a spoken "comma" often comes as one.
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let all = with_commas(text);
    let clause = |w: Option<&String>| w.is_none_or(|w| CLAUSES.contains(&w.to_lowercase().as_str()));
    for (i, w) in all.iter().enumerate() {
        if w != "," || !clause(all.get(i + 1)) && !clause(i.checked_sub(1).and_then(|i| all.get(i))) {
            out.push(w.clone());
        }
    }
    out
}

fn with_commas(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in text.split_whitespace() {
        let comma = w.ends_with(',');
        let w = w.trim_matches(|c: char| ",.?!;:\"“”‘’'…".contains(c));
        if w.starts_with(|c: char| c.is_ascii_digit()) {
            out.push(w.replace(',', "")); // 5,000
        } else {
            out.extend(w.split('-').filter(|p| !p.is_empty()).map(String::from));
        }
        if comma {
            out.push(",".into());
        }
    }
    out
}

/// Whether an English sentence is a query rather than prose.
pub fn is_query(text: &str) -> bool {
    let w: Vec<String> = words(text).iter().map(|w| w.to_lowercase()).collect();
    let has = |x: &str| w.iter().any(|w| w == x);
    match w.first().map(String::as_str) {
        Some("select") => has("from") && (!has("these") && !has("the")) && (has("star") || has("where") || has("comma") || has(",") || has("limit") || has("count") || has("join") || w.len() <= 5),
        Some("insert") => w.get(1).is_some_and(|w| w == "into") && has("values"),
        Some("delete") => w.get(1).is_some_and(|w| w == "from") && !has("the"),
        Some("update") => has("set") && !has("the"),
        _ => false,
    }
}

/// `names`: the user's vocabulary. A name like "created_at" there is written so when "created at" is said.
pub fn from_speech(text: &str, names: &[String]) -> String {
    let said = words(text);
    let lower: Vec<String> = said.iter().map(|w| w.to_lowercase()).collect();
    let starts = |at: usize, phrase: &[&str]| lower.len() >= at + phrase.len() && phrase.iter().zip(&lower[at..]).all(|(p, w)| p == w);

    let mut tokens: Vec<String> = Vec::new();
    let (mut i, mut quoted) = (0, false);
    while i < lower.len() {
        let name = names.iter().filter(|n| n.contains('_')).find_map(|n| {
            let key = n.to_lowercase();
            let parts: Vec<&str> = key.split('_').filter(|p| !p.is_empty()).collect();
            (!parts.is_empty() && starts(i, &parts)).then_some((n.clone(), parts.len()))
        });
        let phrase = PHRASES
            .iter()
            .map(|(p, s)| (p.split(' ').collect::<Vec<_>>(), *s))
            .filter(|(p, s)| starts(i, p) && (!quoted || ["'", "%", "_", ".", "-"].contains(s)))
            .max_by_key(|(p, _)| p.len());
        if let Some((n, len)) = name {
            tokens.push(n);
            i += len;
        } else if let Some((p, s)) = phrase {
            quoted ^= s == "'";
            tokens.extend(s.split(' ').map(String::from));
            i += p.len();
        } else if let Some((n, len)) = spoken_number(&lower[i..]).filter(|_| !quoted) {
            tokens.push(n.to_string());
            i += len;
        } else {
            tokens.push(if quoted { said[i].clone() } else { lower[i].clone() });
            i += 1;
        }
    }
    write(&calls(known_names(tokens, names)))
}

/// The user's names as the recognizer should expect to hear them: "user_providers" as "user providers".
pub fn spoken_names(names: &[String]) -> Vec<String> {
    names.iter().map(|n| n.split(['_', '.']).collect::<Vec<_>>().join(" ")).collect()
}

fn letters(s: &str) -> Vec<char> {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (corner + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

/// Puts the user's names where nearly the same was heard: "salamate user provider" is "salamgate.user_providers".
fn known_names(tokens: Vec<String>, names: &[String]) -> Vec<String> {
    let names: Vec<(&String, Vec<char>)> = names.iter().filter(|n| n.is_ascii() && !n.contains(' ')).map(|n| (n, letters(n))).filter(|(_, l)| l.len() >= 5).collect();
    let word = |t: &String| t.starts_with(|c: char| c.is_ascii_alphabetic()) && !CLAUSES.contains(&t.as_str()) && !FUNCTIONS.contains(&t.as_str());
    let (mut out, mut i, mut quoted) = (Vec::new(), 0, false);
    while i < tokens.len() {
        quoted ^= tokens[i] == "'";
        let mut best: Option<(usize, usize, &String)> = None; // mistakes, tokens, name
        if !quoted && word(&tokens[i]) {
            let run = tokens[i..].iter().take(12).take_while(|t| word(t) || *t == "_" || *t == ".").count();
            for len in (1..=run).filter(|n| word(&tokens[i + n - 1])) {
                let heard = letters(&tokens[i..i + len].concat());
                for (name, l) in &names {
                    let d = distance(&heard, l);
                    // One mistake in every five letters; a short name must be exact.
                    if d <= l.len() / 5 * usize::from(l.len() >= 6) && best.is_none_or(|(bd, bl, _)| (d, bl) < (bd, len)) {
                        best = Some((d, len, name));
                    }
                }
            }
        }
        match best {
            Some((_, len, name)) => {
                out.push(name.clone());
                i += len;
            }
            None => {
                out.push(tokens[i].clone());
                i += 1;
            }
        }
    }
    out
}

/// "count star" -> count(*), "sum of price" -> sum(price)
fn calls(tokens: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut t = tokens.into_iter().peekable();
    while let Some(x) = t.next() {
        let function = FUNCTIONS.contains(&x.as_str());
        out.push(x);
        if !function {
            continue;
        }
        let of = t.next_if(|n| n == "of").is_some();
        if t.peek().is_some_and(|n| n == "*") || of && t.peek().is_some() {
            out.push("(".into());
            out.extend(t.next());
            while let Some(glue) = t.next_if(|n| n == "." || n == "_") {
                out.push(glue);
                out.extend(t.next());
            }
            out.push(")".into());
        }
    }
    out
}

fn write(tokens: &[String]) -> String {
    let mut s = String::new();
    let (mut quoted, mut glue) = (false, true);
    for (i, t) in tokens.iter().enumerate() {
        let t = t.as_str();
        let closing = t == "'" && quoted;
        let call = t == "(" && i > 0 && FUNCTIONS.contains(&tokens[i - 1].as_str());
        let tight = [")", ",", ";", ".", "_"].contains(&t) || closing || call || quoted && (t == "%" || t == "-");
        if !glue && !tight {
            s.push(' ');
        }
        s.push_str(t);
        if t == "'" {
            quoted = !quoted;
        }
        glue = ["(", ".", "_"].contains(&t) || t == "'" && quoted || quoted && (t == "%" || t == "-");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::{from_speech, is_query};

    #[test]
    fn queries_and_prose() {
        for q in ["Select star from users.", "select name from users", "Delete from orders where id equals 3", "update users set name equals quote Ali quote"] {
            assert!(is_query(q), "{q}");
        }
        for p in ["Select the best option from the list.", "Update the document and set a date.", "Select one from these, please.", "Hello world.", ""] {
            assert!(!is_query(p), "{p}");
        }
    }

    /// As really heard by the recognizer.
    #[test]
    fn heard_wrong() {
        let names = ["user_providers", "salamgate", "created_at"].map(String::from);
        for (heard, names, want) in [
            ("Select a start from user underline providers", &names[..0], "select * from user_providers"),
            ("user underline provider under a score id", &names[..0], "user_provider_id"),
            ("select star from salamate user providers", &names[..], "select * from salamgate user_providers"),
            ("select star from salam gate dot user underline provider where created underline at is null", &names[..], "select * from salamgate.user_providers where created_at is null"),
            ("where created underline at isno limit 10", &names[..0], "where created_at is null limit 10"),
            ("select star from users where user id equals five", &names[..], "select * from users where user id = 5"),
        ] {
            assert_eq!(from_speech(heard, names), want, "{heard}");
        }
        let full = ["salamgate.user_providers".to_string()];
        assert_eq!(from_speech("select star from salamate user providers limit ten", &full), "select * from salamgate.user_providers limit 10");
    }

    #[test]
    fn spoken_queries() {
        let names = ["created_at".to_string(), "باسلام".to_string()];
        for (said, want) in [
            ("Select star from users.", "select * from users"),
            ("Select all from users, where ID equals five.", "select * from users where id = 5"),
            ("select u dot id comma u dot name from users u", "select u.id, u.name from users u"),
            ("Select count star from orders where price is greater than or equal to 5,000 and status not equal to three", "select count(*) from orders where price >= 5000 and status <> 3"),
            ("select sum of o dot price from orders o group by o dot user underscore id", "select sum(o.price) from orders o group by o.user_id"),
            ("select star from users order by created at descending limit twenty-five semicolon", "select * from users order by created_at desc limit 25;"),
            ("where name like quote percent Ali percent quote", "where name like '%Ali%'"),
            ("where city equals quote New York quote and age less than thirty", "where city = 'New York' and age < 30"),
            ("where id in open paren one comma two comma three close paren", "where id in (1, 2, 3)"),
            ("limit two hundred and five offset three thousand", "limit 205 offset 3000"),
            ("offset one million two hundred thousand and limit one", "offset 1200000 and limit 1"),
            ("where price equals three point five", "where price = 3.5"),
            ("Select U.ID, U.name from users U order by created underscore at descending limit 10.", "select u.id, u.name from users u order by created_at desc limit 10"),
            ("Select, star from users, where ID in open paren 1, 2, 3 close paren.", "select * from users where id in (1, 2, 3)"),
            ("", ""),
        ] {
            assert_eq!(from_speech(said, &names), want, "{said}");
        }
    }
}
