//! Turns HTML into styled runs of text for the Reader. It is not a full
//! parser: it walks the tags, keeps text, starts new blocks at block
//! elements, marks headings and links, and skips scripts and styles.
use alloc::{string::String, vec::Vec};

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    Text,
    Heading,
    Link(usize),
    Quiet,
}

/// One block of text: a paragraph, heading or list item, or a picture.
pub struct Block {
    pub runs: Vec<(Style, String)>,
    pub indent: bool,
    /// For a picture: where to load it from.
    pub image: Option<String>,
}

pub struct Page {
    pub title: String,
    pub blocks: Vec<Block>,
    pub links: Vec<String>,
}

/// Maps the UTF-8 characters common in articles onto the VGA font
/// (code page 437) or plain ASCII.
fn glyph(c: char) -> Option<char> {
    Some(match c {
        ' '..='~' => c,
        '\u{a0}' | '\t' | '\n' | '\r' => ' ',
        '–' | '—' | '−' => '-',
        '‘' | '’' | '′' => '\'',
        '“' | '”' | '″' => '"',
        '…' => '.',
        'é' => '\u{82}', 'è' => '\u{8a}', 'ê' => '\u{88}', 'á' => '\u{a0}', 'à' => '\u{85}', 'â' => '\u{83}',
        'í' => '\u{a1}', 'ó' => '\u{a2}', 'ô' => '\u{93}', 'ú' => '\u{a3}', 'ñ' => '\u{a4}', 'ü' => '\u{81}',
        'ö' => '\u{94}', 'ä' => '\u{84}', 'ç' => '\u{87}', 'É' => '\u{90}', '°' => '\u{f8}', '·' => '\u{fa}',
        '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{ad}' => return None,
        _ => '?',
    })
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => ' ',
        "ndash" | "mdash" | "minus" => '-', "hellip" => '.', "deg" => '°', "eacute" => 'é',
        _ => {
            let n = name.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16).ok())
                .unwrap_or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))?;
            char::from_u32(n)?
        }
    })
}

const BLOCKS: &[&str] = &["p", "div", "br", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6", "section", "table",
    "ul", "ol", "blockquote", "pre", "figure", "figcaption", "dd", "dt", "hr", "header", "footer", "article", "title"];
const SKIP: &[&str] = &["script", "style", "noscript", "template", "svg", "head", "sup"];

struct Builder {
    page: Page,
    cur: Block,
    style: Style,
    skip: usize,
}

impl Builder {
    fn flush(&mut self) {
        let empty = self.cur.runs.iter().all(|(_, t)| t.trim().is_empty());
        let next = Block { runs: Vec::new(), indent: false, image: None };
        let done = core::mem::replace(&mut self.cur, next);
        if !empty {
            self.page.blocks.push(done);
        }
    }

    fn text(&mut self, c: char) {
        if self.skip > 0 {
            return;
        }
        let Some(g) = glyph(c) else { return };
        let style = self.style;
        if let Some((s, t)) = self.cur.runs.last_mut() {
            if *s == style {
                if !(g == ' ' && (t.ends_with(' ') || t.is_empty())) {
                    t.push(g);
                }
                return;
            }
        }
        if g == ' ' && self.cur.runs.is_empty() {
            return;
        }
        self.cur.runs.push((style, String::from(g)));
    }
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&alloc::format!("{}=", name))? + name.len() + 1;
    let rest = &tag[at..];
    let (quote, body) = match rest.chars().next()? {
        q @ ('"' | '\'') => (q, &rest[1..]),
        _ => (' ', rest),
    };
    Some(decode_entities(&body[..body.find(quote).unwrap_or(body.len())]))
}

/// Replaces character references such as &amp; in an attribute value,
/// keeping the text as UTF-8 (addresses must not go through the font map).
fn decode_entities(v: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let named = after.find(';').filter(|&n| n < 10).map(|n| (n, &after[..n]));
        let ch = named.and_then(|(_, name)| match name {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "lt" => Some('<'),
            "gt" => Some('>'),
            _ => name.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()).and_then(char::from_u32),
        });
        match (named, ch) {
            (Some((n, _)), Some(c)) => {
                out.push(c);
                rest = &after[n + 1..];
            }
            _ => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where the tag starting at `start` ends. A '>' inside a quoted
/// attribute value does not end it: Wikipedia puts whole JSON documents,
/// with HTML inside, in its data attributes.
fn tag_end(html: &str, start: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, &b) in html.as_bytes().iter().enumerate().skip(start + 1) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => {
                // Only an attribute value opens a quote: after '='.
                let before = html.as_bytes()[..i].iter().rev().find(|c| !c.is_ascii_whitespace());
                if before == Some(&b'=') {
                    quote = Some(b);
                }
            }
            None if b == b'>' => return Some(i),
            None => {}
        }
    }
    None
}

pub fn parse(html: &str) -> Page {
    let mut b = Builder {
        page: Page { title: String::new(), blocks: Vec::new(), links: Vec::new() },
        cur: Block { runs: Vec::new(), indent: false, image: None },
        style: Style::Text,
        skip: 0,
    };
    let mut in_title = false;
    let mut chars = html.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '<' if html[i..].starts_with("<!--") => {
                let end = html[i..].find("-->").map(|e| i + e + 2).unwrap_or(html.len() - 1);
                while chars.peek().map(|&(j, _)| j <= end).unwrap_or(false) {
                    chars.next();
                }
            }
            '<' => {
                let end = tag_end(html, i).unwrap_or(html.len() - 1);
                let tag = &html[i + 1..end];
                while chars.peek().map(|&(j, _)| j <= end).unwrap_or(false) {
                    chars.next();
                }
                if tag.starts_with('!') {
                    continue; // doctype
                }
                let closing = tag.starts_with('/');
                let name: String = tag.trim_start_matches('/').chars()
                    .take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
                if SKIP.contains(&name.as_str()) {
                    if closing { b.skip = b.skip.saturating_sub(1) } else if !tag.ends_with('/') { b.skip += 1 }
                    continue;
                }
                if name == "title" {
                    in_title = !closing;
                    continue;
                }
                if BLOCKS.contains(&name.as_str()) {
                    b.flush();
                    b.style = if !closing && name.len() == 2 && name.starts_with('h') && name != "hr" { Style::Heading } else { Style::Text };
                    if !closing && name == "li" {
                        b.cur.indent = true;
                        b.cur.runs.push((Style::Quiet, String::from("- ")));
                    }
                } else if name == "img" && b.skip == 0 {
                    // Tiny pictures are icons and spacers; leave them out.
                    let small = attr(tag, "width").and_then(|w| w.parse::<u32>().ok()).is_some_and(|w| w < 48);
                    if let (Some(src), false) = (attr(tag, "src"), small) {
                        b.flush();
                        b.page.blocks.push(Block { runs: Vec::new(), indent: false, image: Some(src) });
                    }
                } else if name == "a" {
                    if closing {
                        b.style = Style::Text;
                    } else if let Some(href) = attr(tag, "href") {
                        b.page.links.push(href);
                        b.style = Style::Link(b.page.links.len() - 1);
                    }
                }
            }
            '&' => {
                let rest = &html[i + 1..];
                match rest.find(';').filter(|&n| n < 10).and_then(|n| entity(&rest[..n]).map(|c| (n, c))) {
                    Some((n, ch)) => {
                        for _ in 0..=n { chars.next(); }
                        if in_title { b.page.title.push(ch) } else { b.text(ch) }
                    }
                    None => b.text('&'),
                }
            }
            _ if in_title => b.page.title.push(c),
            _ => b.text(c),
        }
    }
    b.flush();
    b.page
}

/// Plain text (and Markdown) becomes one block per line, headings bold.
pub fn plain(text: &str) -> Page {
    let mut blocks = Vec::new();
    for line in text.lines() {
        let heading = line.starts_with('#');
        let body: String = line.trim_start_matches('#').trim_start().chars().filter_map(glyph).collect();
        // A Markdown picture on a line of its own: ![alt](path)
        if let Some(src) = line.trim().strip_prefix("![").and_then(|r| r.split_once("](")).and_then(|(_, r)| r.strip_suffix(')')) {
            blocks.push(Block { runs: Vec::new(), indent: false, image: Some(String::from(src)) });
            continue;
        }
        blocks.push(Block { runs: alloc::vec![(if heading { Style::Heading } else { Style::Text }, body)], indent: false, image: None });
    }
    Page { title: String::new(), blocks, links: Vec::new() }
}
