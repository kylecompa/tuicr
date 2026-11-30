//! Full-screen PR overview (`InputMode::PrOverview`, `<leader>o`,
//! `:overview`): the PR info panel (title, description, status, reviewers,
//! CI checks) followed by the PR conversation comments, in one scrollable
//! view with selectable media.

use ratatui::{
    Frame,
    layout::{Rect, Size},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

use ratatui_image::Image;

use crate::app::App;
use crate::model::CommentType;
use crate::ui::comment_panel::{self, CommentTypePresentation};
use crate::ui::markdown::{MediaKind, RenderedBody};
use crate::ui::pr_info_panel;
use crate::ui::styles;

/// Columns taken by the selection indicator in front of every row.
const INDICATOR_WIDTH: usize = 2;

/// The overview's rows at content `width`, and the row of every media
/// placeholder. Empty without PR metadata.
pub(crate) fn overview_content(app: &App, width: usize) -> RenderedBody {
    let mut out = RenderedBody {
        lines: Vec::new(),
        media: Vec::new(),
    };
    let Some(info) = app.pr_info.as_ref() else {
        return out;
    };
    let width = width.max(1);
    let rendered = app.markdown_rendered;
    let panel = pr_info_panel::build_pr_info_body(info, width, &app.theme, rendered);
    out.lines = panel.lines;
    out.media = panel.media;

    if info.issue_comments.is_empty() {
        return out;
    }
    out.lines.push(Line::default());
    out.lines.push(Line::from(Span::styled(
        format!("═══ PR #{} Comments ", info.details.number),
        styles::file_header_style(&app.theme),
    )));
    let note_type = CommentType::from_id("note");
    let presentation = CommentTypePresentation {
        label: app.comment_type_label(&note_type),
        color: app.comment_type_color(&note_type),
    };
    let body_width = comment_panel::comment_body_width(width);
    for comment in &info.issue_comments {
        let body = if rendered {
            crate::ui::markdown::render_with_media(&app.theme, &comment.body, body_width)
        } else {
            RenderedBody {
                lines: comment_panel::markdown_body_lines(&app.theme, &comment.body, body_width),
                media: Vec::new(),
            }
        };
        // Row 0 of the box is its top border.
        let start = out.lines.len() + 1;
        out.media
            .extend(body.media.into_iter().map(|(row, m)| (start + row, m)));
        out.lines.extend(comment_panel::format_comment_box(
            &app.theme,
            presentation.clone(),
            body.lines,
            None,
            width,
            comment.author.as_deref(),
        ));
    }
    out
}

/// Where an image is drawn: its first row and its size in cells.
pub(crate) struct ImageSlot {
    pub(crate) row: usize,
    pub(crate) size: Size,
    pub(crate) url: String,
}

/// `overview_content` with blank rows reserved under every loaded image's
/// placeholder, where the image is drawn.
pub(crate) struct OverviewLayout {
    pub(crate) body: RenderedBody,
    pub(crate) images: Vec<ImageSlot>,
}

/// Lay the overview out at `width` columns; an image takes at most
/// `max_image_rows` rows.
pub(crate) fn overview_layout(app: &App, width: usize, max_image_rows: u16) -> OverviewLayout {
    let content = overview_content(app, width);
    let max = Size::new(
        u16::try_from(width).unwrap_or(u16::MAX).max(1),
        max_image_rows.max(1),
    );
    let mut lines = Vec::with_capacity(content.lines.len());
    let mut media = Vec::with_capacity(content.media.len());
    let mut images = Vec::new();
    let mut pending = content.media.into_iter().peekable();
    for (row, line) in content.lines.into_iter().enumerate() {
        let new_row = lines.len();
        lines.push(line);
        while let Some((_, item)) = pending.next_if(|(r, _)| *r == row) {
            media.push((new_row, item.clone()));
            if item.kind != MediaKind::Image {
                continue;
            }
            if let Some(size) = app.overview_image_size(&item.url, max) {
                images.push(ImageSlot {
                    row: lines.len(),
                    size,
                    url: item.url,
                });
                lines.extend((0..size.height).map(|_| Line::default()));
            }
        }
    }
    OverviewLayout {
        body: RenderedBody { lines, media },
        images,
    }
}

pub(crate) fn render(frame: &mut Frame, app: &mut App, area: Rect) {
    let theme = &app.theme;
    frame.render_widget(Clear, area);
    let title = app
        .pr_info
        .as_ref()
        .map(|info| format!(" PR #{} Overview ", info.details.number))
        .unwrap_or_else(|| " PR Overview ".to_string());
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .style(styles::panel_style(theme))
        .border_style(styles::border_style(theme, true));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if app.pr_overview.fullscreen {
        render_fullscreen(frame, app, inner);
        return;
    }

    let width = (inner.width as usize).saturating_sub(INDICATOR_WIDTH);
    let height = inner.height as usize;
    let layout = overview_layout(app, width, (inner.height / 2).max(1));
    let content = layout.body;
    let state = &mut app.pr_overview;
    state.viewport_height = height;
    state.total_lines = content.lines.len();
    state.scroll = state
        .scroll
        .min(content.lines.len().saturating_sub(height.max(1)));
    state.media = content.media;
    if state.selected.is_some_and(|idx| idx >= state.media.len()) {
        state.selected = None;
    }
    let selected_row = state
        .selected
        .and_then(|idx| state.media.get(idx))
        .map(|(row, _)| *row);

    let indicator_style = styles::current_line_indicator_style(&app.theme);
    let lines: Vec<Line<'static>> = content
        .lines
        .into_iter()
        .enumerate()
        .skip(state.scroll)
        .take(height)
        .map(|(row, line)| {
            let selected = Some(row) == selected_row;
            let marker = if selected { "▶ " } else { "  " };
            let mut spans = vec![Span::styled(marker, indicator_style)];
            spans.extend(line.spans.into_iter().map(|span| {
                if selected {
                    let style = span.style.add_modifier(Modifier::REVERSED);
                    Span::styled(span.content, style)
                } else {
                    span
                }
            }));
            Line::from(spans)
        })
        .collect();
    frame.render_widget(
        Paragraph::new(lines).style(Style::default().bg(app.theme.panel_bg)),
        inner,
    );

    // Images draw only when wholly in view: terminal graphics cannot be
    // clipped by a scroll offset the way text can.
    let scroll = app.pr_overview.scroll;
    for slot in layout.images {
        let Some(top) = slot.row.checked_sub(scroll) else {
            continue;
        };
        if top + slot.size.height as usize > height {
            continue;
        }
        let area = Rect::new(
            inner.x + INDICATOR_WIDTH as u16,
            inner.y + top as u16,
            slot.size
                .width
                .min(inner.width.saturating_sub(INDICATOR_WIDTH as u16)),
            slot.size.height,
        );
        if let Some(protocol) = app.overview_image_protocol(&slot.url, slot.size) {
            frame.render_widget(Image::new(protocol), area);
        }
    }
}

/// The selected image, as large as the view allows, centred.
fn render_fullscreen(frame: &mut Frame, app: &mut App, inner: Rect) {
    let Some(media) = app.overview_selected_media() else {
        app.pr_overview.fullscreen = false;
        return;
    };
    // Row 0 names the image; the image gets the rest.
    let room = Size::new(inner.width, inner.height.saturating_sub(1));
    let Some(size) = app.overview_image_size(&media.url, room) else {
        app.pr_overview.fullscreen = false;
        return;
    };
    let area = Rect::new(
        inner.x + (room.width.saturating_sub(size.width)) / 2,
        inner.y + 1 + (room.height.saturating_sub(size.height)) / 2,
        size.width,
        size.height,
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            media.placeholder(),
            styles::dim_style(&app.theme),
        ))),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    if let Some(protocol) = app.overview_image_protocol(&media.url, size) {
        frame.render_widget(Image::new(protocol), area);
    }
}
