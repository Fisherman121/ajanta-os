//! Reader: a small web browser. It fetches pages over Ajanta's own TCP/IP
//! stack (or reads them from AjFS), turns the HTML into text blocks and
//! wraps them to the window. Links can be clicked, and pictures (PNG and
//! JPEG) are fetched after the text and shown in place.
use super::html::{self, Page, Style};
use crate::gui::canvas::{CH, CW};
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use crate::keyboard::Key;
use alloc::{format, string::String, vec, vec::Vec};

const HOME: &str = "about:start";
const PAD: i32 = 10;

const START: &str = "<title>Start</title><h1>Reader</h1>\
<p>A small web browser written for Ajanta. Pages come over Ajanta's own TCP/IP stack and the emulator's \
network, which hands HTTP to your browser. Sites have to allow cross-origin requests, so not every site loads.</p>\
<h2>Try</h2><ul>\
<li><a href=\"http://en.wikipedia.org/api/rest_v1/page/html/Ajanta_Caves\">Ajanta Caves, on Wikipedia</a></li>\
<li><a href=\"http://en.wikipedia.org/api/rest_v1/page/html/Operating_system\">Operating system, on Wikipedia</a></li>\
<li><a href=\"/docs/README.md\">This OS's design notes</a> (read from the AjFS disk)</li>\
<li><a href=\"http://raw.githubusercontent.com/copy/v86/master/Readme.md\">The v86 emulator's readme</a></li>\
</ul><p>Click the address bar and type an address, or a few words to look them up on Wikipedia, then press Enter. Tab moves between links and Enter follows one.</p>";

pub fn open(url: Option<String>) {
    crate::task::spawn("reader", move || run(url.unwrap_or_else(|| String::from(HOME))));
}

/// A laid out line: styled text, or the top of a picture (its block).
struct Line {
    segs: Vec<(Style, String)>,
    image: Option<usize>,
}

impl Line {
    fn text(segs: Vec<(Style, String)>) -> Line {
        Line { segs, image: None }
    }
}

const MAX_IMAGES: usize = 6;
const IMAGE_H: usize = 220;

/// Pictures by block: decoded, or why not.
type Pictures = alloc::collections::BTreeMap<usize, Result<crate::image::Image, String>>;

fn layout(page: &Page, cols: usize, pics: &Pictures) -> Vec<Line> {
    let mut out = Vec::new();
    let mut prev_indent = false;
    for (bi, b) in page.blocks.iter().enumerate() {
        if b.image.is_some() {
            match pics.get(&bi) {
                Some(Ok(img)) => {
                    let (_, h) = img.fit(cols * CW as usize, IMAGE_H);
                    out.push(Line { segs: vec![], image: Some(bi) });
                    for _ in 0..(h as i32 + CH - 1) / CH {
                        out.push(Line::text(vec![]));
                    }
                }
                Some(Err(e)) => out.push(Line::text(vec![(Style::Quiet, format!("[picture not shown: {}]", e))])),
                None => out.push(Line::text(vec![(Style::Quiet, String::from("[loading picture]"))])),
            }
            continue;
        }
        let heading = b.runs.iter().any(|(s, _)| *s == Style::Heading);
        if (heading && bi > 0) || (prev_indent && !b.indent) {
            out.push(Line::text(vec![]));
        }
        prev_indent = b.indent;
        let width = if b.indent { cols - 2 } else { cols };
        let mut line: Vec<(Style, String)> = Vec::new();
        let mut len = 0;
        for (style, text) in &b.runs {
            for word in text.split(' ').filter(|w| !w.is_empty()) {
                let wl = word.chars().count();
                if len > 0 && len + 1 + wl > width {
                    out.push(Line::text(core::mem::take(&mut line)));
                    len = 0;
                }
                // The space before a word belongs to the run before it, so a
                // link's underline starts at the link's first letter.
                if len > 0 {
                    match line.last_mut() {
                        Some((s, t)) if s == style || !matches!(s, Style::Link(_)) => t.push(' '),
                        _ => line.push((Style::Text, String::from(" "))),
                    }
                    len += 1;
                }
                len += wl;
                match line.last_mut() {
                    Some((s, t)) if s == style => t.push_str(word),
                    _ => line.push((*style, String::from(word))),
                }
            }
        }
        if !line.is_empty() {
            out.push(Line::text(line));
        }
        if heading || !b.indent {
            out.push(Line::text(vec![]));
        }
    }
    out
}

/// Draws chars as VGA font codes (the HTML layer already mapped them).
fn draw_text(c: &mut crate::gui::canvas::Canvas, mut x: i32, y: i32, s: &str, color: u32) -> i32 {
    for ch in s.chars() {
        c.glyph(x, y, (ch as u32).min(255) as u8, color);
        x += CW;
    }
    x
}

/// Wikipedia's article pages (/wiki/Title) do not allow cross-origin
/// requests, but its REST API serves the same article as plain HTML and
/// does. Article links are sent there.
fn wikipedia(url: String) -> String {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")).unwrap_or(&url);
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    match path.strip_prefix("/wiki/") {
        Some(title) if host.ends_with("wikipedia.org") && !title.contains(':') => {
            format!("http://{}/api/rest_v1/page/html/{}", host.replace(".m.", "."), title)
        }
        _ => url,
    }
}

/// What the address bar means by what was typed: a full address, a file
/// on the disk, a host name, or else words to look up on Wikipedia.
fn address(t: &str) -> String {
    if t.contains("://") || t.starts_with('/') || t.starts_with("about:") {
        String::from(t)
    } else if t.contains('.') && !t.contains(' ') {
        format!("http://{}", t)
    } else {
        // Wikipedia titles start with a capital and use _ for spaces.
        let mut title: String = t.split_whitespace().collect::<Vec<_>>().join("_");
        if let Some(first) = title.get(..1) {
            title = first.to_ascii_uppercase() + &title[1..];
        }
        format!("http://en.wikipedia.org/api/rest_v1/page/html/{}", title)
    }
}

fn without_fragment(url: &str) -> &str {
    &url[..url.find('#').unwrap_or(url.len())]
}

fn resolve(base: &str, href: &str) -> String {
    wikipedia(resolve_raw(base, href))
}

fn resolve_raw(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") || href.starts_with("about:") {
        return String::from(href);
    }
    if let Some(rest) = href.strip_prefix("//") {
        return format!("http://{}", rest);
    }
    if base.starts_with('/') || base.starts_with("about:") {
        return crate::fs::path::resolve(fs_dir(base), href);
    }
    let after = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[after..].find('/').map(|i| after + i).unwrap_or(base.len());
    if href.starts_with('/') {
        return format!("{}{}", &base[..host_end], href);
    }
    let dir_end = base.rfind('/').filter(|&i| i >= host_end).map(|i| i + 1).unwrap_or(base.len());
    let mut url = format!("{}{}", &base[..dir_end], href.trim_start_matches("./"));
    if dir_end == base.len() && !url[after..].contains('/') {
        url = format!("{}/{}", base, href.trim_start_matches("./"));
    }
    url
}

fn fs_dir(p: &str) -> &str {
    if p.starts_with("about:") { "/" } else { crate::fs::path::split(p).0 }
}

fn load(url: &str) -> (Page, String) {
    if url == HOME {
        return (html::parse(START), String::from("Start page"));
    }
    if url.starts_with('/') {
        return match crate::fs::read_to_string(url) {
            Ok(t) if url.ends_with(".html") => (html::parse(&t), format!("{} bytes from AjFS", t.len())),
            Ok(t) => (html::plain(&t), format!("{} bytes from AjFS", t.len())),
            Err(e) => (html::plain(&format!("# Could not open {}\n{}", url, e)), String::from("error")),
        };
    }
    let t0 = crate::time::ticks();
    match super::netcmds::http_get(url) {
        // The emulator answers 502 when the browser itself could not fetch
        // the page, nearly always because the site does not allow
        // cross-origin requests. Its own error text is a stack trace.
        Ok((status, _)) if status.contains(" 502") => (
            html::plain(&format!("# Could not load the page\n{}\n\nThe site does not let other sites' pages read it (no cross-origin access), so the browser running Ajanta refused it. Wikipedia articles and raw.githubusercontent.com files work.", url)),
            String::from("blocked by the browser"),
        ),
        Ok((status, _)) if status.contains(" 404") && url.contains("wikipedia.org/api/rest_v1/page/html/") => {
            let title = url.rsplit('/').next().unwrap_or("").replace('_', " ");
            (
                html::plain(&format!("# No article called {}\n\nWikipedia has no article with exactly that title. Titles match letter for letter after the first, so try another spelling or capitalisation.", title)),
                String::from("404, not on Wikipedia"),
            )
        }
        Ok((status, body)) => {
            let text = String::from_utf8_lossy(&body);
            let ms = (crate::time::ticks() - t0) * 10;
            let code = status.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
            let note = format!("{}, {} KB in {} ms", code, body.len() / 1024, ms);
            if text.contains("<html") || text.contains("<p") || text.contains("<body") {
                (html::parse(&text), note)
            } else {
                (html::plain(&text), note)
            }
        }
        Err(e) => (html::plain(&format!("# Could not load the page\n{}\n\nThe site may not allow cross-origin requests from the browser.", e)), String::from("error")),
    }
}

/// Fetches and decodes one picture of the page.
fn picture(base: &str, src: &str) -> Result<crate::image::Image, String> {
    let url = resolve(base, src);
    let data = if url.starts_with('/') {
        crate::fs::read(&url).map_err(|e| format!("{}", e))?
    } else {
        let (status, body) = super::netcmds::http_get(&url)?;
        if !status.contains("200") {
            return Err(String::from(status.trim_start_matches("HTTP/1.1 ")));
        }
        body
    };
    if data.len() > 512 << 10 {
        return Err(String::from("too large"));
    }
    crate::image::decode(&data).map_err(String::from)
}

/// Goes to a link's target, unless it only points elsewhere on this page.
fn follow(href: &str, url: &mut String, history: &mut Vec<String>, reload: &mut bool) {
    if href.starts_with('#') {
        return;
    }
    let target = resolve(url, href);
    if without_fragment(&target) == without_fragment(url) {
        return;
    }
    history.push(core::mem::replace(url, target));
    *reload = true;
}

pub fn run(start: String) {
    let win = Win::new("Reader", 620, 440);
    let (w, h) = win.size();
    let [back, go] = Button::row(8, 4, ["Back", "Go"]);
    let go = Button { x: w - go.w - 8, ..go };
    let (bar_x, bar_w) = (back.x + back.w + 8, w - back.w - go.w - 40);
    let cols = ((w - PAD * 2) / CW) as usize;
    let rows = ((h - BAR - 20 - 8) / CH) as usize;
    let mut history: Vec<String> = Vec::new();
    let mut url = start;
    let mut typed = String::new();
    let mut editing = false;
    let mut page = html::plain("");
    let mut note = String::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut pics: Pictures = Pictures::new();
    let mut pending: Vec<usize> = Vec::new();
    let mut top = 0usize;
    // The link chosen with Tab: (line, segment), followed with Enter.
    let mut focus: Option<(usize, usize)> = None;
    let mut reload = true;
    loop {
        if reload {
            pics.clear();
            win.set_title("Reader - loading");
            win.draw(|c| ui::status(c, &format!("Loading {}", url)));
            (page, note) = load(&url);
            pending = page.blocks.iter().enumerate().filter(|(_, b)| b.image.is_some()).map(|(i, _)| i).collect();
            for &i in pending.iter().skip(MAX_IMAGES) {
                pics.insert(i, Err(String::from("only the first few pictures are loaded")));
            }
            pending.truncate(MAX_IMAGES);
            pending.reverse(); // so pop takes them in page order
            lines = layout(&page, cols, &pics);
            top = 0;
            focus = None;
            reload = false;
            let t = if page.title.is_empty() { url.clone() } else { page.title.clone() };
            win.set_title(&format!("{} - Reader", t.chars().take(40).collect::<String>()));
        }
        // Link hit boxes for this screen: (row, x0, x1, link index).
        let mut hits: Vec<(usize, i32, i32, usize)> = Vec::new();
        win.draw(|c| {
            c.clear(WHITE);
            for (row, line) in lines.iter().skip(top).take(rows).enumerate() {
                let y = BAR + 6 + row as i32 * CH;
                let mut x = PAD;
                for (si, (style, text)) in line.segs.iter().enumerate() {
                    let (color, bold) = match style {
                        Style::Heading => (INK, true),
                        Style::Link(_) => (ACCENT, false),
                        Style::Quiet => (GRAY, false),
                        Style::Text => (INK, false),
                    };
                    let x0 = x;
                    if focus == Some((top + row, si)) {
                        c.fill(x0 - 1, y, text.chars().count() as i32 * CW + 2, CH, ACCENT_SOFT);
                    }
                    x = draw_text(c, x, y, text, color);
                    if bold { draw_text(c, x0 + 1, y, text, color); }
                    if let Style::Link(i) = style {
                        c.hline(x0, y + CH - 2, x - x0, ACCENT);
                        hits.push((row, x0, x, *i));
                    }
                }
            }
            // Pictures, including any whose top has scrolled off; the bars
            // drawn after them cover what spills over.
            for (i, line) in lines.iter().enumerate() {
                let Some(Ok(img)) = line.image.and_then(|b| pics.get(&b)) else { continue };
                let (dw, dh) = img.fit(cols * CW as usize, IMAGE_H);
                let y = BAR + 6 + (i as i32 - top as i32) * CH;
                if y + (dh as i32) < BAR || y > h {
                    continue;
                }
                img.draw(c, PAD, y, dw, dh);
            }
            ui::toolbar(c);
            back.draw(c, !history.is_empty());
            go.draw(c, true);
            c.fill(bar_x, 4, bar_w, 23, WHITE);
            c.rect(bar_x, 4, bar_w, 23, if editing { ACCENT } else { INK });
            let shown = if editing { &typed } else { &url };
            let max = ((bar_w - 12) / CW) as usize;
            let skip = shown.chars().count().saturating_sub(max);
            let end = draw_text(c, bar_x + 6, 8, &shown.chars().skip(skip).collect::<String>(), INK);
            if editing { c.fill(end, 9, 2, 14, ACCENT); }
            let pct = if lines.len() > rows { top * 100 / (lines.len() - rows) } else { 100 };
            let loading = if pending.is_empty() { String::new() } else { format!("    loading {} picture{}", pending.len(), if pending.len() == 1 { "" } else { "s" }) };
            ui::status(c, &format!("{}    {} links    {}%{}", note, page.links.len(), pct.min(100), loading));
        });
        // Pictures load one at a time after the text is on screen; events
        // that arrive meanwhile wait in the window's queue.
        if let Some(bi) = pending.pop() {
            let src = page.blocks[bi].image.clone().unwrap_or_default();
            pics.insert(bi, picture(&url, &src));
            lines = layout(&page, cols, &pics);
            focus = None; // line numbers moved
            continue;
        }
        let Some(ev) = win.wait(1000) else { continue };
        let max_top = lines.len().saturating_sub(rows);
        match ev {
            Event::Close => return,
            Event::Wheel(d) => top = (top as i32 + d * 3).clamp(0, max_top as i32) as usize,
            Event::Down { x, y, .. } => {
                if back.hit(x, y) {
                    if let Some(prev) = history.pop() { url = prev; reload = true; }
                } else if go.hit(x, y) && editing {
                    history.push(core::mem::replace(&mut url, typed.clone()));
                    editing = false;
                    reload = true;
                } else if y < BAR && x >= bar_x && x < bar_x + bar_w {
                    editing = true;
                    typed = url.clone();
                } else if y > BAR {
                    editing = false;
                    let row = ((y - BAR - 6) / CH) as usize;
                    if let Some(&(_, _, _, link)) = hits.iter().find(|&&(r, x0, x1, _)| r == row && x >= x0 && x < x1) {
                        follow(&page.links[link], &mut url, &mut history, &mut reload);
                    }
                }
            }
            Event::Key(k) if editing => match k.key {
                Key::Char(ch) => typed.push(ch as char),
                Key::Backspace => { typed.pop(); }
                Key::Enter => {
                    let t = typed.trim();
                    let next = address(t);
                    history.push(core::mem::replace(&mut url, next));
                    editing = false;
                    reload = true;
                }
                Key::Escape => editing = false,
                _ => {}
            },
            Event::Key(k) if k.key == Key::Tab => {
                // Next link after the current one (or after the top of the
                // view), wrapping round, scrolled into view.
                let links: Vec<(usize, usize)> = lines.iter().enumerate()
                    .flat_map(|(li, l)| l.segs.iter().enumerate().filter(|(_, (s, _))| matches!(s, Style::Link(_))).map(move |(si, _)| (li, si)))
                    .collect();
                let from = focus.unwrap_or((top, 0));
                let next = if focus.is_some() { links.iter().find(|&&p| p > from) } else { links.iter().find(|&&p| p >= from) };
                focus = next.or(links.first()).copied();
                if let Some((li, _)) = focus {
                    if li < top || li >= top + rows {
                        top = li.saturating_sub(rows / 3).min(max_top);
                    }
                }
            }
            Event::Key(k) if k.key == Key::Enter => {
                if let Some(Style::Link(i)) = focus.and_then(|(li, si)| lines.get(li).and_then(|l| l.segs.get(si))).map(|(s, _)| *s) {
                    follow(&page.links[i], &mut url, &mut history, &mut reload);
                }
            }
            Event::Key(k) => match k.key {
                Key::Down => top = (top + 1).min(max_top),
                Key::Up => top = top.saturating_sub(1),
                Key::PageDown | Key::Char(b' ') => top = (top + rows - 2).min(max_top),
                Key::PageUp => top = top.saturating_sub(rows - 2),
                Key::Home => top = 0,
                Key::End => top = max_top,
                Key::Backspace => if let Some(prev) = history.pop() { url = prev; reload = true; },
                _ => {}
            },
            _ => {}
        }
    }
}
