//! The open stack: which entry is open and whether the stack box shows.

use super::{App, CommitSelectionStart};
use crate::error::Result;
use crate::stack::{EntryId, Stack};

/// A stack and the entry the review shows. `scroll` is the stack box's
/// first visible row.
#[derive(Debug)]
pub struct StackView {
    pub stack: Stack,
    pub open: EntryId,
    pub scroll: usize,
}

impl App {
    pub fn toggle_stack_box(&mut self) {
        self.show_stack = !self.show_stack;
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
        let opened = self.with_local_vcs(|app| {
            let ids = app.vcs.resolve_revision_range(&range)?.commit_ids.to_vec();
            let commits = app.vcs.get_commits_info(&ids)?;
            app.load_commit_range_selection(ids, commits, CommitSelectionStart::StackEntry)
        })?;
        if opened && let Some(view) = self.stack.as_mut() {
            view.open = id.clone();
        }
        Ok(())
    }

    /// `<leader>]` opens the entry one row down, toward the base, and
    /// `<leader>[` the entry one row up.
    pub fn open_adjacent_stack_entry(&mut self, down: bool) -> Result<()> {
        let Some(view) = &self.stack else {
            return Ok(());
        };
        let order: Vec<&EntryId> = view
            .stack
            .rows(None)
            .iter()
            .filter_map(|r| r.entry)
            .map(|i| &view.stack.entries()[i].id)
            .collect();
        let Some(at) = order.iter().position(|id| **id == view.open) else {
            return Ok(());
        };
        let next = if down {
            at.checked_add(1)
        } else {
            at.checked_sub(1)
        };
        match next.and_then(|i| order.get(i)) {
            Some(id) => {
                let id = (*id).clone();
                self.open_stack_entry(&id)
            }
            None => Ok(()),
        }
    }
}
