//! The jj stack source: bookmark segments read from one `jj log` call.

use std::collections::HashMap;

use serde::Deserialize;

use super::{EntryId, EntryState, Stack, StackEntry, StackError};

#[derive(Debug, thiserror::Error)]
pub enum JjStackError {
    #[error("could not read jj log output: {0}")]
    Parse(#[from] serde_json::Error),
    #[error(transparent)]
    Stack(#[from] StackError),
    #[error("the stack view cannot show a merge commit; review it by bookmark or by commit")]
    Merge,
    #[error("no stack: trunk() did not resolve; set revset-aliases.\"trunk()\" in your jj config")]
    TrunkNotFound,
}

/// One row of the `jj log` template, newest first.
#[derive(Debug, Deserialize)]
struct Row {
    commit: String,
    parents: Vec<String>,
    bookmarks: Vec<String>,
    conflicted: Vec<String>,
    base: bool,
    root: bool,
}

/// Build the stack from `jj log` rows. Each commit with a bookmark closes a
/// segment that starts at the nearest bookmarked ancestor, or at the base.
fn stack_from_rows(output: &str) -> Result<Option<Stack>, JjStackError> {
    let mut rows = output
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<Vec<Row>, _>>()?;
    // A conflicted bookmark sits on several commits: keep the newest.
    let mut seen = std::collections::HashSet::new();
    for row in &mut rows {
        row.bookmarks.retain(|b| seen.insert(b.clone()));
    }
    let Some(base) = rows.iter().find(|r| r.base) else {
        return Ok(None);
    };
    if base.root {
        return Err(JjStackError::TrunkNotFound);
    }
    if rows.iter().any(|r| !r.base && r.parents.len() > 1) {
        return Err(JjStackError::Merge);
    }
    let by_commit: HashMap<&str, &Row> = rows.iter().map(|r| (r.commit.as_str(), r)).collect();
    // The nearest ancestor with a bookmark, or the base.
    let below = |row: &Row| {
        let mut at = row;
        loop {
            match at.parents.first().and_then(|p| by_commit.get(p.as_str())) {
                Some(parent) if !parent.base && parent.bookmarks.is_empty() => at = parent,
                Some(parent) => return *parent,
                None => return base,
            }
        }
    };
    let id = |row: &Row| EntryId::Bookmark(row.bookmarks[0].clone());
    let entries: Vec<StackEntry> = rows
        .iter()
        .rev()
        .filter(|r| !r.base && !r.bookmarks.is_empty())
        .map(|r| {
            let parent = below(r);
            StackEntry {
                id: id(r),
                label: r.bookmarks.join(" "),
                parent: (!parent.base).then(|| id(parent)),
                base: parent.commit.clone(),
                head: r.commit.clone(),
                state: if r.bookmarks.iter().any(|b| r.conflicted.contains(b)) {
                    EntryState::Conflicted
                } else {
                    EntryState::Open
                },
                ci: None,
            }
        })
        .collect();
    if entries.is_empty() {
        return Ok(None);
    }
    Ok(Some(Stack::new(entries, "trunk()")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// One `jj log` row. Rows come newest first, like jj prints them.
    fn row(commit: &str, parent: &str, bookmarks: &[&str]) -> Value {
        json!({
            "commit": commit, "change": format!("ch-{commit}"), "parents": [parent],
            "bookmarks": bookmarks, "conflicted": [], "wc": false, "empty": false,
            "base": false, "root": false,
        })
    }

    fn base(commit: &str) -> Value {
        let mut r = row(commit, "older", &["main"]);
        r["base"] = json!(true);
        r
    }

    fn read(rows: &[Value]) -> Result<Option<Stack>, JjStackError> {
        let out: String = rows.iter().map(|r| format!("{r}\n")).collect();
        stack_from_rows(&out)
    }

    /// Each entry as `label <- parent: base..head`.
    fn summary(stack: &Stack) -> Vec<String> {
        let label = |id: &Option<super::super::EntryId>| match id {
            Some(id) => stack
                .entries()
                .iter()
                .find(|e| &e.id == id)
                .unwrap()
                .label
                .clone(),
            None => "trunk".to_string(),
        };
        stack
            .entries()
            .iter()
            .map(|e| {
                format!(
                    "{} <- {}: {}..{}",
                    e.label,
                    label(&e.parent),
                    e.base,
                    e.head
                )
            })
            .collect()
    }

    #[test]
    fn each_bookmark_closes_a_segment_that_starts_at_the_bookmark_below() {
        let stack = read(&[
            row("c3", "c2", &["b"]),
            row("c2", "c1", &[]),
            row("c1", "m", &["a"]),
            base("m"),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(summary(&stack), ["a <- trunk: m..c1", "b <- a: c1..c3"]);
    }

    #[test]
    fn a_fork_gives_a_bookmark_two_children() {
        let stack = read(&[
            row("c3", "c1", &["c"]),
            row("c2", "c1", &["b"]),
            row("c1", "m", &["a"]),
            base("m"),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(
            summary(&stack),
            ["a <- trunk: m..c1", "b <- a: c1..c2", "c <- a: c1..c3"]
        );
    }

    #[test]
    fn two_bookmarks_on_one_commit_make_one_entry_that_names_both() {
        let stack = read(&[row("c1", "m", &["a", "a2"]), base("m")])
            .unwrap()
            .unwrap();
        assert_eq!(summary(&stack), ["a a2 <- trunk: m..c1"]);
    }

    #[test]
    fn a_merge_in_the_stack_is_an_error() {
        let mut merge = row("c3", "c1", &["b"]);
        merge["parents"] = json!(["c1", "c2"]);
        let rows = [
            merge,
            row("c2", "m", &[]),
            row("c1", "m", &["a"]),
            base("m"),
        ];
        assert!(matches!(read(&rows), Err(JjStackError::Merge)));
    }

    /// jj falls back to `root()` when `trunk()` does not resolve.
    #[test]
    fn a_base_on_the_root_commit_means_trunk_was_not_found() {
        let mut root = base("zzzz");
        root["root"] = json!(true);
        let rows = [row("c1", "zzzz", &["a"]), root];
        assert!(matches!(read(&rows), Err(JjStackError::TrunkNotFound)));
    }

    /// A conflicted bookmark sits on every commit it points at. It becomes
    /// one entry, on the newest of those commits.
    #[test]
    fn a_conflicted_bookmark_is_one_entry_marked_conflicted() {
        let conflicted = |commit| {
            let mut r = row(commit, "c1", &["b"]);
            r["conflicted"] = json!(["b"]);
            r
        };
        let stack = read(&[
            conflicted("c3"),
            conflicted("c2"),
            row("c1", "m", &["a"]),
            base("m"),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(summary(&stack), ["a <- trunk: m..c1", "b <- a: c1..c3"]);
        assert_eq!(stack.entries()[1].state, EntryState::Conflicted);
    }
}
