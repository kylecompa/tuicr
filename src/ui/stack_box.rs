//! The stack box: the open stack drawn like `jj log`, under the files box.

use ratatui::{
    Frame,
    layout::Rect,
    text::Line,
    widgets::{Block, Borders, Paragraph},
};
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::stack::{CiStatus, EntryId, EntryState, StackRow};
use crate::ui::{styles, text_utils::prefix_within_width};

/// The box shows at most this many rows and scrolls the rest.
const MAX_ROWS: usize = 12;

/// The box height, borders included, or 0 when it is hidden.
pub(super) fn stack_box_height(app: &App) -> u16 {
    match &app.stack {
        Some(view) if app.stack_box_visible() => {
            let rows = view.stack.rows(Some(&view.open)).len().min(MAX_ROWS);
            rows as u16 + 2
        }
        _ => 0,
    }
}

/// The width the box needs for its title and its widest row, borders
/// included, or 0 when it is hidden.
pub(super) fn stack_box_desired_width(app: &App) -> u16 {
    let Some(view) = app.stack.as_ref().filter(|_| app.stack_box_visible()) else {
        return 0;
    };
    let rows = view.stack.rows(Some(&view.open));
    let entries = rows.iter().filter(|r| r.entry.is_some()).count();
    let title = format!(" Stack · {entries} of {entries} ").width();
    let widest = rows
        .iter()
        .map(|row| row_text(view, row, 0, &|id| app.stack_entry_progress(id)).width())
        .max()
        .unwrap_or(0);
    u16::try_from(title.max(widest) + 2).unwrap_or(u16::MAX)
}

pub(super) fn render_stack_box(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focused_panel == crate::app::FocusedPanel::Stack;
    let progress: std::collections::HashMap<EntryId, (usize, usize)> = app
        .stack
        .iter()
        .flat_map(|view| view.stack.entries())
        .filter_map(|e| Some((e.id.clone(), app.stack_entry_progress(&e.id)?)))
        .collect();
    let theme = &app.theme;
    let Some(view) = app.stack.as_mut() else {
        return;
    };
    let rows = view.stack.rows(Some(&view.open));
    let entry_rows: Vec<&StackRow> = rows.iter().filter(|r| r.entry.is_some()).collect();
    let position = entry_rows
        .iter()
        .position(|r| {
            r.entry
                .is_some_and(|i| view.stack.entries()[i].id == view.open)
        })
        .map_or(0, |p| p + 1);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" Stack · {position} of {} ", entry_rows.len()))
        .style(styles::panel_style(theme))
        .border_style(styles::border_style(theme, focused));
    let inner = block.inner(area);

    // Keep the open entry's row in view.
    let height = usize::from(inner.height);
    let open_row = rows
        .iter()
        .position(|r| {
            r.entry
                .is_some_and(|i| view.stack.entries()[i].id == view.open)
        })
        .unwrap_or(0);
    if open_row < view.scroll {
        view.scroll = open_row;
    } else if height > 0 && open_row >= view.scroll + height {
        view.scroll = open_row + 1 - height;
    }

    let width = usize::from(inner.width);
    let lines: Vec<Line> = rows
        .iter()
        .skip(view.scroll)
        .take(height)
        .map(|row| {
            let line = Line::raw(row_text(view, row, width, &|id| progress.get(id).copied()));
            let under_cursor = row
                .entry
                .is_some_and(|i| view.stack.entries()[i].id == view.cursor);
            if focused && under_cursor {
                line.style(styles::selected_style(theme))
            } else {
                line
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// `graph label`, then the progress (`reviewed/total`, comments as `Nc`) and
/// the CI mark at the right edge. A label that does not fit ends in `…`.
fn row_text(
    view: &crate::app::StackView,
    row: &StackRow,
    width: usize,
    progress: &dyn Fn(&EntryId) -> Option<(usize, usize)>,
) -> String {
    let Some(i) = row.entry else {
        return row.graph.clone();
    };
    let entry = &view.stack.entries()[i];
    let mut label = entry.label.clone();
    if entry.state == EntryState::Conflicted {
        label.push_str("??");
    }
    let ci = match entry.ci {
        Some(CiStatus::Passed) => " ✓",
        Some(CiStatus::Failed) => " ✗",
        Some(CiStatus::Running) => " ◌",
        None => "",
    };
    let mut right = String::new();
    if let Some((reviewed, comments)) = progress(&entry.id) {
        right.push_str(&format!(" {reviewed}"));
        if let Some(total) = entry.files {
            right.push_str(&format!("/{total}"));
        }
        if comments > 0 {
            right.push_str(&format!(" {comments}c"));
        }
    }
    right.push_str(ci);
    let ci = right;
    let room = width.saturating_sub(row.graph.width() + 1 + ci.width());
    if label.width() > room {
        label = format!("{}…", prefix_within_width(&label, room.saturating_sub(1)));
    }
    let pad = room.saturating_sub(label.width());
    format!("{} {label}{}{ci}", row.graph, " ".repeat(pad))
}

/// The `S` / `:stack` popup: one row per entry in stack box order, with its
/// title.
pub fn render_stack_picker(frame: &mut Frame, app: &App) {
    let Some(view) = app.stack.as_ref() else {
        return;
    };
    let theme = &app.theme;
    let area = crate::ui::app_layout::centered_rect(70, 50, app.diff_area.unwrap_or(frame.area()));
    frame.render_widget(ratatui::widgets::Clear, area);
    let rows = view.stack.rows(Some(&view.open));
    let entries: Vec<&crate::stack::StackEntry> = rows
        .iter()
        .filter_map(|r| r.entry)
        .map(|i| &view.stack.entries()[i])
        .collect();
    let label_width = entries.iter().map(|e| e.label.width()).max().unwrap_or(0);
    let lines: Vec<Line> = entries
        .iter()
        .map(|e| {
            let glyph = if e.id == view.open { '◉' } else { '○' };
            let pad = " ".repeat(label_width - e.label.width());
            let line = Line::raw(format!("{glyph} {}{pad}  {}", e.label, e.title));
            if e.id == view.cursor {
                line.style(styles::selected_style(theme))
            } else {
                line
            }
        })
        .collect();
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Stack entries ")
        .style(styles::popup_style(theme))
        .border_style(styles::border_style(theme, true));
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::StackView;
    use crate::stack::{Stack, StackEntry};

    fn view(label: &str, ci: Option<CiStatus>) -> StackView {
        let entry = StackEntry {
            id: EntryId::Pr(1),
            label: label.to_string(),
            title: String::new(),
            parent: None,
            base: String::new(),
            head: String::new(),
            state: EntryState::Open,
            ci,
            files: None,
        };
        StackView::new(Stack::new(vec![entry], "main").unwrap(), EntryId::Pr(1))
    }

    fn first_row(view: &StackView, width: usize) -> String {
        let rows = view.stack.rows(Some(&view.open));
        row_text(view, &rows[0], width, &|_| None)
    }

    #[test]
    fn the_ci_mark_sits_at_the_right_edge() {
        assert_eq!(
            first_row(&view("#1", Some(CiStatus::Passed)), 10),
            "◉ #1     ✓"
        );
    }

    #[test]
    fn a_label_that_does_not_fit_ends_in_an_ellipsis() {
        assert_eq!(
            first_row(&view("dev/parser-split", Some(CiStatus::Failed)), 12),
            "◉ dev/par… ✗"
        );
    }
}
