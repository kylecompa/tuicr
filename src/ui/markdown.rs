//! Rendered markdown for PR descriptions and PR conversation comments.
//!
//! The raw view (`comment_panel::markdown_body_lines`) keeps the source text
//! and only colours it. This module draws the document instead: headings lose
//! their `#`, list items get bullets, task items get check boxes, tables get
//! borders, and images and videos become `[image: alt]` / `[video: name]`
//! placeholders. `App::markdown_rendered` picks between the two. The renderer
//! also reports which row each placeholder landed on (`RenderedBody::media`),
//! so a key on that row can open the media.
//!
//! Prose is word-wrapped to `width`. Fenced code and table rows are never
//! wrapped: the diff view's horizontal scroll reaches what does not fit.
//!
//! A paragraph that is only a video URL (a `.mp4`/`.mov`/`.webm`/`.m4v` file,
//! or a bare `github.com/user-attachments/assets/…` link, which is how GitHub
//! embeds uploaded videos) is a video.
//!
//! HTML is not rendered. The only tags it understands are `<img>` and
//! `<video>` (placeholders), `<details>`/`<summary>` (dropped, so the content shows
//! expanded), `<br>` (a line break) and comments (hidden, as on GitHub). Any
//! other tag stays as raw text.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::syntax::SyntaxHighlighter;
use crate::syntax::cmark::MarkdownPalette;
use crate::theme::Theme;
use crate::vcs::tabify;

type Run = (Style, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaKind {
    Image,
    Video,
}

/// An image or video a markdown body shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MediaRef {
    pub(crate) kind: MediaKind,
    /// Alt text, or the URL's last path segment when there is none.
    pub(crate) label: String,
    pub(crate) url: String,
}

impl MediaRef {
    fn new(kind: MediaKind, label: &str, url: &str) -> Self {
        let label = label.trim();
        let label = if label.is_empty() {
            url.split(['?', '#'])
                .next()
                .unwrap_or(url)
                .rsplit('/')
                .find(|s| !s.is_empty())
                .unwrap_or(match kind {
                    MediaKind::Image => "image",
                    MediaKind::Video => "video",
                })
        } else {
            label
        };
        Self {
            kind,
            label: label.to_string(),
            url: url.to_string(),
        }
    }

    /// `image` or `video`.
    pub(crate) fn noun(&self) -> &'static str {
        match self.kind {
            MediaKind::Image => "image",
            MediaKind::Video => "video",
        }
    }

    /// The text drawn in place of the media: `[image: alt]`.
    pub(crate) fn placeholder(&self) -> String {
        format!("[{}: {}]", self.noun(), self.label)
    }
}

/// Rendered lines plus the row (index into `lines`) of every media
/// placeholder, in document order.
pub(crate) struct RenderedBody {
    pub(crate) lines: Vec<Line<'static>>,
    pub(crate) media: Vec<(usize, MediaRef)>,
}

/// Render `body` as styled lines no wider than `width` (prose only; code and
/// tables keep their natural width). Always returns at least one line.
pub(crate) fn render(theme: &Theme, body: &str, width: usize) -> Vec<Line<'static>> {
    render_with_media(theme, body, width).lines
}

/// `render`, and where each media placeholder landed.
pub(crate) fn render_with_media(theme: &Theme, body: &str, width: usize) -> RenderedBody {
    render_with(theme.syntax_highlighter(), body, width)
}

fn render_with(hl: &SyntaxHighlighter, body: &str, width: usize) -> RenderedBody {
    let mut renderer = Renderer::new(hl, width.max(1));
    renderer.run(body);
    renderer.finish()
}

/// A URL that names a video: a video file, or a GitHub attachment link (GitHub
/// embeds uploaded images as `<img>` or `![]()`, and uploaded videos as the
/// bare link).
fn is_video_url(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if !(path.starts_with("https://") || path.starts_with("http://")) {
        return false;
    }
    [".mp4", ".mov", ".webm", ".m4v"]
        .iter()
        .any(|ext| path.ends_with(ext))
        || path.starts_with("https://github.com/user-attachments/assets/")
}

/// A markdown body as display lines: rendered, or the coloured source
/// (`comment_panel::markdown_body_lines`) when `rendered` is false.
pub(crate) fn body_lines(
    theme: &Theme,
    body: &str,
    width: usize,
    rendered: bool,
) -> Vec<Line<'static>> {
    if rendered {
        render(theme, body, width)
    } else {
        crate::ui::comment_panel::markdown_body_lines(theme, body, width)
    }
}

struct ListLevel {
    /// Next number for an ordered list, `None` for bullets.
    next: Option<u64>,
    /// Width of this level's marker; nested content indents by it.
    marker_width: usize,
}

struct Table {
    rows: Vec<Vec<Vec<Run>>>,
    row: Vec<Vec<Run>>,
    header_rows: usize,
    /// Media in the table, keyed by table row index.
    media: Vec<(usize, MediaRef)>,
}

struct Renderer<'a> {
    hl: &'a SyntaxHighlighter,
    palette: &'a MarkdownPalette,
    width: usize,
    out: Vec<Line<'static>>,
    runs: Vec<Run>,
    styles: Vec<Style>,
    lists: Vec<ListLevel>,
    /// Marker for the first line of the current list item, until it is drawn.
    marker: Option<String>,
    quote_depth: usize,
    /// A blank line separates the next block from the previous one.
    pending_blank: bool,
    /// Language and text of the fenced or indented code block being read.
    code: Option<(String, String)>,
    table: Option<Table>,
    /// Alt text and URL of the image being read.
    image: Option<(String, String)>,
    /// Source of the HTML block being read.
    html_block: Option<String>,
    /// Media placed so far: output row and reference.
    media: Vec<(usize, MediaRef)>,
    /// Media in `runs` not yet flushed: byte offset into the runs' text.
    pending_media: Vec<(usize, MediaRef)>,
}

impl<'a> Renderer<'a> {
    fn new(hl: &'a SyntaxHighlighter, width: usize) -> Self {
        let palette = hl.markdown_palette();
        Self {
            hl,
            palette,
            width,
            out: Vec::new(),
            runs: Vec::new(),
            styles: vec![palette.base],
            lists: Vec::new(),
            marker: None,
            quote_depth: 0,
            pending_blank: false,
            code: None,
            table: None,
            image: None,
            html_block: None,
            media: Vec::new(),
            pending_media: Vec::new(),
        }
    }

    /// Append a media placeholder to the inline buffer and remember where.
    fn push_media(&mut self, media: MediaRef) {
        let offset = self.runs.iter().map(|(_, t)| t.len()).sum();
        let style = self.style().patch(self.palette.link);
        self.runs.push((style, media.placeholder()));
        self.pending_media.push((offset, media));
    }

    fn style(&self) -> Style {
        self.styles.last().copied().unwrap_or(self.palette.base)
    }

    fn push_style(&mut self, style: Style) {
        let merged = self.style().patch(style);
        self.styles.push(merged);
    }

    fn pop_style(&mut self) {
        if self.styles.len() > 1 {
            self.styles.pop();
        }
    }

    fn push_text(&mut self, text: &str, style: Style) {
        if let Some((alt, _)) = self.image.as_mut() {
            alt.push_str(text);
        } else if let Some((_, code)) = self.code.as_mut() {
            code.push_str(text);
        } else if let Some(html) = self.html_block.as_mut() {
            html.push_str(text);
        } else {
            self.runs.push((style, text.to_string()));
        }
    }

    fn run(&mut self, body: &str) {
        let mut options = Options::empty();
        options.insert(Options::ENABLE_STRIKETHROUGH);
        options.insert(Options::ENABLE_TABLES);
        options.insert(Options::ENABLE_TASKLISTS);

        for event in Parser::new_ext(body, options) {
            self.event(event);
        }
    }

    fn event(&mut self, event: Event<'_>) {
        let palette = self.palette;
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.push_text(&text, self.style()),
            Event::Code(text) => {
                let style = self.style().patch(palette.code);
                self.push_text(&text, style);
            }
            Event::SoftBreak => self.push_text(" ", self.style()),
            Event::HardBreak => self.push_text("\n", self.style()),
            Event::Rule => {
                self.flush();
                self.begin_block();
                let width = self.width.saturating_sub(self.prefix_width()).max(1);
                let rule = vec![(palette.list, "─".repeat(width))];
                self.emit(rule);
                self.pending_blank = true;
            }
            Event::TaskListMarker(checked) => {
                self.marker = Some(if checked { "☑ " } else { "☐ " }.to_string());
                if let Some(level) = self.lists.last_mut() {
                    level.marker_width = 2;
                }
            }
            Event::Html(html) => self.push_text(&html, self.style()),
            Event::InlineHtml(html) => {
                if let Some(block) = self.html_block.as_mut() {
                    block.push_str(&html);
                } else {
                    self.push_html(&html);
                }
            }
            Event::FootnoteReference(name) => {
                self.push_text(&format!("[^{name}]"), self.style());
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => {
                let style = self.style().patch(palette.code);
                self.push_text(&text, style);
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        let palette = self.palette;
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { .. } => {
                self.flush();
                self.push_style(palette.heading.add_modifier(Modifier::BOLD));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.begin_block();
                self.quote_depth += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some((lang, String::new()));
            }
            Tag::HtmlBlock => {
                self.flush();
                self.html_block = Some(String::new());
            }
            Tag::List(start) => {
                self.flush();
                if self.lists.is_empty() {
                    self.begin_block();
                }
                self.lists.push(ListLevel {
                    next: start,
                    marker_width: 0,
                });
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(ListLevel {
                        next: Some(n),
                        marker_width,
                    }) => {
                        let marker = format!("{n}. ");
                        *n += 1;
                        *marker_width = marker.width();
                        marker
                    }
                    Some(level) => {
                        level.marker_width = 2;
                        "• ".to_string()
                    }
                    None => String::new(),
                };
                self.marker = Some(marker);
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(Table {
                    rows: Vec::new(),
                    row: Vec::new(),
                    header_rows: 0,
                    media: Vec::new(),
                });
            }
            Tag::TableHead | Tag::TableRow => {}
            Tag::TableCell => {
                self.runs.clear();
                self.pending_media.clear();
            }
            Tag::Emphasis => self.push_style(palette.italic.add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.push_style(palette.bold.add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => {
                self.push_style(palette.strike.add_modifier(Modifier::CROSSED_OUT));
            }
            Tag::Link { .. } => self.push_style(palette.link.add_modifier(Modifier::UNDERLINED)),
            Tag::Image { dest_url, .. } => {
                self.image = Some((String::new(), dest_url.to_string()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.promote_video_link();
                self.flush();
                self.pending_blank = true;
            }
            TagEnd::Heading(_) => {
                self.flush();
                self.pop_style();
                self.pending_blank = true;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
                self.pending_blank = true;
            }
            TagEnd::CodeBlock => {
                if let Some((lang, code)) = self.code.take() {
                    self.emit_code(&lang, &code);
                }
                self.pending_blank = true;
            }
            TagEnd::HtmlBlock => {
                if let Some(html) = self.html_block.take() {
                    self.emit_html_block(&html);
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.pending_blank = true;
                }
            }
            TagEnd::Item => {
                self.flush();
                self.marker = None;
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.runs);
                let media = std::mem::take(&mut self.pending_media);
                if let Some(table) = self.table.as_mut() {
                    let row = table.rows.len();
                    table.media.extend(media.into_iter().map(|(_, m)| (row, m)));
                    table.row.push(cell);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = self.table.as_mut() {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                    if matches!(tag, TagEnd::TableHead) {
                        table.header_rows = table.rows.len();
                    }
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.emit_table(table);
                }
                self.pending_blank = true;
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                self.pop_style();
            }
            TagEnd::Image => {
                if let Some((alt, url)) = self.image.take() {
                    self.push_media(MediaRef::new(MediaKind::Image, &alt, &url));
                }
            }
            _ => {}
        }
    }

    /// Insert the separating blank line owed to the previous block.
    fn begin_block(&mut self) {
        if self.pending_blank && !self.out.is_empty() {
            let prefix = self.quote_prefix();
            self.out.push(Line::from(prefix));
        }
        self.pending_blank = false;
    }

    fn quote_prefix(&self) -> Vec<Span<'static>> {
        (0..self.quote_depth)
            .map(|_| Span::styled("▎ ", self.palette.quote))
            .collect()
    }

    /// Display width of the prefix on continuation lines: quote bars plus the
    /// indent of every open list level.
    fn prefix_width(&self) -> usize {
        self.quote_depth * 2 + self.lists.iter().map(|l| l.marker_width).sum::<usize>()
    }

    /// Prefix for the next line: the pending list marker on an item's first
    /// line, spaces under it afterwards.
    fn take_prefix(&mut self) -> Vec<Span<'static>> {
        let mut spans = self.quote_prefix();
        let levels = self.lists.len();
        let outer: usize = self
            .lists
            .iter()
            .take(levels.saturating_sub(1))
            .map(|l| l.marker_width)
            .sum();
        if outer > 0 {
            spans.push(Span::raw(" ".repeat(outer)));
        }
        if let Some(level) = self.lists.last() {
            match self.marker.take() {
                Some(marker) if !marker.is_empty() => {
                    spans.push(Span::styled(marker, self.palette.list));
                }
                _ if level.marker_width > 0 => {
                    spans.push(Span::raw(" ".repeat(level.marker_width)));
                }
                _ => {}
            }
        }
        spans
    }

    /// Emit one line: prefix, then `runs` as spans.
    fn emit(&mut self, runs: Vec<Run>) {
        let mut spans = self.take_prefix();
        spans.extend(
            runs.into_iter()
                .filter(|(_, t)| !t.is_empty())
                .map(|(style, text)| Span::styled(tabify(&text), style)),
        );
        self.out.push(Line::from(spans));
    }

    /// A paragraph that is only a video URL becomes a video placeholder.
    fn promote_video_link(&mut self) {
        if !self.pending_media.is_empty() {
            return;
        }
        let text: String = self.runs.iter().map(|(_, t)| t.as_str()).collect();
        let url = text.trim();
        if !url.is_empty() && !url.contains(char::is_whitespace) && is_video_url(url) {
            let media = MediaRef::new(MediaKind::Video, "", url);
            self.runs.clear();
            self.push_media(media);
        }
    }

    /// Word-wrap the buffered inline runs and emit them as lines.
    fn flush(&mut self) {
        self.flush_lines(false);
    }

    /// `flush`; with `separate`, every non-blank line of the buffer is its own
    /// block (blank lines between them, blank lines in the source dropped).
    fn flush_lines(&mut self, separate: bool) {
        let media = std::mem::take(&mut self.pending_media);
        if self.runs.iter().all(|(_, t)| t.trim().is_empty()) {
            self.runs.clear();
            return;
        }
        if !separate {
            self.begin_block();
        }
        let runs = std::mem::take(&mut self.runs);
        let text: String = runs.iter().map(|(_, t)| t.as_str()).collect();
        let avail = self.width.saturating_sub(self.prefix_width()).max(1);
        let mut base = 0usize;
        for logical in text.split('\n') {
            let next_base = base + logical.len() + 1;
            if separate {
                if logical.trim().is_empty() {
                    base = next_base;
                    continue;
                }
                self.begin_block();
            }
            for range in word_wrap(logical, avail) {
                let range = base + range.start..base + range.end;
                let row = self.out.len();
                for (offset, item) in &media {
                    if range.contains(offset) {
                        self.media.push((row, item.clone()));
                    }
                }
                self.emit(slice_runs(&runs, range));
            }
            if separate {
                self.pending_blank = true;
            }
            base = next_base;
        }
    }

    fn emit_code(&mut self, lang: &str, code: &str) {
        self.begin_block();
        let code = code.strip_suffix('\n').unwrap_or(code);
        // Reuse the raw highlighter's fenced-block path so code is coloured the
        // same in both views.
        let fence = "~~~~~~~~";
        let wrapped = format!("{fence}{lang}\n{code}\n{fence}");
        let highlighted = self.hl.highlight_markdown_body(&wrapped);
        for (idx, line) in code.split('\n').enumerate() {
            let runs = highlighted
                .get(idx + 1)
                .and_then(|l| l.clone())
                .unwrap_or_else(|| vec![(self.palette.base, line.to_string())]);
            let mut with_indent = vec![(self.palette.base, "  ".to_string())];
            with_indent.extend(runs);
            self.emit(with_indent);
        }
    }

    fn emit_table(&mut self, table: Table) {
        self.begin_block();
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        let mut widths = vec![0usize; columns];
        for row in &table.rows {
            for (idx, cell) in row.iter().enumerate() {
                widths[idx] = widths[idx].max(runs_width(cell));
            }
        }
        let border = self.palette.list;
        let rule = |left: &str, mid: &str, right: &str| -> Vec<Run> {
            let body = widths
                .iter()
                .map(|w| "─".repeat(w + 2))
                .collect::<Vec<_>>()
                .join(mid);
            vec![(border, format!("{left}{body}{right}"))]
        };
        self.emit(rule("┌", "┬", "┐"));
        for (row_idx, row) in table.rows.iter().enumerate() {
            if row_idx > 0 && row_idx == table.header_rows {
                self.emit(rule("├", "┼", "┤"));
            }
            let header = row_idx < table.header_rows;
            let out_row = self.out.len();
            for (_, item) in table.media.iter().filter(|(r, _)| *r == row_idx) {
                self.media.push((out_row, item.clone()));
            }
            let mut line: Vec<Run> = vec![(border, "│".to_string())];
            for (idx, width) in widths.iter().enumerate() {
                let cell = row.get(idx).cloned().unwrap_or_default();
                line.push((self.palette.base, " ".to_string()));
                let pad = width.saturating_sub(runs_width(&cell));
                for (style, text) in cell {
                    let style = if header {
                        style.add_modifier(Modifier::BOLD)
                    } else {
                        style
                    };
                    line.push((style, text));
                }
                line.push((self.palette.base, " ".repeat(pad + 1)));
                line.push((border, "│".to_string()));
            }
            self.emit(line);
        }
        self.emit(rule("└", "┴", "┘"));
    }

    fn emit_html_block(&mut self, html: &str) {
        self.push_html(html);
        self.flush_lines(true);
    }

    /// Append HTML source to the inline buffer: comments vanish, `<img>` and
    /// `<video>` become placeholders, `<details>`/`<summary>` vanish, `<br>`
    /// breaks the line, and anything else stays verbatim.
    fn push_html(&mut self, html: &str) {
        let base = self.style();
        let mut rest = html;
        while let Some(open) = rest.find('<') {
            if open > 0 {
                self.runs.push((base, rest[..open].to_string()));
            }
            let tail = &rest[open..];
            if let Some(after) = tail.strip_prefix("<!--") {
                rest = after.find("-->").map_or("", |end| &after[end + 3..]);
                continue;
            }
            let Some(close) = tail.find('>') else {
                self.runs.push((base, tail.to_string()));
                rest = "";
                break;
            };
            let tag = &tail[..=close];
            match tag_name(tag).as_str() {
                "img" => {
                    let alt = attribute(tag, "alt").unwrap_or_default();
                    let src = attribute(tag, "src").unwrap_or_default();
                    self.push_media(MediaRef::new(MediaKind::Image, &alt, &src));
                }
                "video" => {
                    let src = attribute(tag, "src").unwrap_or_default();
                    self.push_media(MediaRef::new(MediaKind::Video, "", &src));
                }
                "details" | "/details" | "summary" | "/summary" | "/video" => {}
                "br" | "br/" => self.runs.push((base, "\n".to_string())),
                _ => self.runs.push((base, tag.to_string())),
            }
            rest = &tail[close + 1..];
        }
        if !rest.is_empty() {
            self.runs.push((base, rest.to_string()));
        }
    }

    fn finish(mut self) -> RenderedBody {
        self.flush();
        while self
            .out
            .last()
            .is_some_and(|l| l.spans.iter().all(|s| s.content.trim().is_empty()))
        {
            self.out.pop();
        }
        if self.out.is_empty() {
            self.out.push(Line::default());
        }
        RenderedBody {
            lines: self.out,
            media: self.media,
        }
    }
}

/// Lower-cased tag name with a leading `/` for closing tags (`</b>` → `/b`).
fn tag_name(tag: &str) -> String {
    let inner = tag.trim_start_matches('<').trim_end_matches('>');
    let (slash, inner) = match inner.strip_prefix('/') {
        Some(rest) => ("/", rest),
        None => ("", inner),
    };
    let name: String = inner
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let self_closing = if name.eq_ignore_ascii_case("br") && inner.trim_end().ends_with('/') {
        "/"
    } else {
        ""
    };
    format!("{slash}{}{self_closing}", name.to_ascii_lowercase())
}

/// Value of attribute `name` in an HTML start tag (quoted with `"` or `'`).
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before = lower[..at].chars().next_back();
        if !before.is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = tag[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if quote == '"' || quote == '\'' {
            let value = &rest[1..];
            return value.find(quote).map(|end| value[..end].to_string());
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        return Some(rest[..end].trim_end_matches('/').to_string());
    }
    None
}

fn runs_width(runs: &[Run]) -> usize {
    runs.iter().map(|(_, t)| t.width()).sum()
}

/// Byte ranges of `text` wrapped at word boundaries to `width` columns. A word
/// wider than `width` is split by grapheme. Spaces at a break are dropped.
fn word_wrap(text: &str, width: usize) -> Vec<std::ops::Range<usize>> {
    let graphemes: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
    let byte_at = |idx: usize| graphemes.get(idx).map_or(text.len(), |&(at, _)| at);
    let mut lines = Vec::new();
    let mut i = 0usize;
    while i < graphemes.len() {
        while graphemes.get(i).is_some_and(|&(_, g)| g == " ") {
            i += 1;
        }
        if i >= graphemes.len() {
            break;
        }
        let mut used = 0usize;
        let mut j = i;
        let mut last_space = None;
        while let Some(&(_, g)) = graphemes.get(j) {
            let w = g.width();
            if used + w > width {
                break;
            }
            if g == " " {
                last_space = Some(j);
            }
            used += w;
            j += 1;
        }
        let end = if j >= graphemes.len() || graphemes[j].1 == " " {
            j
        } else if let Some(space) = last_space.filter(|&s| s > i) {
            space
        } else {
            j.max(i + 1)
        };
        let start = byte_at(i);
        let stop = byte_at(end);
        lines.push(start..start + text[start..stop].trim_end().len());
        i = end;
    }
    if lines.is_empty() {
        lines.push(0..0);
    }
    lines
}

/// The part of `runs` covering byte `range` of their concatenated text.
fn slice_runs(runs: &[Run], range: std::ops::Range<usize>) -> Vec<Run> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for (style, text) in runs {
        let end = at + text.len();
        let lo = range.start.max(at);
        let hi = range.end.min(end);
        if lo < hi {
            out.push((*style, text[lo - at..hi - at].to_string()));
        }
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line<'_>]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.to_string().trim_end().to_string())
            .collect()
    }

    fn rendered(body: &str, width: usize) -> Vec<String> {
        text(&render(&Theme::dark(), body, width))
    }

    #[test]
    fn should_drop_heading_markers_and_separate_blocks() {
        assert_eq!(
            rendered("## Summary\n\nAdds a **greet** function.", 80),
            vec!["Summary", "", "Adds a greet function."]
        );
    }

    #[test]
    fn should_style_strong_text_bold() {
        let lines = render(&Theme::dark(), "a **b** c", 80);
        let bold = lines[0]
            .spans
            .iter()
            .find(|s| s.content == "b")
            .expect("bold run");
        assert!(bold.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn should_draw_bullets_numbers_and_task_boxes() {
        assert_eq!(
            rendered("- one\n- [x] done\n- [ ] todo\n\n3. three\n4. four", 80),
            vec!["• one", "☑ done", "☐ todo", "", "3. three", "4. four"]
        );
    }

    #[test]
    fn should_indent_nested_lists_and_wrapped_items() {
        assert_eq!(
            rendered("- outer item text\n  - inner", 12),
            vec!["• outer item", "  text", "  • inner"]
        );
    }

    #[test]
    fn should_word_wrap_prose_at_width() {
        assert_eq!(
            rendered("alpha beta gamma delta", 11),
            vec!["alpha beta", "gamma delta"]
        );
    }

    #[test]
    fn should_split_a_word_longer_than_the_width() {
        assert_eq!(rendered("abcdefghij", 4), vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn should_show_images_as_placeholders() {
        assert_eq!(
            rendered("see ![login screen](https://x/a.png) here", 80),
            vec!["see [image: login screen] here"]
        );
        assert_eq!(
            rendered(
                "![](https://github.com/user-attachments/assets/abc-123)",
                80
            ),
            vec!["[image: abc-123]"]
        );
    }

    #[test]
    fn should_handle_html_images_details_and_comments() {
        let body = "<!-- template hint -->\n<details>\n<summary>Shots</summary>\n\n<img width=\"300\" alt=\"Diff view\" src=\"https://x/s.png\">\n\n</details>";
        assert_eq!(rendered(body, 80), vec!["Shots", "", "[image: Diff view]"]);
    }

    #[test]
    fn should_keep_unknown_html_raw() {
        assert_eq!(
            rendered("a <kbd>Ctrl</kbd> b", 80),
            vec!["a <kbd>Ctrl</kbd> b"]
        );
    }

    #[test]
    fn should_draw_tables_with_borders_and_no_wrapping() {
        assert_eq!(
            rendered("| Key | Value |\n| --- | --- |\n| mode | rendered |", 10),
            vec![
                "┌──────┬──────────┐",
                "│ Key  │ Value    │",
                "├──────┼──────────┤",
                "│ mode │ rendered │",
                "└──────┴──────────┘",
            ]
        );
    }

    #[test]
    fn should_indent_code_blocks_without_wrapping() {
        assert_eq!(
            rendered("text\n\n```rust\nfn main() { let long_name = 1; }\n```", 10),
            vec!["text", "", "  fn main() { let long_name = 1; }"]
        );
    }

    #[test]
    fn should_prefix_quotes_and_strip_inline_code_ticks() {
        assert_eq!(
            rendered("> quoted `x`\n\n---\n\nafter", 10),
            vec!["▎ quoted x", "", "──────────", "", "after"]
        );
    }

    #[test]
    fn should_break_lines_at_hard_breaks() {
        assert_eq!(rendered("one  \ntwo", 80), vec!["one", "two"]);
    }

    #[test]
    fn should_treat_a_paragraph_that_is_only_a_video_url_as_a_video() {
        assert_eq!(
            rendered(
                "https://github.com/user-attachments/assets/2222-bbbb\n\nhttps://x/demo.MP4?x=1\n\nsee https://x/a.mp4",
                80
            ),
            vec![
                "[video: 2222-bbbb]",
                "",
                "[video: demo.MP4]",
                "",
                "see https://x/a.mp4"
            ]
        );
        assert_eq!(
            rendered("<video src=\"https://x/clip.webm\"></video>", 80),
            vec!["[video: clip.webm]"]
        );
    }

    #[test]
    fn should_report_the_row_of_every_media_placeholder() {
        let body = "intro\n\n![one](https://x/1.png)\n\n| a |\n| - |\n| ![two](https://x/2.png) |\n\nlong words then ![three](https://x/3.png)\n\nhttps://x/v.mp4";
        let out = render_with_media(&Theme::dark(), body, 20);
        let text = text(&out.lines);
        let rows: Vec<(String, String)> = out
            .media
            .iter()
            .map(|(row, m)| (m.placeholder(), text[*row].clone()))
            .collect();
        for (placeholder, line) in &rows {
            assert!(
                line.contains(placeholder),
                "{placeholder} not on {line:?}: {text:?}"
            );
        }
        assert_eq!(
            rows.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
            vec![
                "[image: one]",
                "[image: two]",
                "[image: three]",
                "[video: v.mp4]"
            ]
        );
    }

    #[test]
    fn should_return_one_line_for_an_empty_body() {
        assert_eq!(rendered("", 80), vec![""]);
    }

    #[test]
    fn should_keep_multibyte_text_intact_when_wrapping() {
        assert_eq!(
            rendered("日本語 テキスト", 7),
            vec!["日本語", "テキス", "ト"]
        );
    }
}
