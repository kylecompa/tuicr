//! The open stack: which entry is open and whether the stack box shows.

use super::App;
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
}
