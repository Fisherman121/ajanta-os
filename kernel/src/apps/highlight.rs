//! Colours for Editor: one colour per character of a line, for BASIC,
//! Rust and Markdown files. It looks at one line at a time, so a string
//! or comment that spans lines is only coloured on its first line.
use crate::gui::*;
use alloc::vec::Vec;

const KEYWORD: u32 = ACCENT;
const NUMBER: u32 = 0x2E3F6E;
const STRING: u32 = 0x4D6B3C;
const COMMENT: u32 = GRAY;

#[derive(Clone, Copy, PartialEq)]
pub enum Lang {
    Plain,
    Basic,
    Rust,
    Markdown,
}

pub fn lang_for(path: Option<&str>) -> Lang {
    match path.and_then(|p| p.rsplit('.').next()) {
        Some("bas") => Lang::Basic,
        Some("rs") => Lang::Rust,
        Some("md") => Lang::Markdown,
        _ => Lang::Plain,
    }
}

const BASIC: &[&str] = &["PRINT", "INPUT", "LET", "IF", "THEN", "GOTO", "GOSUB", "RETURN", "FOR", "TO", "STEP", "NEXT", "END", "MOD", "RND"];
const RUST: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
    "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

pub fn colours(line: &str, lang: Lang) -> Vec<u32> {
    let b: Vec<char> = line.chars().collect();
    let mut out = alloc::vec![INK; b.len()];
    match lang {
        Lang::Plain => {}
        Lang::Markdown => {
            let t = line.trim_start();
            if t.starts_with('#') {
                out.fill(KEYWORD);
            } else if t.starts_with("```") || t.starts_with('>') {
                out.fill(COMMENT);
            } else {
                // `code` spans
                let mut inside = false;
                for (i, &c) in b.iter().enumerate() {
                    if c == '`' {
                        inside = !inside;
                        out[i] = COMMENT;
                    } else if inside {
                        out[i] = STRING;
                    }
                }
            }
        }
        Lang::Basic | Lang::Rust => code(&b, &mut out, lang),
    }
    out
}

fn code(b: &[char], out: &mut [u32], lang: Lang) {
    let words = if lang == Lang::Basic { BASIC } else { RUST };
    let mut i = 0;
    // A BASIC line starts with its number.
    if lang == Lang::Basic {
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == ' ') {
            out[i] = COMMENT;
            i += 1;
        }
    }
    while i < b.len() {
        let c = b[i];
        let rest: alloc::string::String = b[i..].iter().take(4).collect();
        if (lang == Lang::Rust && rest.starts_with("//")) || (lang == Lang::Basic && rest.eq_ignore_ascii_case("REM ")) {
            out[i..].fill(COMMENT);
            return;
        }
        if c == '"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != '"' {
                i += if b[i] == '\\' { 2 } else { 1 };
            }
            let end = (i + 1).min(b.len());
            out[start..end].fill(STRING);
            i = end;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_' || b[i] == '.') {
                i += 1;
            }
            out[start..i].fill(NUMBER);
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let word: alloc::string::String = b[start..i].iter().collect();
            let hit = if lang == Lang::Basic { words.iter().any(|w| w.eq_ignore_ascii_case(&word)) } else { words.contains(&word.as_str()) };
            // RND is followed by (; in BASIC a keyword can touch a bracket.
            if hit {
                out[start..i].fill(KEYWORD);
            }
        } else {
            i += 1;
        }
    }
}
