//! Full-screen PR overview (`InputMode::PrOverview`, `<leader>o`,
//! `:overview`): the PR info panel (title, description, status, reviewers,
//! CI checks) followed by the PR conversation comments, in one scrollable
//! view with selectable media.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

use crate::app::App;
use crate::model::CommentType;
use crate::ui::comment_panel::{self, CommentTypePresentation};
use crate::ui::markdown::RenderedBody;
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

    let width = (inner.width as usize).saturating_sub(INDICATOR_WIDTH);
    let content = overview_content(app, width);
    let height = inner.height as usize;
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
}
