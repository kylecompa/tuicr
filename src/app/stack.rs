//! The open stack: which entry is open and whether the stack box shows.

use super::{App, CommitSelectionStart, InputMode};
use crate::error::{Result, TuicrError};
use crate::stack::{EntryId, Stack};
use crate::vcs::traits::VcsType;

/// A stack and the entry the review shows. `cursor` is the stack box's
/// selected entry and `scroll` its first visible row.
#[derive(Debug)]
pub struct StackView {
    pub stack: Stack,
    pub open: EntryId,
    pub cursor: EntryId,
    pub scroll: usize,
    /// Reviewed files and comments of each entry's saved session.
    pub progress: std::collections::HashMap<EntryId, (usize, usize)>,
}

impl StackView {
    pub fn new(stack: Stack, open: EntryId) -> Self {
        Self {
            stack,
            cursor: open.clone(),
            open,
            scroll: 0,
            progress: Default::default(),
        }
    }

    /// Entry IDs in stack box order, top first.
    fn order(&self) -> Vec<&EntryId> {
        self.stack
            .rows(None)
            .iter()
            .filter_map(|r| r.entry)
            .map(|i| &self.stack.entries()[i].id)
            .collect()
    }

    /// The entry `step` rows below `from` (negative: above), if any.
    fn step(&self, from: &EntryId, step: isize) -> Option<EntryId> {
        let order = self.order();
        let at = order.iter().position(|id| *id == from)?;
        let to = at.checked_add_signed(step)?;
        order.get(to).map(|id| (*id).clone())
    }
}

impl App {
    /// Reviewed files and comments for `entry`: live for the open entry,
    /// else from its saved session.
    pub fn stack_entry_progress(&self, entry: &EntryId) -> Option<(usize, usize)> {
        let view = self.stack.as_ref()?;
        if *entry == view.open {
            return Some((self.session.reviewed_count(), self.session.comment_count()));
        }
        view.progress.get(entry).copied()
    }

    /// Re-read every entry's saved session for the stack box's progress.
    pub fn refresh_stack_progress(&mut self) {
        let root = self
            .local_repo_root
            .clone()
            .unwrap_or_else(|| self.vcs_info.root_path.clone());
        let Some(view) = self.stack.as_mut() else {
            return;
        };
        view.progress = view
            .stack
            .entries()
            .iter()
            .filter_map(|e| {
                let anchor = e.id.session_anchor()?;
                let session = crate::persistence::load_latest_anchored_range_session(&root, anchor)
                    .ok()??;
                Some((
                    e.id.clone(),
                    (session.reviewed_count(), session.comment_count()),
                ))
            })
            .collect();
    }

    pub fn toggle_stack_box(&mut self) {
        self.show_stack = !self.show_stack;
        if !self.show_stack && self.focused_panel == super::FocusedPanel::Stack {
            self.focused_panel = super::FocusedPanel::Diff;
        }
    }

    /// Move the stack box cursor `step` entries down (negative: up).
    pub fn move_stack_cursor(&mut self, step: isize) {
        if let Some(view) = self.stack.as_mut()
            && let Some(id) = view.step(&view.cursor, step)
        {
            view.cursor = id;
        }
    }

    /// `Enter` in the stack box: open the entry under the cursor.
    pub fn open_stack_cursor(&mut self) -> Result<()> {
        match self.stack.as_ref().map(|view| view.cursor.clone()) {
            Some(id) => self.open_stack_entry(&id),
            None => Ok(()),
        }
    }

    /// The box shows for a stack of two or more entries.
    pub(crate) fn stack_box_visible(&self) -> bool {
        self.show_stack
            && self
                .stack
                .as_ref()
                .is_some_and(|view| view.stack.entries().len() >= 2)
    }

    /// Open stack entry `id` as one cumulative diff. Like any local switch,
    /// this saves the current review once the new diff has loaded.
    pub fn open_stack_entry(&mut self, id: &EntryId) -> Result<()> {
        let Some(entry) = self
            .stack
            .as_ref()
            .and_then(|view| view.stack.entries().iter().find(|e| &e.id == id))
        else {
            return Ok(());
        };
        let range = format!("{}..{}", entry.base, entry.head);
        let anchor = id.session_anchor().map(str::to_string);
        let opened = self.with_local_vcs(|app| {
            let ids = app.vcs.resolve_revision_range(&range)?.commit_ids.to_vec();
            let commits = app.vcs.get_commits_info(&ids)?;
            app.load_commit_range_selection(
                ids,
                commits,
                CommitSelectionStart::StackEntry,
                anchor.as_deref(),
            )
        })?;
        if opened && let Some(view) = self.stack.as_mut() {
            view.open = id.clone();
            view.cursor = id.clone();
        }
        self.refresh_stack_progress();
        Ok(())
    }

    /// `<leader>]` opens the entry one row down, toward the base, and
    /// `<leader>[` the entry one row up.
    pub fn open_adjacent_stack_entry(&mut self, down: bool) -> Result<()> {
        let next = self
            .stack
            .as_ref()
            .and_then(|view| view.step(&view.open, if down { 1 } else { -1 }));
        match next {
            Some(id) => self.open_stack_entry(&id),
            None => Ok(()),
        }
    }

    /// `S` / `:stack`: pick an entry from a popup that lists titles.
    pub fn open_stack_picker(&mut self) {
        match self.stack.as_mut() {
            Some(view) => {
                view.cursor = view.open.clone();
                self.input_mode = InputMode::StackPicker;
            }
            None => self.set_message("No stack open: use tuicr --stack or :stack <bookmark>"),
        }
    }

    /// `:stack <bookmark>`: find the jj stack that holds `bookmark` and open
    /// that bookmark's entry.
    pub fn open_bookmark_stack(&mut self, bookmark: &str) -> Result<()> {
        let found = self.with_local_vcs(|app| {
            if app.vcs_info.vcs_type != VcsType::Jujutsu {
                return Err(TuicrError::UnsupportedOperation(
                    "stacks need a jj repository".into(),
                ));
            }
            crate::stack::jj::detect(&app.vcs_info.root_path, Some(bookmark))
                .map_err(|e| TuicrError::VcsCommand(e.to_string()))
        })?;
        let Some(found) = found else {
            self.set_message(format!("No stack holds bookmark {bookmark}"));
            return Ok(());
        };
        let start = found.start.clone();
        let previous = self
            .stack
            .replace(StackView::new(found.stack, start.clone()));
        let opened = self.open_stack_entry(&start);
        if opened.is_err() {
            self.stack = previous;
        }
        opened
    }
}
