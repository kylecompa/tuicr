//! The GitHub stack source: open pull requests that chain by base branch.

use serde::Deserialize;
use serde_json::Value;

use super::{CiStatus, EntryId, EntryState, Stack, StackEntry, StackError};

#[derive(Debug, thiserror::Error)]
pub enum GithubStackError {
    #[error("could not read gh pr list output: {0}")]
    Parse(#[from] serde_json::Error),
    #[error(transparent)]
    Stack(#[from] StackError),
    #[error("{0}")]
    Gh(String),
}

/// The `gh pr list --json` fields the source reads.
pub const PR_LIST_FIELDS: &str =
    "number,title,headRefName,baseRefName,isCrossRepository,changedFiles,statusCheckRollup";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    number: u64,
    title: String,
    head_ref_name: String,
    base_ref_name: String,
    #[serde(default)]
    is_cross_repository: bool,
    #[serde(default)]
    changed_files: Option<usize>,
    #[serde(default)]
    status_check_rollup: Vec<Value>,
}

/// Build the stack that holds PR `open` from the open PR list. A PR's parent
/// is the same-repo PR whose head branch is its base; fork PRs reuse names
/// like `main`, so they are never parents. The chain stops at a base that no
/// same-repo PR has as its head (usually the default branch). `None` when
/// `open` has no parent and no child.
pub fn stack_from_rows(
    output: &str,
    open: u64,
) -> Result<Option<(Stack, EntryId)>, GithubStackError> {
    let rows: Vec<Row> = serde_json::from_str(output)?;
    let parent = |row: &Row| -> Option<usize> {
        rows.iter().position(|p| {
            !p.is_cross_repository && p.number != row.number && p.head_ref_name == row.base_ref_name
        })
    };
    let Some(mut root) = rows.iter().position(|r| r.number == open) else {
        return Ok(None);
    };
    let mut seen = vec![root];
    while let Some(up) = parent(&rows[root]).filter(|up| !seen.contains(up)) {
        seen.push(up);
        root = up;
    }
    // Every PR that chains on top of the root, parents before children.
    let mut members = vec![root];
    let mut next = 0;
    while let Some(&at) = members.get(next) {
        next += 1;
        for (i, row) in rows.iter().enumerate() {
            if !members.contains(&i) && parent(row) == Some(at) {
                members.push(i);
            }
        }
    }
    if members.len() < 2 {
        return Ok(None);
    }
    let entries = members
        .iter()
        .map(|&i| {
            let row = &rows[i];
            StackEntry {
                id: EntryId::Pr(row.number),
                label: format!("#{}", row.number),
                title: row.title.clone(),
                parent: (i != root)
                    .then(|| parent(row).map(|p| EntryId::Pr(rows[p].number)))
                    .flatten(),
                base: row.base_ref_name.clone(),
                head: row.head_ref_name.clone(),
                state: EntryState::Open,
                ci: ci_mark(&row.status_check_rollup),
                files: row.changed_files,
            }
        })
        .collect();
    Ok(Some((
        Stack::new(entries, rows[root].base_ref_name.clone())?,
        EntryId::Pr(open),
    )))
}

/// Find the stack that holds PR `open` in `repository`. This runs `gh`, so
/// call it off the UI thread. Only GitHub has a stack source.
pub fn detect(
    repository: &crate::forge::traits::ForgeRepository,
    open: u64,
) -> Result<Option<(Stack, EntryId)>, GithubStackError> {
    if repository.kind != crate::forge::traits::ForgeKind::GitHub {
        return Ok(None);
    }
    let output = crate::forge::github::gh::list_open_pull_requests_json(repository, PR_LIST_FIELDS)
        .map_err(|e| GithubStackError::Gh(e.to_string()))?;
    stack_from_rows(&output, open)
}

/// One mark for a PR's checks: failed beats running beats passed.
fn ci_mark(checks: &[Value]) -> Option<CiStatus> {
    let text = |check: &Value, key: &str| check[key].as_str().unwrap_or_default().to_string();
    let marks = checks
        .iter()
        .map(|check| match check["__typename"].as_str() {
            Some("StatusContext") => match text(check, "state").as_str() {
                "FAILURE" | "ERROR" => CiStatus::Failed,
                "PENDING" | "EXPECTED" => CiStatus::Running,
                _ => CiStatus::Passed,
            },
            _ if text(check, "status") != "COMPLETED" => CiStatus::Running,
            _ => match text(check, "conclusion").as_str() {
                "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE" => {
                    CiStatus::Failed
                }
                _ => CiStatus::Passed,
            },
        });
    marks.max_by_key(|mark| match mark {
        CiStatus::Passed => 0,
        CiStatus::Running => 1,
        CiStatus::Failed => 2,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stack::{CiStatus, EntryId, Stack};
    use serde_json::{Value, json};

    /// One `gh pr list` row: PR `n` from branch `head` onto `base`.
    fn pr(n: u64, head: &str, base: &str) -> Value {
        json!({
            "number": n, "title": format!("PR {n}"), "headRefName": head, "baseRefName": base,
            "isCrossRepository": false, "changedFiles": n, "statusCheckRollup": [],
        })
    }

    fn read(rows: &[Value], open: u64) -> Option<Stack> {
        stack_from_rows(&Value::Array(rows.to_vec()).to_string(), open)
            .unwrap()
            .map(|(stack, start)| {
                assert_eq!(start, EntryId::Pr(open));
                stack
            })
    }

    /// Each entry as `#n <- parent`.
    fn summary(stack: &Stack) -> Vec<String> {
        stack
            .entries()
            .iter()
            .map(|e| match &e.parent {
                Some(EntryId::Pr(p)) => format!("{} <- #{p}", e.label),
                _ => format!("{} <- main", e.label),
            })
            .collect()
    }

    #[test]
    fn opening_any_pr_finds_the_whole_tree_of_its_stack() {
        let rows = [
            pr(1, "a", "main"),
            pr(2, "b", "a"),
            pr(3, "c", "b"),
            pr(4, "d", "a"),
            pr(9, "other", "main"),
        ];
        let stack = read(&rows, 3).unwrap();
        assert_eq!(
            summary(&stack),
            ["#1 <- main", "#2 <- #1", "#4 <- #1", "#3 <- #2"]
        );
        assert_eq!(stack.entries()[1].title, "PR 2");
        assert_eq!(stack.entries()[1].files, Some(2));
    }

    #[test]
    fn a_pr_with_no_parent_or_child_is_not_a_stack() {
        assert!(read(&[pr(1, "a", "main"), pr(2, "b", "main")], 1).is_none());
    }

    /// Fork PRs reuse branch names like `main`; one is never a parent.
    #[test]
    fn a_fork_pr_is_never_a_parent() {
        let mut fork = pr(5, "a", "main");
        fork["isCrossRepository"] = json!(true);
        let stack = read(&[fork, pr(1, "a", "main"), pr(2, "b", "a")], 2).unwrap();
        assert_eq!(summary(&stack), ["#1 <- main", "#2 <- #1"]);
    }

    #[test]
    fn the_ci_rollup_becomes_one_mark() {
        let with = |checks: Value| {
            let mut row = pr(2, "b", "a");
            row["statusCheckRollup"] = checks;
            let stack = read(&[pr(1, "a", "main"), row], 2).unwrap();
            stack.entries()[1].ci
        };
        let run = |status: &str, conclusion: &str| json!({"__typename": "CheckRun", "status": status, "conclusion": conclusion});
        assert_eq!(with(json!([])), None);
        assert_eq!(
            with(json!([run("COMPLETED", "SUCCESS")])),
            Some(CiStatus::Passed)
        );
        assert_eq!(
            with(json!([run("COMPLETED", "SUCCESS"), run("IN_PROGRESS", "")])),
            Some(CiStatus::Running)
        );
        assert_eq!(
            with(json!([run("IN_PROGRESS", ""), run("COMPLETED", "FAILURE")])),
            Some(CiStatus::Failed)
        );
        let status = |state: &str| json!([{"__typename": "StatusContext", "state": state}]);
        assert_eq!(with(status("PENDING")), Some(CiStatus::Running));
        assert_eq!(with(status("ERROR")), Some(CiStatus::Failed));
    }
}
