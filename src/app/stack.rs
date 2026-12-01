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
        if let EntryId::Pr(number) = id {
            return self.open_pr_stack_entry(*number);
        }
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

    /// `:clip stack`: one document with a section per entry that has
    /// comments, base first. The open entry uses the live session and diff;
    /// the others use their latest saved session.
    pub fn stack_export(&self) -> Result<String> {
        let view = self
            .stack
            .as_ref()
            .ok_or_else(|| TuicrError::InvalidInput("no stack open".into()))?;
        let root = self
            .local_repo_root
            .clone()
            .unwrap_or_else(|| self.vcs_info.root_path.clone());
        let entries = view.stack.entries();
        // Base first: the stack box order reversed keeps children after
        // their parent.
        let order: Vec<&crate::stack::StackEntry> = view
            .stack
            .rows(None)
            .iter()
            .rev()
            .filter_map(|r| r.entry)
            .map(|i| &entries[i])
            .collect();
        let label = |id: &Option<EntryId>| match id {
            Some(id) => entries
                .iter()
                .find(|e| &e.id == id)
                .map_or("?", |e| e.label.as_str()),
            None => "trunk",
        };
        let mut owned = Vec::new();
        for entry in order {
            let session = if entry.id == view.open {
                self.session.clone()
            } else {
                let saved = entry.id.session_anchor().and_then(|anchor| {
                    crate::persistence::load_latest_anchored_range_session(&root, anchor).ok()?
                });
                match saved {
                    Some(session) => session,
                    None => continue,
                }
            };
            let heading = match entry.id {
                // A PR heading names the number, the title and the head branch.
                EntryId::Pr(_) => format!("PR {}: {} ({})", entry.label, entry.title, entry.head),
                _ => {
                    let changes = crate::vcs::jj::run_jj_command(
                        &root,
                        [
                            "log",
                            "--no-graph",
                            "--reversed",
                            "-r",
                            &format!("{}..{}", entry.base, entry.head),
                            "-T",
                            "change_id.short() ++ \"\\n\"",
                        ],
                    )?;
                    let changes: Vec<&str> = changes.lines().collect();
                    format!(
                        "Bookmark {} (on {}, changes {})",
                        entry.label,
                        label(&entry.parent),
                        changes.join(", ")
                    )
                }
            };
            let source = crate::app::DiffSource::CommitRange(vec![entry.head.clone()]);
            owned.push((entry.id == view.open, heading, session, source));
        }
        let sections: Vec<crate::output::StackExportSection> = owned
            .iter()
            .map(
                |(open, heading, session, source)| crate::output::StackExportSection {
                    heading: heading.clone(),
                    session,
                    diff_source: if *open { &self.diff_source } else { source },
                    diff: if *open {
                        self.export_diff()
                    } else {
                        crate::output::ExportDiff::default()
                    },
                },
            )
            .collect();
        let open_label = entries
            .iter()
            .find(|e| e.id == view.open)
            .map_or("?", |e| e.label.as_str());
        let scope = match view.open {
            EntryId::Pr(_) => format!(
                "Reviewing the PR stack on {open_label} ({} PRs)",
                entries.len()
            ),
            _ => format!(
                "Reviewing the jj stack on {open_label} ({} bookmarks)",
                entries.len()
            ),
        };
        crate::output::generate_stack_export(&scope, &sections, &self.comment_types, &self.export)
    }

    /// Find the open PR's stack on a background thread. Its own job, so it
    /// never slows or fails the PR open (FORGES.md F7).
    pub(in crate::app) fn spawn_pr_stack_fetch(
        &mut self,
        repository: crate::forge::traits::ForgeRepository,
        number: u64,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.pr_stack_rx = Some(rx);
        std::thread::spawn(move || {
            let result =
                crate::stack::github::detect(&repository, number).map_err(|e| e.to_string());
            let _ = tx.send(PrStackFetched {
                repository,
                number,
                result,
            });
        });
    }

    /// Apply a finished PR stack detection, unless another PR opened since.
    pub fn poll_pr_stack_events(&mut self) {
        let Some(event) = self.pr_stack_rx.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.pr_stack_rx = None;
        let current = match &self.diff_source {
            super::DiffSource::PullRequest(pr) => {
                let fetched = crate::forge::traits::PrSessionKey {
                    repository: event.repository,
                    number: event.number,
                    head_sha: pr.key.head_sha.clone(),
                };
                crate::slug::same_pr_identity(&pr.key, &fetched)
            }
            _ => false,
        };
        if !current {
            return;
        }
        match event.result {
            Ok(Some((stack, open))) => self.stack = Some(StackView::new(stack, open)),
            Ok(None) => self.stack = None,
            Err(e) => self.set_warning(format!("Could not find the PR stack: {e}")),
        }
    }

    /// Whether a jj stack is open (its open entry is not a PR).
    pub fn has_jj_stack(&self) -> bool {
        self.stack
            .as_ref()
            .is_some_and(|view| !matches!(view.open, EntryId::Pr(_)))
    }

    /// `:e` in a jj stack review: find the stack again and open the open
    /// entry at its current head. The open entry and the cursor stay on the
    /// same entries by identity. An open entry that left the stack stays
    /// open, with a message.
    pub fn reload_jj_stack(&mut self) -> Result<()> {
        let Some(view) = &self.stack else {
            return Ok(());
        };
        let (open, cursor) = (view.open.clone(), view.cursor.clone());
        let bookmark = match &open {
            EntryId::Bookmark(name) => Some(name.clone()),
            _ => None,
        };
        let found = self.with_local_vcs(|app| {
            crate::stack::jj::detect(&app.vcs_info.root_path, bookmark.as_deref())
                .map_err(|e| TuicrError::VcsCommand(e.to_string()))
        });
        let found = match found {
            Ok(Some(found)) if found.stack.entries().iter().any(|e| e.id == open) => found,
            Ok(_) | Err(TuicrError::VcsCommand(_)) => {
                self.set_message("The open entry is not in the stack anymore");
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let mut view = StackView::new(found.stack, open.clone());
        if view.stack.entries().iter().any(|e| e.id == cursor) {
            view.cursor = cursor;
        }
        self.stack = Some(view);
        self.open_stack_entry(&open)
    }

    /// Open PR `number` of the stack, in the open PR's repository. The PR
    /// opens in the background; `apply_pr_commit_selector` opens it whole,
    /// and the stack detection that follows marks it open.
    fn open_pr_stack_entry(&mut self, number: u64) -> Result<()> {
        let super::DiffSource::PullRequest(pr) = &self.diff_source else {
            return Ok(());
        };
        if self.pr_open_state.is_some() {
            self.set_message("A pull request is already opening");
            return Ok(());
        }
        let repository = pr.key.repository.clone();
        self.spawn_pr_open(&repository, number);
        Ok(())
    }

    /// Whether the open PR is an entry of the open stack.
    pub(in crate::app) fn pr_is_stack_entry(&self) -> bool {
        let super::DiffSource::PullRequest(pr) = &self.diff_source else {
            return false;
        };
        let id = EntryId::Pr(pr.key.number);
        self.stack
            .as_ref()
            .is_some_and(|view| view.stack.entries().iter().any(|e| e.id == id))
    }
}

/// A finished background stack detection for PR `number`.
pub struct PrStackFetched {
    repository: crate::forge::traits::ForgeRepository,
    number: u64,
    result: std::result::Result<Option<(Stack, EntryId)>, String>,
}
