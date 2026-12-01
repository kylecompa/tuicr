# tuicr code seams for stack review

Ticket: [03-tuicr-code-seams](../issues/03-tuicr-code-seams.md). Date: 2026-12-01.

Sources: the tuicr source tree and its docs (`AGENTS.md`, `docs/FORGES.md`, `docs/INTERNALS.md`, `docs/CONFIG.md`). Every claim below cites the file that owns it. Line numbers are from the tree as of this date.

## 1. Target switching

### Local targets

- The target selector opens with `App::enter_target_selector` (`src/app/commits.rs:176`). It wraps the work in `with_local_vcs`, so it also works while a PR is open.
- `enter_target_selector_inner` (`src/app/commits.rs:180`) lists commits with `vcs.get_recent_commits(0, VISIBLE_COMMIT_COUNT)` and adds staged and unstaged rows on top. It sets `InputMode::CommitSelect`.
- `Enter` on the Local tab runs `confirm_commit_selection` (`src/app/commits.rs:1060`) and then `confirm_commit_selection_inner` (`src/app/commits.rs:1075`). This collects the picked rows oldest first and routes to a loader.
- For plain commits the loader is `load_commit_range_selection(ids, commits)` (`src/app/commits.rs:1129`). It does this, in order:
  1. Fetches the diff with `get_commit_range_diff_with_ignore` and `RevisionDiffTarget::CommitList` (`src/app/commits.rs:1135-1149`). `NoChanges` stops the switch with a message.
  2. Saves the outgoing review with `save_outgoing_session()` (`src/app/commits.rs:1151`). A save error aborts the switch.
  3. Loads or creates the range session (`src/app/commits.rs:1152`), registers the files, and resets session tracking.
  4. Sets `diff_source = DiffSource::CommitRange(ids)` and clears `revision_review` (`src/app/commits.rs:1164-1166`).
  5. Calls `install_review_commits` (`src/app/commits.rs:1175`), which sets up the inline commit pane.
- `save_outgoing_session` (`src/app/session.rs:24`) checks `self.dirty`. If it is set, it calls `save_current_session_merging_external`, which merges external edits (`src/app/session.rs:222`). If it is not set, it does nothing.
- `docs/INTERNALS.md` states the rule: local switches save in the loaders only, after the diff is fetched, not on `NoChanges` or failed resumes, and abort on a save failure.
- The Sessions tab resumes a saved review with `sessions_tab_select` (`src/app/commits.rs:516`). It reads the stored `diff_source` and `commit_range`, and resolves the commit ids with `get_commits_info`. Then it calls the same loaders, re-reads the session file and installs it (`src/app/commits.rs:520-614`).

### PR targets

- `Enter` on the Pull Requests tab runs `pr_tab_select` (`src/app/pr.rs:1077`). It calls `spawn_pr_open(repository, number)` (`src/app/pr.rs:1135`).
- `resume_pr_session(&PrSessionKey)` (`src/app/pr.rs:1124`) is the public way to open a PR by key. It only uses the repository and number. The Sessions tab uses it.
- `spawn_pr_open` runs `fetch_pr_data` on a new thread and sends a `PrOpenEvent::Done` (`src/app/pr.rs:1135-1181`). Only one open can be in flight: `pr_open_state` is a single slot, and `pr_tab_select` returns early while it is set (`src/app/pr.rs:1081`).
- The main loop drains it with `poll_pr_open_events` (`src/main.rs:507`, `src/app/pr.rs:1183`). It drops a result whose repo and number no longer match `pr_open_state`.
- `finish_pr_open` (`src/app/pr.rs:1234`) parses patches with `prepare_open_pr`, reattaches the persisted session with `opened_pr_with_persisted_session`, then calls `enter_pr_diff_mode`. After that it starts `spawn_pr_threads_fetch`.
- `enter_pr_diff_mode` (`src/app/pr.rs:22`) always saves the current session first, dirty or not (`src/app/pr.rs:39`). It swaps `vcs` and `vcs_info` for `PrNoopVcs` and parks the local backend, unless a PR was already open (`src/app/pr.rs:56-60`). It clears all in-flight PR reload state and the commit pane, then calls `apply_pr_commit_selector` (`src/app/pr.rs:104`).
- Going from a PR back to a local target runs through `with_local_vcs` (`src/app/pr.rs:190`). `activate_local_vcs` swaps the parked backend in, or reopens it from `local_repo_root` (`src/app/pr.rs:136`). Then `settle_local_vcs` runs (`src/app/pr.rs:164`). If the PR is still open, it puts the PR backend back. If a local review replaced the PR, it drops the PR state.

## 2. Sessions

### Shape

- `ReviewSession` is a plain serde struct (`src/model/review.rs:191-230`). Fields include `repo_path`, `branch_name`, `base_commit`, `diff_source`, `commit_range`, `pr_session_key`, `commit_selection_range`, `pr_description_reviewed`, `review_comments`, `files`, `session_notes`.
- Newer fields use `#[serde(default)]`, and the struct does not deny unknown fields (`src/model/review.rs:190`). So a new optional field, for example stack membership, loads fine from old files. An older tuicr binary reads a newer file. When that binary writes the file back, the unknown field is lost.
- `SessionDiffSource` (`src/model/review.rs:167`) has `CommitRange` for local ranges and `PullRequest` for PRs.

### Local jj range key

- The session for a range comes from `load_or_create_range_session` (`src/app/session.rs:580`). It looks up `load_latest_session_for_context(root, vcs_info.branch_name, newest_commit_id, CommitRange, Some(ids))` (`src/persistence/storage.rs:904`).
- The slug is built by `slug::build_local_slug` (`src/slug.rs:634`). It has three parts. The first is `owner/repo` from `resolve_owner_repo`. The second is an anchor: the branch name, or the short head SHA for no branch. The third is the source `commits/<a>..<b>`, made from the first and last ids of `commit_range` (`src/slug.rs:694-706`).
- The file name is `fnv1a("local|" + slug + "|" + canonical repo path)` (`src/persistence/storage.rs:1308`). The manifest lookup also matches the canonical checkout path (`src/persistence/manifest.rs:92`).
- For jj, `vcs_info.branch_name` is the bookmark on `@`, or the closest ancestor bookmark `heads(::@ & bookmarks())`. The backend reads it once, at open (`src/vcs/jj/mod.rs:92-123`). `vcs_info.head_commit` is the change id of `@` (`src/vcs/jj/mod.rs:83-88`). But range ids are git commit ids (`src/vcs/jj/mod.rs:290`).
- Surprise: the slug comment says `commit_range` is newest first (`src/slug.rs:702`). The app writes it oldest first (`src/app/commits.rs:356-370` doc, `src/app/session.rs:585`). So the slug reads `commits/<newest>..<oldest>`. This is only a label. Do not parse it as base..head.

### PR key

- `PrSessionKey { repository, number, head_sha }` (`src/forge/traits.rs:380`). The new file is `fnv1a("pr2|<forge>|<host>|<owner>/<repo>|<n>|<head>")` (`src/persistence/storage.rs:1355`). The manifest bucket is `gh:o/r/pr/N`, with `@host` for non-default hosts (FORGES.md G13).
- Same PR and head reattaches drafts (`load_pr_session_for_opened`, `src/app/session.rs:680`). A new head seeds a new session from the previous head's session (`opened_pr_with_persisted_session`, `src/app/session.rs:715`, and `load_previous_head_pr_session`, `src/persistence/storage.rs:1104`).
- `session.repo_path` for a PR is the synthetic `forge:host/owner/repo` (`src/forge/pr_open.rs:226`).

### Empty sessions

- The TUI deletes sessions it created that are still empty on exit (`cleanup_empty_ephemeral_sessions`, `src/app/session.rs:152`). "Empty" means no comments and no reviewed marks (`src/persistence/storage.rs:211-220`). Stack membership stored only in an otherwise empty session is deleted with it.

## 3. The jj backend

- Every jj call goes through `run_jj_command` (`src/vcs/jj/mod.rs:611`). It runs `jj --color=never <args>` in the repo root. It does not pass `--ignore-working-copy`, so each call can snapshot the working copy.
- `get_recent_commits` runs `jj log -r ::@ --limit N` with a NUL-separated template (`src/vcs/jj/mod.rs:313-370`). It sets `CommitInfo.branch_name` to `None` for every row. Bookmark names are never read per commit today.
- `resolve_revision_range(revset)` runs `jj log -r <revset> -T commit_id`, reverses to oldest first, and returns `RevisionDiffTarget::CommitList` (`src/vcs/jj/mod.rs:279-311`). An empty result is `TuicrError::NoChanges`. So any revset works, including a bookmark segment such as `lower..upper`.
- `get_commit_range_diff` diffs `jj diff --from <oldest>- --to <newest>`. If the oldest commit is a merge it uses `jj diff -r oldest::newest` instead (`src/vcs/jj/mod.rs:372-409`). For a linear segment, `<oldest>-` is the lower bookmark, which matches the bookmark segment definition.
- `get_commits_info(ids)` runs `jj log -r "id1 | id2 | ..."` and returns rows in input order (`src/vcs/jj/mod.rs:411-460`).
- `VcsBackend` is `Send` but not `Sync` (`src/vcs/traits.rs:248`). A background thread cannot share the app's backend. It needs its own `JjBackend` (for example via `discover_from`, `src/vcs/jj/mod.rs:61`).

### How `-r` builds a range review

- Startup only. `App::new` resolves `options.revisions` with `vcs.resolve_revision_range` (`src/app/init.rs:181-195`).
- For `-r` alone it builds a `RevisionReview { range, draft_paths }` (`src/app/init.rs:298`, struct at `src/app/mod.rs:2217`) and fetches the diff. Then it loads the range session and gets commit rows with `get_commits_info`, newest first. It builds the app with `DiffSource::CommitRange(ids)` and calls `install_review_commits` (`src/app/init.rs:298-340`).
- `RevisionReview.range` keeps the resolved base for reloads (INTERNALS.md "Diff watch and reloads"). A selector pick clears it and uses the oldest commit's parent.
- There is no runtime "open this revset" call. The nearest is the private `load_commit_range_selection(ids, commits)`. A stack entry needs a small public wrapper: resolve the revset, get commit info, then call the loader.

## 4. PR open and the GitHub backend

- `fetch_pr_data` (`src/forge/pr_open.rs:92`) calls `fetch_pr_data_once` and re-reads `get_pull_request_info`. If the head moved, it retries once. If the head moves again, it errors (FORGES.md F7).
- `fetch_pr_data_once` (`src/forge/pr_open.rs:109`): `get_pull_request_info`, then `resolve_diff_base_sha`, then a `forge::join` fan-out of `get_pull_request_diff`, `list_pull_request_commits` and `list_pull_request_review_metadata` (`src/forge/pr_open.rs:120-133`). Commits and review metadata are best effort, except `ForgeLimit` (`src/forge/pr_open.rs:140`).
- `prepare_open_pr` (`src/forge/pr_open.rs:152`) runs on the main thread. It applies `.tuicrignore`, parses patches, builds the session, and reverses commits to newest first (`src/forge/pr_open.rs:186`).
- GitHub `get_pull_request_info` is one `gh pr view --json ...` (`src/forge/github/gh.rs:293`). The fields include `headRefName` and `baseRefName` (`src/forge/github/gh.rs:41-60`). They land in `PullRequestDetails.head_ref_name` and `base_ref_name` (`src/forge/traits.rs:329-330`).
- GitHub `list_pull_requests` is `gh pr list --state open --json number,title,author,headRefName,baseRefName,...` (`src/forge/github/gh.rs:233-286`, fields at `:39-40`). So the open PR list already carries both branch names. Merged or closed PRs are never listed.

### Where stack detection can run in the background

- Pattern to copy: `spawn_pr_threads_fetch` (`src/app/pr.rs:1280`). It starts after the diff is up, on its own thread and channel (`pr_threads_rx`, `src/app/mod.rs:1447`). `poll_pr_threads_events` drains it in the main loop (`src/main.rs:510`).
- Give a stack fetch its own channel and poll call, started from `finish_pr_open` next to `spawn_pr_threads_fetch`. It must not reuse `pr_open_state`, which is a single-slot guard for the open itself.
- Do not put it inside `fetch_pr_data`. That makes every PR open slower, and its errors change open semantics (F7 error precedence).
- The async rules from FORGES.md apply. Snapshot inputs on the main thread. Send only `Send` data. Discard a late result whose PR identity no longer matches the live `diff_source` (`pr_result_is_current`, `src/app/pr.rs:371`).

## 5. The inline commit selector

### When it shows

- Config `show_commits` (default `true`, `docs/CONFIG.md:131`) is stored as `App::show_commits_on_open` (`src/app/mod.rs:1650`, default at `src/app/init.rs:680`). `show_commit_selector` is the current review's pane state.
- Local: `install_review_commits` sets `show_commit_selector = show_commits_on_open && review_commits.len() > 1` (`src/app/diff_load.rs:597`). It also applies `initial_commit_selection` (`commit_selection_start`). With `oldest` it narrows to one commit and calls `reload_inline_selection` (`src/app/diff_load.rs:590-614`, `src/app/commits.rs:10`).
- PR: `apply_pr_commit_selector` (`src/app/commits.rs:30`) does nothing for one commit or none. For more it sets `show_commit_selector = show_commits_on_open` (`src/app/commits.rs:56`).
- `<leader>s` and `:set commits!` toggle it (`src/handler.rs:401-403`, `src/handler.rs:81`, `toggle_commit_selector` at `src/app/commits.rs:678`). `(` and `)` still cycle commits while the pane is hidden (`has_review_commits`, `src/app/commits.rs:660`).

### How PR reopen narrows

`apply_pr_commit_selector` picks the starting range in this order (`src/app/commits.rs:62-104`):

1. A valid persisted `session.commit_selection_range` wins (`:70`). The session is per head, and the carry-forward also reads it (`src/app/session.rs:703`).
2. Else `initial_commit_selection = oldest` picks the oldest commit (`:75`).
3. Else "since last review": `commits_since_last_review_selection` (`src/app/mod.rs:442`) finds the viewer's latest submitted review that has a commit OID and selects the commits newer than it (`:81-89`). It also moves focus to the commit pane (`:98`).

Then, for a strict subset range, `enter_pr_diff_mode` starts `spawn_pr_range_reload` (`src/app/pr.rs:120-127`). The CLI path `new_from_pr_target` does the same (`src/app/init.rs:1065-1075`).

### What a stack entry must override

A stack entry needs one "open as stack entry" flag that reaches both installers:

- Local: force `show_commit_selector = false` and select all commits, whatever `commit_selection_start` says.
- PR: skip all three narrowing steps (persisted range, `oldest`, since-last-review). Select `(0, len-1)`. Do not move focus, do not start a range reload, and hide the pane. Ignoring the persisted range is a behaviour choice. The stored range belongs to the session, and the user can set it with `<leader>s`.
- `set_pr_last_reviewed_commit_from_metadata` (`src/app/commits.rs:955`) only marks commits in the pane, so it can stay.

## 6. Export

- `:clip`/`:export` call `export_review` (`src/handler.rs:903`). It passes the live session, `diff_source`, comment types, export config, remote threads, slug and `app.export_diff()` to the export functions (`src/output/markdown.rs:163`, `:212`).
- `generate_markdown` (`src/output/markdown.rs:611`) reads one `ReviewSession`. It writes the slug header, intro and scope banner (`scope_banner`, `:583`, or PR URL and head). Then it writes the legend, `session_notes` and a numbered list. The list is `review_comments` first. Then, for each file sorted by path, file comments and then line comments sorted by line (`:700-772`).
- `[export] code_context` reads hunks from `ExportDiff.files`, which is the loaded diff (`App::export_diff`, `src/app/commits.rs:886`). It is never fetched (INTERNALS.md "Clipboard and export").
- Remote threads come from the live `forge_review_threads` only.
- Consequence for stack-wide export: an entry that is not open has a session on disk, but no `DiffSource`, no loaded diff and no remote threads. A whole-stack export can load each entry's session and build a `DiffSource` from its stored fields. But for those entries, `code_context` and upstream threads are missing unless the export fetches them.

## Where stack review plugs in

### Seams

1. **Open an entry.** jj: a new public `App` method that resolves the segment revset (`resolve_revision_range`), reads rows (`get_commits_info`) and calls `load_commit_range_selection` inside `with_local_vcs`. PR: `resume_pr_session` or `spawn_pr_open` with the entry's repo and number. Both already save the outgoing review.
2. **Entry open options.** A flag passed into `install_review_commits` and `apply_pr_commit_selector` that hides the pane and selects all commits with no narrowing.
3. **Stack detection.** jj: a new `JjBackend` method (bookmarks plus revsets). Off the main thread, it needs its own backend instance. GitHub: `list_pull_requests` rows already carry `head_ref_name`/`base_ref_name`. Run it as a background job modeled on `spawn_pr_threads_fetch`, started from `finish_pr_open`.
4. **Stack state.** Keep it on `App`, outside `ReviewSession`, since a stack spans sessions. To persist membership, an optional `#[serde(default)]` field on `ReviewSession` works. But older binaries drop it on write, and empty sessions are deleted on exit. A separate stack file is likely safer.
5. **Export.** Per entry: unchanged. Whole stack: a new loop over entry sessions that calls `generate_export_content` per entry with a reconstructed `DiffSource` and an empty `ExportDiff`.
6. **UI.** A new pane and keys. AGENTS.md "Keeping docs updated" requires rows in `docs/KEYBINDINGS.md`, `help_popup.rs`, maybe `status_bar.rs`, and an e2e area row in `e2e/COVERAGE.md`.

### Risks and invariants to respect

- **jj session identity is fragile.** Local range sessions are keyed by the first and last commit id and by `vcs_info.branch_name`. jj rewrites commit ids on every amend or rebase. So a rebased stack opens fresh sessions, and old comments seem lost. Local sessions have no carry-forward like PR heads do. The anchor is the bookmark near `@` at startup, not the entry's own bookmark. So every segment shares one anchor, and a restart from another `@` misses old sessions. This needs a decision in the session-membership ticket.
- **Save rules differ.** Local loaders fetch the new diff first. Then they save, and only a dirty session. `enter_pr_diff_mode` always saves. A stack switch must go through these paths, never assign `diff_files` directly.
- **AGENTS.md 5.** Any code assigning `diff_files` must register the files (`register_diff_files` or `add_diff_file`).
- **AGENTS.md 8.** PR mode parks the local backend. Local stack work while a PR is open must run inside `with_local_vcs`. Scope local sessions by `local_repo_root`, not `vcs_info.root_path`.
- **AGENTS.md 4.** Comments are commit-scoped. With the pane hidden and all commits selected, new comments get `commit_id = None`. A single-commit entry stamps its SHA, which is fine.
- **FORGES.md async pattern and F4.** One PR open at a time. Late results must be checked against the live `diff_source`. Use `App::set_error` for errors after load. Moving between PR entries quickly must cancel or ignore stale opens and stale stack fetches.
- **FORGES.md F7, G8a.** Stack detection must not fail or slow the PR open. Any paging loop must return `ForgeLimit`, not a partial list.
- **FORGES.md F9.** PR paths that assign `diff_files` go through `rebuild_pr_diff_view`. A single-commit entry shows a `Commit Message` pseudo-file.
- **FORGES.md G13.** Compare PR identity with `same_pr_identity`, never raw `ForgeRepository ==`.
- **Merged PRs.** `list_pull_requests` lists only open PRs. Greyed-out merged rows need another call.
- **jj snapshots.** Every `jj` call can snapshot the working copy. For stack detection that runs often (for example on a watch tick), consider `--ignore-working-copy`.
- **Empty segment.** Two bookmarks on one commit give an empty revset. `resolve_revision_range` returns `NoChanges`, and `load_commit_range_selection` refuses to switch. The pane must show such entries without opening them.
