//! Stack review: a tree of stack entries from one stack source (jj bookmarks or
//! forge pull requests). Terms follow `CONTEXT.md`.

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
    /// `None` for the root entry, which sits on trunk.
    pub parent: Option<EntryId>,
    pub base: String,
    pub head: String,
    pub state: EntryState,
    pub ci: Option<CiStatus>,
}
