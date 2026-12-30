//! What happens to a transcript before it is inserted.

use crate::store::Settings;
use regex::{Regex, RegexBuilder};
use std::collections::HashMap;
use std::sync::LazyLock;

pub fn finish(text: &str, s: &Settings) -> String {
    let text = if s.remove_fillers && s.language == "en" { remove_fillers(text) } else { text.trim().to_string() };
    let text = if s.language == "en" { stray_capitals(&text) } else { text };
    expand(&text, s)
}

static STRAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([\p{L}\p{N},] )(And|But|Or|Nor|So|The|A|An|What|When|Where|Which|Who|How|Why|If|It|Is|Are|Was|That|This|They|We|You|To|Of|In|On|For|With|Because)\b").unwrap()
});

/// Parakeet now and then starts a "sentence" in the middle of one: only words that are never names are lowered, and
/// only next to a lowercase word, so that titles stay.
fn stray_capitals(text: &str) -> String {
    STRAY
        .replace_all(text, |c: &regex::Captures| {
            let (all, word) = (c.get(0).unwrap(), &c[2]);
            let lower = |w: Option<&str>| w.and_then(|w| w.chars().next()).is_some_and(char::is_lowercase);
            let before = text[..all.start() + c[1].len()].split_whitespace().last();
            let after = text[all.end()..].split_whitespace().next();
            if lower(before) && lower(after) { format!("{}{}", &c[1], word.to_lowercase()) } else { all.as_str().to_string() }
        })
        .into_owned()
}

static FILLER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i),?\s*\b(?:u+m+|u+h+m*|e+r+m+)\b([,.?!…]*)").unwrap());

/// Drops "um", "uh" and "erm", with the commas around them.
fn remove_fillers(text: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    for c in FILLER.captures_iter(text) {
        let m = c.get(0).unwrap();
        // uh-huh, uh-oh, um's
        let joined = text[m.end()..].starts_with(['-', '\'', '’']) || text[..m.start()].ends_with('-');
        if joined {
            continue;
        }
        out.push_str(&text[from..m.start()]);
        from = m.end();
        let end = c[1].trim_matches(',');
        if !out.is_empty() && !out.ends_with(['.', '?', '!', '…']) {
            out.push_str(end);
        }
    }
    out.push_str(&text[from..]);
    // the word after a dropped sentence start takes over its capital
    let mut start = true;
    let fixed: String = out
        .trim()
        .chars()
        .map(|ch| {
            let up = start && ch.is_alphabetic();
            if ch.is_alphanumeric() { start = false }
            if up { ch.to_uppercase().next().unwrap_or(ch) } else { ch }
        })
        .collect();
    fixed
}

/// Dictionary corrections and snippets, in one pass so that neither rewrites the other's output.
fn expand(text: &str, s: &Settings) -> String {
    let said = |t: &str| t.trim().trim_matches(|c: char| c.is_ascii_punctuation()).to_lowercase();
    // a snippet said on its own is inserted exactly
    if let Some(r) = s.snippets.iter().find(|r| !said(&r.from).is_empty() && said(&r.from) == said(text)) {
        return r.to.clone();
    }
    let rules: HashMap<String, &str> =
        s.replacements.iter().chain(&s.snippets).map(|r| (r.from.trim().to_lowercase(), r.to.as_str())).filter(|(f, _)| !f.is_empty()).collect();
    if rules.is_empty() {
        return text.to_string();
    }
    let mut keys: Vec<&String> = rules.keys().collect();
    keys.sort_by_key(|k| std::cmp::Reverse(k.len())); // the longest rule wins
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let alternatives: Vec<String> = keys
        .iter()
        .map(|k| {
            let (a, b) = (word(k.chars().next()), word(k.chars().last()));
            format!("{}{}{}", if a { r"\b" } else { "" }, regex::escape(k), if b { r"\b" } else { "" })
        })
        .collect();
    let Ok(re) = RegexBuilder::new(&alternatives.join("|")).case_insensitive(true).build() else {
        return text.to_string();
    };
    re.replace_all(text, |c: &regex::Captures| rules.get(&c[0].to_lowercase()).map_or(c[0].to_string(), |t| t.to_string())).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Rule;

    #[test]
    fn fillers() {
        for (from, to) in [
            ("Um, so I think it works.", "So I think it works."),
            ("I, um, think so.", "I think so."),
            ("So uh I was, uh, there", "So I was there"),
            ("Yes, um. Next one.", "Yes. Next one."),
            ("Umm. Hello there.", "Hello there."),
            ("Uh-huh, that's right.", "Uh-huh, that's right."),
            ("The umbrella hums.", "The umbrella hums."),
            ("Um.", ""),
            ("", ""),
            ("Send $5, now.", "Send $5, now."),
        ] {
            assert_eq!(remove_fillers(from), to, "{from:?}");
        }
    }

    #[test]
    fn capitals() {
        for (from, to) in [
            ("ask not What your country can do", "ask not what your country can do"),
            ("welcome his gospel Nor is it", "welcome his gospel nor is it"),
            ("It works. The end is near.", "It works. The end is near."),
            ("I read The Hobbit", "I read The Hobbit"),
            ("Lord Of The rings", "Lord Of The rings"),
            ("Ask what? What now", "Ask what? What now"),
        ] {
            assert_eq!(stray_capitals(from), to);
        }
    }

    fn with(replacements: &[(&str, &str)], snippets: &[(&str, &str)]) -> Settings {
        let r = |l: &[(&str, &str)]| l.iter().map(|(f, t)| Rule { from: f.to_string(), to: t.to_string() }).collect();
        Settings { replacements: r(replacements), snippets: r(snippets), ..Settings::default() }
    }

    #[test]
    fn rules() {
        let s = with(&[("hyper land", "Hyprland"), ("c++", "C++"), ("land", "$1 soil"), ("", "x")], &[("my address", "1 Main St\nTown")]);
        assert_eq!(expand("I use Hyper Land on land, not islands.", &s), "I use Hyprland on $1 soil, not islands.");
        assert_eq!(expand("Love c++ code", &s), "Love C++ code");
        assert_eq!(expand("My address.", &s), "1 Main St\nTown");
        assert_eq!(expand("Ship to my address, please.", &s), "Ship to 1 Main St\nTown, please.");
        assert_eq!(expand("Nothing here.", &with(&[], &[])), "Nothing here.");
        // one rule's output is not another's input
        assert_eq!(expand("a b", &with(&[("a", "b"), ("b", "a")], &[])), "b a");
    }
}
