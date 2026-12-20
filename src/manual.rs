// SPDX-License-Identifier: GPL-3.0-or-later

//! Help → Manual. Each page is a markdown file under `manual/`, compiled into
//! the program. Edit those files and rebuild to change the text.

use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Stroke, TextFormat, Vec2};

pub struct Section {
    pub title: &'static str,
    pub markdown: &'static str,
}

pub const SECTIONS: &[Section] = &[
    Section {
        title: "Getting started",
        markdown: include_str!("../manual/getting-started.md"),
    },
    Section {
        title: "Playback",
        markdown: include_str!("../manual/playback.md"),
    },
    Section {
        title: "Moving around",
        markdown: include_str!("../manual/moving-around.md"),
    },
    Section {
        title: "Placing notes",
        markdown: include_str!("../manual/placing-notes.md"),
    },
    Section {
        title: "Editing",
        markdown: include_str!("../manual/editing.md"),
    },
    Section {
        title: "Files and Backups",
        markdown: include_str!("../manual/files.md"),
    },
    Section {
        title: "Sync",
        markdown: include_str!("../manual/sync.md"),
    },
    Section {
        title: "Speed and pauses",
        markdown: include_str!("../manual/speed-and-pauses.md"),
    },
    Section {
        title: "Charts and layers",
        markdown: include_str!("../manual/charts.md"),
    },
    Section {
        title: "Playlist",
        markdown: include_str!("../manual/playlist.md"),
    },
    Section {
        title: "Comments",
        markdown: include_str!("../manual/comments.md"),
    },
    Section {
        title: "Level Panes",
        markdown: include_str!("../manual/windows.md"),
    },
    Section {
        title: "Customization",
        markdown: include_str!("../manual/customization.md"),
    },
    Section {
        title: "Extra",
        markdown: include_str!("../manual/extra.md"),
    },
];

/// Section indexes whose title or page text contains `query`.
/// An empty query matches every section.
pub fn matching_sections(query: &str) -> Vec<usize> {
    let query = query.trim();
    if query.is_empty() {
        return (0..SECTIONS.len()).collect();
    }
    SECTIONS
        .iter()
        .enumerate()
        .filter(|(_, section)| {
            contains_ascii_ignore_case(section.title, query)
                || contains_ascii_ignore_case(&plain_text(&parse(section.markdown)), query)
        })
        .map(|(index, _)| index)
        .collect()
}

pub fn show(ui: &mut egui::Ui, markdown: &str) {
    show_query(ui, markdown, "");
}

pub fn show_query(ui: &mut egui::Ui, markdown: &str, query: &str) {
    let text = ui
        .ctx()
        .data(|data| data.get_temp(egui::Id::new("appearance_window_text")))
        .unwrap_or_else(|| ui.visuals().text_color());
    let body = ui
        .style()
        .text_styles
        .get(&egui::TextStyle::Body)
        .cloned()
        .unwrap_or_else(|| FontId::proportional(14.0));
    let paint = Paint {
        text,
        link: ui.visuals().hyperlink_color,
        code_bg: ui.visuals().code_bg_color,
        highlight: ui.visuals().hyperlink_color.gamma_multiply(0.35),
        bold_ready: crate::fonts::named_family_ready(ui.ctx(), crate::fonts::MANUAL_BOLD_FONT),
    };
    let previous_gap = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut previous = None;
    for block in parse(markdown) {
        let kind = block.kind();
        let gap = gap_before(previous, kind);
        if gap > 0.0 {
            ui.add_space(gap);
        }
        render_block(ui, &block, &body, &paint, query);
        previous = Some(kind);
    }
    ui.spacing_mut().item_spacing.y = previous_gap;
}

struct Paint {
    text: Color32,
    link: Color32,
    code_bg: Color32,
    highlight: Color32,
    bold_ready: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Heading,
    Paragraph,
    List,
    Quote,
    Code,
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Block {
    Heading { level: u8, inlines: Vec<Inline> },
    Paragraph(Vec<Inline>),
    Bullet(Vec<Inline>),
    Numbered { index: usize, inlines: Vec<Inline> },
    Quote(Vec<Inline>),
    Code(String),
    Rule,
}

impl Block {
    fn kind(&self) -> Kind {
        match self {
            Self::Heading { .. } => Kind::Heading,
            Self::Paragraph(_) => Kind::Paragraph,
            Self::Bullet(_) | Self::Numbered { .. } => Kind::List,
            Self::Quote(_) => Kind::Quote,
            Self::Code(_) => Kind::Code,
            Self::Rule => Kind::Rule,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Inline {
    Text(String),
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Code(String),
    Link { text: Vec<Inline>, url: String },
}

fn gap_before(previous: Option<Kind>, next: Kind) -> f32 {
    match (previous, next) {
        (None, _) => 0.0,
        (Some(Kind::List), Kind::List) => 3.0,
        (Some(Kind::Heading), _) => 6.0,
        (_, Kind::Heading) => 16.0,
        (_, Kind::Rule) | (Some(Kind::Rule), _) => 10.0,
        _ => 8.0,
    }
}

fn render_block(ui: &mut egui::Ui, block: &Block, body: &FontId, paint: &Paint, query: &str) {
    match block {
        Block::Heading { level, inlines } => {
            let font = heading_font(body, *level);
            render_flow(ui, inlines, &font, paint, true, false, query);
        }
        Block::Paragraph(inlines) => {
            render_flow(ui, inlines, body, paint, false, false, query);
        }
        Block::Bullet(inlines) => render_item(ui, "•", inlines, body, paint, query),
        Block::Numbered { index, inlines } => {
            render_item(ui, &format!("{index}."), inlines, body, paint, query);
        }
        Block::Quote(inlines) => {
            ui.horizontal_top(|ui| {
                ui.add_space(12.0);
                render_flow(ui, inlines, body, paint, false, true, query);
            });
        }
        Block::Code(code) => render_code_block(ui, code, body, paint, query),
        Block::Rule => {
            let width = finite_width(ui.available_width());
            let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 9.0), egui::Sense::hover());
            ui.painter().hline(
                rect.x_range(),
                rect.center().y,
                Stroke::new(1.0_f32, paint.text.gamma_multiply(0.35)),
            );
        }
    }
}

fn render_item(
    ui: &mut egui::Ui,
    marker: &str,
    inlines: &[Inline],
    body: &FontId,
    paint: &Paint,
    query: &str,
) {
    ui.horizontal_top(|ui| {
        ui.label(RichText::new(marker).font(body.clone()).color(paint.text));
        render_flow(ui, inlines, body, paint, false, false, query);
    });
}

fn heading_font(body: &FontId, level: u8) -> FontId {
    let extra = match level {
        1 => 8.0,
        2 => 4.0,
        _ => 2.0,
    };
    FontId::new(body.size + extra, body.family.clone())
}

fn render_code_block(ui: &mut egui::Ui, code: &str, body: &FontId, paint: &Paint, query: &str) {
    egui::Frame::new()
        .fill(paint.code_bg)
        .inner_margin(egui::Margin::same(8))
        .corner_radius(4.0)
        .show(ui, |ui| {
            let width = finite_width(ui.available_width());
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = width;
            let font_id = FontId::new(body.size, FontFamily::Monospace);
            for (piece, hit) in highlight_pieces(code, query) {
                job.append(
                    &piece,
                    0.0,
                    TextFormat {
                        font_id: font_id.clone(),
                        color: paint.text,
                        background: if hit {
                            paint.highlight
                        } else {
                            Color32::TRANSPARENT
                        },
                        ..Default::default()
                    },
                );
            }
            paint_job(ui, job, paint, &[]);
        });
}

fn render_flow(
    ui: &mut egui::Ui,
    inlines: &[Inline],
    font: &FontId,
    paint: &Paint,
    force_bold: bool,
    force_italic: bool,
    query: &str,
) {
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let mut cursor = 0;
    flatten(
        inlines,
        &Style {
            bold: force_bold,
            italic: force_italic,
            code: false,
            url: None,
        },
        &mut spans,
        &mut links,
        &mut cursor,
    );
    if spans.is_empty() {
        return;
    }
    let width = finite_width(ui.available_width());
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    let bold_family = if paint.bold_ready {
        FontFamily::Name(crate::fonts::MANUAL_BOLD_FONT.into())
    } else {
        font.family.clone()
    };
    for span in &spans {
        let mut font_id = font.clone();
        let mut color = paint.text;
        let mut background = Color32::TRANSPARENT;
        let mut extra = 0.0;
        let mut underline = Stroke::NONE;
        if span.style.code {
            font_id.family = FontFamily::Monospace;
            background = paint.code_bg;
        } else if span.style.bold {
            font_id.family = bold_family.clone();
            if !paint.bold_ready {
                font_id.size += 1.0;
                extra = 0.35;
            }
        }
        if span.style.url.is_some() {
            color = paint.link;
            underline = Stroke::new(1.0_f32, paint.link);
        }
        for (piece, hit) in highlight_pieces(&span.text, query) {
            job.append(
                &piece,
                0.0,
                TextFormat {
                    font_id: font_id.clone(),
                    extra_letter_spacing: extra,
                    color,
                    background: if hit { paint.highlight } else { background },
                    italics: span.style.italic,
                    underline,
                    ..Default::default()
                },
            );
        }
    }
    paint_job(ui, job, paint, &links);
}

struct Span {
    text: String,
    style: Style,
}

#[derive(Clone)]
struct Style {
    bold: bool,
    italic: bool,
    code: bool,
    url: Option<String>,
}

struct LinkHit {
    chars: std::ops::Range<usize>,
    url: String,
}

fn flatten(
    inlines: &[Inline],
    style: &Style,
    spans: &mut Vec<Span>,
    links: &mut Vec<LinkHit>,
    cursor: &mut usize,
) {
    for inline in inlines {
        match inline {
            Inline::Text(text) => push_text(text, style, spans, cursor),
            Inline::Code(text) => {
                let mut next = style.clone();
                next.code = true;
                next.bold = false;
                push_text(text, &next, spans, cursor);
            }
            Inline::Bold(inner) => {
                let mut next = style.clone();
                next.bold = true;
                flatten(inner, &next, spans, links, cursor);
            }
            Inline::Italic(inner) => {
                let mut next = style.clone();
                next.italic = true;
                flatten(inner, &next, spans, links, cursor);
            }
            Inline::Link { text, url } => {
                let start = *cursor;
                let mut next = style.clone();
                next.url = Some(url.clone());
                flatten(text, &next, spans, links, cursor);
                if *cursor > start {
                    links.push(LinkHit {
                        chars: start..*cursor,
                        url: url.clone(),
                    });
                }
            }
        }
    }
}

fn push_text(text: &str, style: &Style, spans: &mut Vec<Span>, cursor: &mut usize) {
    if text.is_empty() {
        return;
    }
    *cursor += text.chars().count();
    spans.push(Span {
        text: text.to_owned(),
        style: style.clone(),
    });
}

fn paint_job(ui: &mut egui::Ui, job: egui::text::LayoutJob, paint: &Paint, links: &[LinkHit]) {
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    if galley.is_empty() {
        return;
    }
    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().galley(rect.min, galley.clone(), paint.text);
    }
    let pointer = response
        .interact_pointer_pos()
        .or(response.hover_pos())
        .map(|pos| pos - rect.min);
    let Some(local) = pointer else {
        return;
    };
    let Some(url) = link_at(&galley, links, local) else {
        return;
    };
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

fn link_at(galley: &egui::Galley, links: &[LinkHit], local: Vec2) -> Option<String> {
    let index = galley.cursor_from_pos(local).ccursor.index;
    links
        .iter()
        .find(|link| index >= link.chars.start && index < link.chars.end)
        .or_else(|| {
            links
                .iter()
                .find(|link| index == link.chars.end && link.chars.end > link.chars.start)
        })
        .map(|link| link.url.clone())
}

fn finite_width(width: f32) -> f32 {
    if width.is_finite() {
        width.max(1.0)
    } else {
        520.0
    }
}

fn parse(markdown: &str) -> Vec<Block> {
    let markdown = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let mut lines = markdown
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .peekable();
    let mut blocks = Vec::new();
    let mut paragraph = Vec::new();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush_paragraph(&mut paragraph, &mut blocks);
            continue;
        }
        if trimmed.starts_with("```") {
            flush_paragraph(&mut paragraph, &mut blocks);
            let mut code = String::new();
            for code_line in lines.by_ref() {
                if code_line.trim().starts_with("```") {
                    break;
                }
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(code_line.trim_end_matches('\r'));
            }
            blocks.push(Block::Code(code));
            continue;
        }
        if is_rule(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(Block::Rule);
            continue;
        }
        if let Some((level, rest)) = heading(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            let inlines = parse_inlines(rest);
            if !inlines.is_empty() {
                blocks.push(Block::Heading { level, inlines });
            }
            continue;
        }
        if let Some(rest) = bullet(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            let item = collect_continuation(&mut lines, rest);
            blocks.push(Block::Bullet(parse_inlines(&item)));
            continue;
        }
        if let Some((index, rest)) = numbered(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            let item = collect_continuation(&mut lines, rest);
            blocks.push(Block::Numbered {
                index,
                inlines: parse_inlines(&item),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>').map(str::trim) {
            flush_paragraph(&mut paragraph, &mut blocks);
            let mut quote = rest.to_owned();
            while let Some(next) = lines.peek().copied() {
                let next_trim = next.trim();
                if let Some(more) = next_trim.strip_prefix('>') {
                    quote.push(' ');
                    quote.push_str(more.trim());
                    lines.next();
                } else {
                    break;
                }
            }
            blocks.push(Block::Quote(parse_inlines(&quote)));
            continue;
        }
        paragraph.push(trimmed.to_owned());
    }
    flush_paragraph(&mut paragraph, &mut blocks);
    blocks
}

fn flush_paragraph(paragraph: &mut Vec<String>, blocks: &mut Vec<Block>) {
    if paragraph.is_empty() {
        return;
    }
    let text = paragraph.join(" ");
    paragraph.clear();
    let inlines = parse_inlines(&text);
    if !inlines.is_empty() {
        blocks.push(Block::Paragraph(inlines));
    }
}

fn collect_continuation<'a>(
    lines: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
    first: &str,
) -> String {
    let mut item = first.to_owned();
    while let Some(next) = lines.peek().copied() {
        if is_continuation(next) {
            item.push(' ');
            item.push_str(next.trim());
            lines.next();
        } else {
            break;
        }
    }
    item
}

fn is_continuation(line: &str) -> bool {
    (line.starts_with("  ") || line.starts_with('\t')) && !line.trim().is_empty()
}

fn is_rule(trimmed: &str) -> bool {
    let marks = trimmed.chars().filter(|c| *c == '-' || *c == '*').count();
    marks >= 3 && trimmed.chars().all(|c| matches!(c, '-' | '*' | ' '))
}

fn heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    if !(1..=3).contains(&hashes) {
        return None;
    }
    let rest = trimmed[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest.trim()))
}

fn bullet(trimmed: &str) -> Option<&str> {
    trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
}

fn numbered(trimmed: &str) -> Option<(usize, &str)> {
    let (digits, rest) = trimmed.split_once('.')?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let rest = rest.strip_prefix(' ')?;
    Some((digits.parse().ok()?, rest))
}

#[derive(Clone, Copy)]
enum Delim {
    Star2,
    Under2,
    Star1,
    Under1,
}

fn parse_inlines(input: &str) -> Vec<Inline> {
    let chars: Vec<char> = input.chars().collect();
    parse_inlines_at(&chars, 0, chars.len()).0
}

fn parse_inlines_at(chars: &[char], mut index: usize, end: usize) -> (Vec<Inline>, usize) {
    let mut out = Vec::new();
    let mut buf = String::new();
    while index < end {
        if chars[index] == '`' {
            let fence = if chars.get(index + 1) == Some(&'`')
                && find_backticks(chars, index + 2, end, 2).is_some()
            {
                2
            } else {
                1
            };
            if let Some(close) = find_backticks(chars, index + fence, end, fence) {
                flush_text(&mut buf, &mut out);
                let text: String = chars[index + fence..close].iter().collect();
                let text = text.trim().to_owned();
                if !text.is_empty() {
                    out.push(Inline::Code(text));
                }
                index = close + fence;
                continue;
            }
        }
        if chars[index] == '[' {
            if let Some((text_end, url_start, url_end, after)) = find_link(chars, index, end) {
                flush_text(&mut buf, &mut out);
                let label: String = chars[index + 1..text_end].iter().collect();
                let url: String = chars[url_start..url_end].iter().collect();
                let text = parse_inlines(&label);
                if !text.is_empty() {
                    out.push(Inline::Link { text, url });
                }
                index = after;
                continue;
            }
        }
        if let Some(delim) = double_delim(chars, index) {
            if let Some(close) = find_delim(chars, index + 2, end, delim) {
                if close > index + 2 {
                    flush_text(&mut buf, &mut out);
                    let (inner, _) = parse_inlines_at(chars, index + 2, close);
                    if !inner.is_empty() {
                        out.push(Inline::Bold(inner));
                    }
                    index = close + 2;
                    continue;
                }
            }
        }
        if let Some(delim) = single_delim(chars, index) {
            if let Some(close) = find_delim(chars, index + 1, end, delim) {
                if close > index + 1 {
                    flush_text(&mut buf, &mut out);
                    let (inner, _) = parse_inlines_at(chars, index + 1, close);
                    if !inner.is_empty() {
                        out.push(Inline::Italic(inner));
                    }
                    index = close + 1;
                    continue;
                }
            }
        }
        buf.push(chars[index]);
        index += 1;
    }
    flush_text(&mut buf, &mut out);
    (out, index)
}

fn flush_text(buf: &mut String, out: &mut Vec<Inline>) {
    if !buf.is_empty() {
        out.push(Inline::Text(std::mem::take(buf)));
    }
}

fn double_delim(chars: &[char], index: usize) -> Option<Delim> {
    match (chars.get(index), chars.get(index + 1)) {
        (Some('*'), Some('*')) => Some(Delim::Star2),
        (Some('_'), Some('_')) if can_open_underscore(chars, index) => Some(Delim::Under2),
        _ => None,
    }
}

fn single_delim(chars: &[char], index: usize) -> Option<Delim> {
    match chars.get(index) {
        Some('*') if chars.get(index + 1) != Some(&'*') => Some(Delim::Star1),
        Some('_') if chars.get(index + 1) != Some(&'_') && can_open_underscore(chars, index) => {
            Some(Delim::Under1)
        }
        _ => None,
    }
}

fn can_open_underscore(chars: &[char], index: usize) -> bool {
    index == 0 || !chars[index - 1].is_ascii_alphanumeric()
}

fn find_delim(chars: &[char], from: usize, end: usize, delim: Delim) -> Option<usize> {
    let mut index = from;
    while index < end {
        let matched = match delim {
            Delim::Star2 => chars[index] == '*' && chars.get(index + 1) == Some(&'*'),
            Delim::Under2 => chars[index] == '_' && chars.get(index + 1) == Some(&'_'),
            Delim::Star1 => chars[index] == '*' && chars.get(index + 1) != Some(&'*'),
            Delim::Under1 => {
                chars[index] == '_'
                    && chars.get(index + 1) != Some(&'_')
                    && chars
                        .get(index + 1)
                        .is_none_or(|next| !next.is_ascii_alphanumeric())
            }
        };
        if matched {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn find_backticks(chars: &[char], from: usize, end: usize, fence: usize) -> Option<usize> {
    let mut index = from;
    while index + fence <= end {
        if chars[index..index + fence].iter().all(|c| *c == '`') {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn find_link(chars: &[char], start: usize, end: usize) -> Option<(usize, usize, usize, usize)> {
    let mut index = start + 1;
    let text_end = loop {
        if index >= end || chars[index] == '[' {
            return None;
        }
        if chars[index] == ']' {
            break index;
        }
        index += 1;
    };
    if chars.get(text_end + 1) != Some(&'(') {
        return None;
    }
    let url_start = text_end + 2;
    let mut url_end = url_start;
    while url_end < end && chars[url_end] != ')' {
        if chars[url_end].is_whitespace() {
            return None;
        }
        url_end += 1;
    }
    if url_end >= end || url_end == url_start {
        return None;
    }
    Some((text_end, url_start, url_end, url_end + 1))
}

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let needle: Vec<char> = needle.chars().collect();
    if needle.is_empty() {
        return true;
    }
    let haystack: Vec<char> = haystack.chars().collect();
    haystack.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(&needle)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
    })
}

/// Splits `text` into plain and matched pieces. The pieces join back to `text`.
fn highlight_pieces(text: &str, query: &str) -> Vec<(String, bool)> {
    let needle: Vec<char> = query.trim().chars().collect();
    let chars: Vec<char> = text.chars().collect();
    if needle.is_empty() || chars.len() < needle.len() {
        return vec![(text.to_owned(), false)];
    }
    let matches_at = |index: usize| {
        index + needle.len() <= chars.len()
            && chars[index..index + needle.len()]
                .iter()
                .zip(&needle)
                .all(|(left, right)| left.eq_ignore_ascii_case(right))
    };
    let mut pieces = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if matches_at(index) {
            let end = index + needle.len();
            pieces.push((chars[index..end].iter().collect(), true));
            index = end;
            continue;
        }
        let start = index;
        index += 1;
        while index < chars.len() && !matches_at(index) {
            index += 1;
        }
        pieces.push((chars[start..index].iter().collect(), false));
    }
    pieces
}

fn plain_text(blocks: &[Block]) -> String {
    let mut text = String::new();
    for block in blocks {
        match block {
            Block::Heading { inlines, .. }
            | Block::Paragraph(inlines)
            | Block::Bullet(inlines)
            | Block::Numbered { inlines, .. }
            | Block::Quote(inlines) => append_plain(inlines, &mut text),
            Block::Code(code) => text.push_str(code),
            Block::Rule => {}
        }
    }
    text
}

fn append_plain(inlines: &[Inline], text: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Text(value) | Inline::Code(value) => text.push_str(value),
            Inline::Bold(inner) | Inline::Italic(inner) => append_plain(inner, text),
            Inline::Link { text: inner, .. } => append_plain(inner, text),
        }
    }
}

fn contains_link(blocks: &[Block], url_part: &str) -> bool {
    fn walk(inlines: &[Inline], url_part: &str) -> bool {
        inlines.iter().any(|inline| match inline {
            Inline::Link { url, text } => url.contains(url_part) || walk(text, url_part),
            Inline::Bold(inner) | Inline::Italic(inner) => walk(inner, url_part),
            Inline::Text(_) | Inline::Code(_) => false,
        })
    }
    blocks.iter().any(|block| match block {
        Block::Heading { inlines, .. }
        | Block::Paragraph(inlines)
        | Block::Bullet(inlines)
        | Block::Numbered { inlines, .. }
        | Block::Quote(inlines) => walk(inlines, url_part),
        Block::Code(_) | Block::Rule => false,
    })
}

#[cfg(test)]
mod tests {
    use eframe::egui::Pos2;

    use super::*;

    #[test]
    fn emphasis_code_links_and_lists_parse() {
        let blocks = parse(
            "# Title\n\nHello **bold** and *italic* and `code` and [a site](https://example.com).\n\n- one\n  continued\n- two\n\n1. first\n",
        );
        assert!(matches!(blocks[0], Block::Heading { level: 1, .. }));
        let text = plain_text(&blocks);
        assert!(text.contains("bold"));
        assert!(text.contains("italic"));
        assert!(text.contains("code"));
        assert!(text.contains("a site"));
        assert!(!text.contains("**"));
        assert!(!text.contains('`'));
        assert!(contains_link(&blocks, "https://example.com"));
        assert!(text.contains("one continued"));
        assert!(matches!(
            blocks.last(),
            Some(Block::Numbered { index: 1, .. })
        ));
    }

    #[test]
    fn underscores_inside_words_stay_plain() {
        let blocks = parse("hold_creation and note_key and __real bold__\n");
        let text = plain_text(&blocks);
        assert_eq!(text, "hold_creation and note_key and real bold");
        assert!(matches!(
            blocks[0],
            Block::Paragraph(ref inlines) if inlines.iter().any(|inline| matches!(inline, Inline::Bold(_)))
        ));
    }

    #[test]
    fn shipped_pages_are_readable_markdown() {
        assert!(SECTIONS.len() >= 8);
        for section in SECTIONS {
            assert!(!section.title.is_empty());
            assert!(!section.markdown.contains('—'), "{}", section.title);
            assert!(!section.markdown.contains('–'), "{}", section.title);
            let blocks = parse(section.markdown);
            assert!(!blocks.is_empty(), "{}", section.title);
            let text = plain_text(&blocks);
            assert!(!text.contains("**"), "{}", section.title);
            assert!(!text.contains('`'), "{}", section.title);
            assert!(!text.contains("]("), "{}", section.title);
        }
        let moving = SECTIONS
            .iter()
            .find(|section| section.title == "Moving around")
            .expect("moving around");
        assert!(moving.markdown.contains("Shift"));
        assert!(moving.markdown.contains("Page Up"));
        assert!(moving.markdown.contains("wheel"));
        let files = SECTIONS
            .iter()
            .find(|section| section.title == "Files and Backups")
            .expect("files");
        assert!(contains_link(&parse(files.markdown), "gnu.org"));
        let titles: Vec<_> = SECTIONS.iter().map(|section| section.title).collect();
        let at = |name: &str| titles.iter().position(|title| *title == name).unwrap();
        assert!(at("Playback") < at("Moving around"));
        assert_eq!(at("Files and Backups"), at("Editing") + 1);
        assert!(titles.contains(&"Level Panes"));
        assert!(titles.contains(&"Customization"));
        assert!(titles.contains(&"Extra"));
        let customization = &SECTIONS[at("Customization")].markdown;
        for word in [
            "Options",
            "Hotkeys",
            "Appearance",
            "Noteskins",
            "Judgement Graphics",
        ] {
            assert!(customization.contains(word), "{word}");
        }
        let speed = SECTIONS[at("Speed and pauses")].markdown.to_lowercase();
        for word in ["delay", "warp", "scroll", "speed", "label", "fake"] {
            assert!(speed.contains(word), "{word}");
        }
        let extra = &SECTIONS[at("Extra")].markdown;
        assert!(extra.contains("4k"));
        assert!(extra.contains("6k"));
        assert!(extra.contains("93%"));
        assert!(extra.contains("Song List Generator"));
        assert!(extra.contains("Pattern library"));
        assert!(extra.contains("column 1"));
        assert!(SECTIONS[at("Placing notes")].markdown.contains("Hold split gap"));
        assert!(SECTIONS[at("Placing notes")].markdown.contains("Roll split gap"));
        assert!(SECTIONS[at("Playlist")].markdown.contains("one after another"));
    }

    #[test]
    fn search_matches_page_text_and_ignores_case() {
        let hits = matching_sections("playlist");
        assert!(hits.iter().any(|index| SECTIONS[*index].title == "Playlist"));
        assert!(matching_sections("   ").len() == SECTIONS.len());
        assert!(matching_sections("this phrase is not in the manual").is_empty());
        let pieces = highlight_pieces("Hold Shift and Page Up", "shift");
        assert_eq!(
            pieces
                .iter()
                .filter(|(_, hit)| *hit)
                .map(|(text, _)| text.as_str())
                .collect::<Vec<_>>(),
            vec!["Shift"]
        );
        let joined: String = pieces.into_iter().map(|(text, _)| text).collect();
        assert_eq!(joined, "Hold Shift and Page Up");
    }

    #[test]
    fn manual_pages_render() {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(900.0, 700.0),
        ));
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for section in SECTIONS {
                    show(ui, section.markdown);
                }
            });
        });
    }
}
