//! The jj stack source: bookmark segments read from one `jj log` call.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use super::{EntryId, EntryState, Stack, StackEntry, StackError};

#[derive(Debug, thiserror::Error)]
pub enum JjStackError {
    #[error("could not read jj log output: {0}")]
    Parse(#[from] serde_json::Error),
    #[error(transparent)]
    Stack(#[from] StackError),
    #[error("{0}")]
    Jj(String),
    #[error("bookmark {0} is not in the stack")]
    NoBookmark(String),
    #[error("the stack view cannot show a merge commit; review it by bookmark or by commit")]
    Merge,
    #[error("no stack: trunk() did not resolve; set revset-aliases.\"trunk()\" in your jj config")]
    TrunkNotFound,
}

/// The base (the last commit `@` shares with trunk) and every descendant of
/// the first commit above it on `@`'s line.
/// `{at}` is `@` or the named bookmark.
const REVSET: &str = "fork_point(trunk() | {at}) | roots(fork_point(trunk() | {at})..{at})::";

/// One JSON object per commit (`json()` needs jj 0.31 or later; nothing here
/// needs the 0.43 `forks()`). `local_bookmarks`, not `remote_bookmarks`,
/// because colocated repos also list `name@git` refs.
const TEMPLATE: &str = concat!(
    r#""{\"commit\":" ++ json(commit_id)"#,
    r#" ++ ",\"change\":" ++ json(change_id)"#,
    r#" ++ ",\"title\":" ++ json(description.first_line())"#,
    r#" ++ ",\"parents\":" ++ json(parents.map(|p| p.commit_id()))"#,
    r#" ++ ",\"bookmarks\":" ++ json(local_bookmarks.map(|b| b.name()))"#,
    r#" ++ ",\"conflicted\":" ++ json(local_bookmarks.filter(|b| b.conflict()).map(|b| b.name()))"#,
    r#" ++ ",\"wc\":" ++ json(current_working_copy)"#,
    r#" ++ ",\"empty\":" ++ json(empty)"#,
    r#" ++ ",\"base\":" ++ json(self.contained_in("fork_point(trunk() | {at})"))"#,
    r#" ++ ",\"root\":" ++ json(root)"#,
    r#" ++ "}\n""#,
);

/// A jj stack and the entry to open first.
#[derive(Debug)]
pub struct JjStack {
    pub stack: Stack,
    pub start: EntryId,
}

/// Find the bookmark stack around `@`, or around `bookmark`, in the jj repo
/// at `repo_root`. This runs `jj`, so call it off the UI thread.
pub fn detect(repo_root: &Path, bookmark: Option<&str>) -> Result<Option<JjStack>, JjStackError> {
    let at = match bookmark {
        Some(name) => format!(
            "bookmarks(exact:\"{}\")",
            name.replace('\\', "\\\\").replace('"', "\\\"")
        ),
        None => "@".to_string(),
    };
    let output = crate::vcs::jj::run_jj_command(
        repo_root,
        [
            "log",
            "--no-graph",
            "-r",
            &REVSET.replace("{at}", &at),
            "-T",
            // The revset sits inside a template string literal.
            &TEMPLATE.replace("{at}", &at.replace('\\', "\\\\").replace('"', "\\\"")),
        ],
    )
    .map_err(|e| JjStackError::Jj(e.to_string()))?;
    let mut found = stack_from_rows(&output, bookmark)?;
    for entry in found.iter_mut().flat_map(|f| f.stack.entries_mut()) {
        let names = crate::vcs::jj::run_jj_command(
            repo_root,
            [
                "diff",
                "--name-only",
                "--from",
                &entry.base,
                "--to",
                &entry.head,
            ],
        )
        .map_err(|e| JjStackError::Jj(e.to_string()))?;
        entry.files = Some(names.lines().count());
    }
    Ok(found)
}

/// One row of the `jj log` template, newest first.
#[derive(Debug, Deserialize)]
struct Row {
    commit: String,
    change: String,
    title: String,
    parents: Vec<String>,
    bookmarks: Vec<String>,
    conflicted: Vec<String>,
    wc: bool,
    empty: bool,
    base: bool,
    root: bool,
}

/// The commits of the segment that `top` closes, newest first, and the commit
/// below them: the nearest bookmarked ancestor, or the base.
fn segment<'r>(
    by_commit: &HashMap<&str, &'r Row>,
    base: &'r Row,
    top: &'r Row,
) -> (Vec<&'r Row>, &'r Row) {
    let mut commits = vec![top];
    loop {
        let last = commits[commits.len() - 1];
        match last.parents.first().and_then(|p| by_commit.get(p.as_str())) {
            Some(&p) if !p.base && p.bookmarks.is_empty() => commits.push(p),
            Some(&p) => return (commits, p),
            None => return (commits, base),
        }
    }
}

/// Build the stack from `jj log` rows. Each commit with a bookmark closes a
/// segment that starts at the nearest bookmarked ancestor, or at the base.
fn stack_from_rows(output: &str, bookmark: Option<&str>) -> Result<Option<JjStack>, JjStackError> {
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
    let id = |row: &Row| EntryId::Bookmark(row.bookmarks[0].clone());
    let entry = |top: &Row, id: EntryId, label: String| {
        let (_, below) = segment(&by_commit, base, top);
        StackEntry {
            id,
            label,
            title: top.title.clone(),
            parent: (!below.base).then(|| EntryId::Bookmark(below.bookmarks[0].clone())),
            base: below.commit.clone(),
            head: top.commit.clone(),
            state: if top.bookmarks.iter().any(|b| top.conflicted.contains(b)) {
                EntryState::Conflicted
            } else {
                EntryState::Open
            },
            ci: None,
            files: None,
        }
    };
    let bookmarked: Vec<&Row> = rows
        .iter()
        .rev()
        .filter(|r| !r.base && !r.bookmarks.is_empty())
        .collect();
    let mut entries: Vec<StackEntry> = bookmarked
        .iter()
        .map(|r| entry(r, id(r), r.bookmarks.join(" ")))
        .collect();
    // The working copy opens first: its bookmark segment, the (no bookmark)
    // entry above the top bookmark, or the bookmark under an empty working copy.
    let wc = rows.iter().find(|r| r.wc && !r.base);
    let wc_owner = wc.and_then(|wc| {
        bookmarked.iter().copied().find(|r| {
            let (commits, _) = segment(&by_commit, base, r);
            commits.iter().any(|c| std::ptr::eq(*c, wc))
        })
    });
    let mut start = wc_owner.map(id);
    if let Some(wc) = wc
        && wc_owner.is_none()
    {
        let (commits, below) = segment(&by_commit, base, wc);
        if wc.empty && commits.len() == 1 {
            start = (!below.base).then(|| id(below));
        } else {
            let no_bookmark = EntryId::NoBookmark(wc.change.clone());
            entries.push(entry(wc, no_bookmark.clone(), "(no bookmark)".to_string()));
            start = Some(no_bookmark);
        }
    }
    if let Some(name) = bookmark {
        let named = bookmarked
            .iter()
            .find(|r| r.bookmarks.iter().any(|b| b == name));
        start = Some(id(
            named.ok_or_else(|| JjStackError::NoBookmark(name.to_string()))?
        ));
    }
    let Some(last) = entries.last() else {
        return Ok(None);
    };
    let start = start.unwrap_or_else(|| last.id.clone());
    Ok(Some(JjStack {
        stack: Stack::new(entries, "trunk()")?,
        start,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// One `jj log` row. Rows come newest first, like jj prints them.
    fn row(commit: &str, parent: &str, bookmarks: &[&str]) -> Value {
        json!({
            "commit": commit, "change": format!("ch-{commit}"), "parents": [parent],
            "title": format!("{commit} title"),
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
        Ok(read_at(rows, None)?.map(|found| found.stack))
    }

    fn read_at(rows: &[Value], bookmark: Option<&str>) -> Result<Option<JjStack>, JjStackError> {
        let out: String = rows.iter().map(|r| format!("{r}\n")).collect();
        stack_from_rows(&out, bookmark)
    }

    fn start(rows: &[Value], bookmark: Option<&str>) -> EntryId {
        read_at(rows, bookmark).unwrap().unwrap().start
    }

    #[test]
    fn the_entry_that_holds_the_working_copy_opens_first() {
        let bm = |name: &str| EntryId::Bookmark(name.into());
        let inside = [
            row("c2", "c1", &["b"]),
            wc(row("c1", "m", &[]), false),
            base("m"),
        ];
        assert_eq!(start(&inside, None), bm("b"));
        let above = [
            wc(row("c2", "c1", &[]), true),
            row("c1", "m", &["a"]),
            base("m"),
        ];
        assert_eq!(start(&above, None), bm("a"));
        let named = [
            row("c2", "c1", &["b", "b2"]),
            row("c1", "m", &["a"]),
            base("m"),
        ];
        assert_eq!(start(&named, Some("b2")), bm("b"));
        assert_eq!(start(&named, Some("a")), bm("a"));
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
        assert_eq!(stack.entries()[1].title, "c3 title");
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

    fn wc(mut r: Value, empty: bool) -> Value {
        r["wc"] = json!(true);
        r["empty"] = json!(empty);
        r
    }

    #[test]
    fn work_above_the_top_bookmark_is_a_no_bookmark_entry() {
        let rows = [
            wc(row("c3", "c2", &[]), true),
            row("c2", "c1", &[]),
            row("c1", "m", &["a"]),
            base("m"),
        ];
        let stack = read(&rows).unwrap().unwrap();
        assert_eq!(
            summary(&stack),
            ["a <- trunk: m..c1", "(no bookmark) <- a: c1..c3"]
        );
        assert_eq!(stack.entries()[1].id, EntryId::NoBookmark("ch-c3".into()));
    }

    #[test]
    fn an_empty_working_copy_alone_is_not_an_entry() {
        let rows = [
            wc(row("c2", "c1", &[]), true),
            row("c1", "m", &["a"]),
            base("m"),
        ];
        assert_eq!(
            summary(&read(&rows).unwrap().unwrap()),
            ["a <- trunk: m..c1"]
        );
    }

    #[test]
    fn a_working_copy_below_a_bookmark_belongs_to_that_bookmark() {
        let rows = [
            row("c2", "c1", &["b"]),
            wc(row("c1", "m", &[]), false),
            base("m"),
        ];
        assert_eq!(
            summary(&read(&rows).unwrap().unwrap()),
            ["b <- trunk: m..c2"]
        );
    }

    mod real_jj {
        use super::super::*;
        use crate::vcs::jj::tests::{jj_available, jj_cmd};
        use std::path::Path;

        fn jj(root: &Path, args: &[&str]) {
            let out = jj_cmd().args(args).current_dir(root).output().unwrap();
            assert!(
                out.status.success(),
                "jj {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        /// Commit a new file and put `bookmark` on the commit.
        fn commit(root: &Path, bookmark: &str) {
            std::fs::write(root.join(bookmark), bookmark).unwrap();
            jj(root, &["commit", "-m", bookmark]);
            jj(root, &["bookmark", "create", bookmark, "-r", "@-"]);
        }

        fn labels(stack: &Stack) -> Vec<String> {
            stack.entries().iter().map(|e| e.label.clone()).collect()
        }

        #[test]
        fn detect_finds_the_bookmark_tree_around_the_working_copy() {
            if !jj_available() {
                return;
            }
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            jj(root, &["git", "init"]);
            jj(
                root,
                &[
                    "config",
                    "set",
                    "--repo",
                    "revset-aliases.'trunk()'",
                    "main",
                ],
            );
            for bookmark in ["main", "a", "b"] {
                commit(root, bookmark);
            }
            jj(root, &["new", "a"]);
            commit(root, "c");
            jj(root, &["new", "b"]);
            let stack = detect(root, None).unwrap().unwrap().stack;
            assert_eq!(labels(&stack), ["a", "b", "c"]);
            let parent = |label| {
                stack
                    .entries()
                    .iter()
                    .find(|e| e.label == label)
                    .unwrap()
                    .parent
                    .clone()
            };
            assert_eq!(parent("b"), Some(EntryId::Bookmark("a".into())));
            assert_eq!(parent("c"), Some(EntryId::Bookmark("a".into())));
        }

        #[test]
        fn detect_reports_a_trunk_that_does_not_resolve() {
            if !jj_available() {
                return;
            }
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            jj(root, &["git", "init"]);
            commit(root, "a");
            assert!(matches!(
                detect(root, None),
                Err(JjStackError::TrunkNotFound)
            ));
        }
    }
}
