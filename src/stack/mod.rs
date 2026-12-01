//! Stack review: a tree of stack entries from one stack source (jj bookmarks or
//! forge pull requests). Terms follow `CONTEXT.md`.

pub mod github;
pub mod jj;

/// The identity of a stack entry. It is never a commit ID, so an entry keeps
/// its identity (and its session) across a rebase or a force-push.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EntryId {
    /// A forge pull request, by number.
    Pr(u64),
    /// A jj bookmark segment, by bookmark name.
    Bookmark(String),
    /// Work above the top bookmark, by the change ID of its top commit.
    NoBookmark(String),
}

impl EntryId {
    /// What a local entry's session is anchored on: the bookmark name, or
    /// the change ID. PR entries use PR sessions instead.
    pub fn session_anchor(&self) -> Option<&str> {
        match self {
            EntryId::Pr(_) => None,
            EntryId::Bookmark(name) => Some(name),
            EntryId::NoBookmark(change) => Some(change),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryState {
    Open,
    /// A jj bookmark that points at more than one commit.
    Conflicted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiStatus {
    Passed,
    Failed,
    Running,
}

/// One node of a stack. `base` and `head` are commit IDs (jj) or SHAs (PR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackEntry {
    pub id: EntryId,
    pub label: String,
    /// The PR title, or the first line of the bookmark's commit description.
    pub title: String,
    /// `None` for a root entry, which sits on trunk.
    pub parent: Option<EntryId>,
    pub base: String,
    pub head: String,
    pub state: EntryState,
    pub ci: Option<CiStatus>,
    /// How many files the entry changes, once the source counted them.
    pub files: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StackError {
    #[error("a stack needs a root entry")]
    NoRoot,
    #[error("parent {0:?} is not in the stack")]
    UnknownParent(EntryId),
    #[error("{0:?} is not reachable from a root")]
    Unreachable(EntryId),
}

/// A tree of stack entries. Children keep the order the source gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    entries: Vec<StackEntry>,
    children: Vec<Vec<usize>>,
    roots: Vec<usize>,
    trunk: String,
}

impl Stack {
    pub fn new(entries: Vec<StackEntry>, trunk: impl Into<String>) -> Result<Self, StackError> {
        let index = |id: &EntryId| entries.iter().position(|e| &e.id == id);
        let mut roots = Vec::new();
        let mut children = vec![Vec::new(); entries.len()];
        for (i, e) in entries.iter().enumerate() {
            match &e.parent {
                None => roots.push(i),
                Some(p) => {
                    children[index(p).ok_or_else(|| StackError::UnknownParent(p.clone()))?].push(i)
                }
            }
        }
        if roots.is_empty() {
            return Err(StackError::NoRoot);
        }
        let mut seen = vec![false; entries.len()];
        let mut todo = roots.clone();
        while let Some(i) = todo.pop() {
            seen[i] = true;
            todo.extend(&children[i]);
        }
        if let Some(i) = seen.iter().position(|s| !s) {
            return Err(StackError::Unreachable(entries[i].id.clone()));
        }
        Ok(Self {
            entries,
            children,
            roots,
            trunk: trunk.into(),
        })
    }

    pub fn entries(&self) -> &[StackEntry] {
        &self.entries
    }

    /// For filling in fields a source learns later, such as file counts.
    pub fn entries_mut(&mut self) -> &mut [StackEntry] {
        &mut self.entries
    }

    /// The rows of the stack box, drawn like `jj log`: the top of the stack
    /// first and a trunk row last. The first child continues its parent's
    /// lane, and each other child gets a side lane closed by `├─╯`.
    pub fn rows(&self, open: Option<&EntryId>) -> Vec<StackRow> {
        let mut rows = Vec::new();
        self.walk_lanes(&self.roots, "", open, &mut rows);
        rows.push(StackRow {
            graph: format!("◆ {}", self.trunk),
            entry: None,
        });
        rows
    }

    /// Draw `kids` above their parent: the first in `lane`, the others in
    /// side lanes. Roots are the children of the trunk row.
    fn walk_lanes(
        &self,
        kids: &[usize],
        lane: &str,
        open: Option<&EntryId>,
        rows: &mut Vec<StackRow>,
    ) {
        let Some((&first, sides)) = kids.split_first() else {
            return;
        };
        self.walk(first, lane, open, rows);
        for &side in sides {
            self.walk(side, &format!("{lane}│ "), open, rows);
            rows.push(StackRow {
                graph: format!("{lane}├─╯"),
                entry: None,
            });
        }
    }

    fn walk(&self, i: usize, lane: &str, open: Option<&EntryId>, rows: &mut Vec<StackRow>) {
        self.walk_lanes(&self.children[i], lane, open, rows);
        let glyph = if open == Some(&self.entries[i].id) {
            '◉'
        } else {
            '○'
        };
        rows.push(StackRow {
            graph: format!("{lane}{glyph}"),
            entry: Some(i),
        });
    }
}

/// One row of the stack box. `entry` indexes `Stack::entries`, and is `None`
/// for connector and trunk rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackRow {
    pub graph: String,
    pub entry: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn entry(name: &str, parent: Option<&str>) -> StackEntry {
        StackEntry {
            id: EntryId::Bookmark(name.to_string()),
            label: name.to_string(),
            title: String::new(),
            parent: parent.map(|p| EntryId::Bookmark(p.to_string())),
            base: String::new(),
            head: String::new(),
            state: EntryState::Open,
            ci: None,
            files: None,
        }
    }

    #[test]
    fn a_stack_needs_a_root_and_known_parents() {
        assert!(Stack::new(vec![entry("a", None), entry("b", Some("a"))], "main").is_ok());
        assert_eq!(Stack::new(vec![], "main"), Err(StackError::NoRoot));
        assert_eq!(
            Stack::new(vec![entry("a", None), entry("b", Some("x"))], "main"),
            Err(StackError::UnknownParent(EntryId::Bookmark("x".into())))
        );
        // b and c point at each other, so neither is reachable from a.
        assert_eq!(
            Stack::new(
                vec![
                    entry("a", None),
                    entry("b", Some("c")),
                    entry("c", Some("b"))
                ],
                "main"
            ),
            Err(StackError::Unreachable(EntryId::Bookmark("b".into())))
        );
    }

    /// The spec's example: #102 and #101 each have a second child.
    #[test]
    fn rows_draw_the_tree_like_jj_log() {
        let pr = |n: u64, parent: Option<u64>| StackEntry {
            id: EntryId::Pr(n),
            label: format!("#{n}"),
            parent: parent.map(EntryId::Pr),
            ..entry("", None)
        };
        let stack = Stack::new(
            vec![
                pr(101, None),
                pr(102, Some(101)),
                pr(103, Some(102)),
                pr(104, Some(103)),
                pr(105, Some(102)),
                pr(106, Some(101)),
            ],
            "main",
        )
        .unwrap();
        let drawn: Vec<String> = stack
            .rows(Some(&EntryId::Pr(102)))
            .iter()
            .map(|r| match r.entry {
                Some(i) => format!("{} {}", r.graph, stack.entries()[i].label),
                None => r.graph.clone(),
            })
            .collect();
        assert_eq!(
            drawn,
            [
                "○ #104",
                "○ #103",
                "│ ○ #105",
                "├─╯",
                "◉ #102",
                "│ ○ #106",
                "├─╯",
                "○ #101",
                "◆ main",
            ]
        );
    }

    /// Two bookmarks that both start on trunk are side by side, like jj log.
    #[test]
    fn several_roots_share_the_trunk_row() {
        let stack = Stack::new(vec![entry("a", None), entry("b", None)], "main").unwrap();
        let graphs: Vec<String> = stack.rows(None).into_iter().map(|r| r.graph).collect();
        assert_eq!(graphs, ["○", "│ ○", "├─╯", "◆ main"]);
    }
}
