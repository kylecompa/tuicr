# jj bookmark stack revsets

Question: which jj commands and revsets give tuicr the bookmark stack around `@`, and each bookmark segment in it?

Tested with **jj 0.45.1** on macOS. The scratch repos were under `/tmp/jjstack.QXY7/` (`repo` cloned from a local `origin`, and `norem` with no remote). Every revset and template below ran in them. No jj command ran inside the tuicr tree.

Sources:

- Revsets: `jj help -k revsets`, the same text as <https://jj-vcs.github.io/jj/latest/revsets/>
- Templates: `jj help -k templates`, the same text as <https://jj-vcs.github.io/jj/latest/templates/>
- Bookmarks: `jj help -k bookmarks`, the same text as <https://jj-vcs.github.io/jj/latest/bookmarks/> (section "Conflicts")
- Version history: <https://github.com/jj-vcs/jj/blob/main/CHANGELOG.md>

## How tuicr calls jj today

`src/vcs/jj/mod.rs` runs the `jj` CLI through `std::process::Command` (`run_jj_command`, with `--color=never`). It reads structured data with `jj log --no-graph -r <revset> -T <template>`, using `\x00`/`\x01` separators. It already uses the revset `heads(::@ & bookmarks())` to find the nearest bookmark for the branch name. Range diffs use `jj diff --from <rev>- --to <rev>`. So the recommendations below are CLI revsets plus one `jj log -T` template. No jj library is needed.

## Short answer

One `jj log` call returns the whole stack as JSON lines. tuicr then splits it into segments in Rust.

```sh
jj --color=never log --no-graph -r "$REVSET" -T "$TPL"
```

```text
REVSET = fork_point(trunk() | @) | (trunk()..@) | (@:: ~ ((@:: & forks())+:: | (@:: & merges() ~ @)::))
```

```text
TPL = "{\"commit\":" ++ json(commit_id)
   ++ ",\"change\":" ++ json(change_id)
   ++ ",\"parents\":" ++ json(parents.map(|p| p.commit_id()))
   ++ ",\"bookmarks\":" ++ json(local_bookmarks.map(|b| b.name()))
   ++ ",\"conflicted\":" ++ json(local_bookmarks.filter(|b| b.conflict()).map(|b| b.name()))
   ++ ",\"wc\":" ++ json(current_working_copy)
   ++ ",\"empty\":" ++ json(empty)
   ++ ",\"base\":" ++ json(self.contained_in("fork_point(trunk() | @)"))
   ++ ",\"root\":" ++ json(root)
   ++ ",\"fork\":" ++ json(self.contained_in("forks()"))
   ++ ",\"head\":" ++ json(self.contained_in("heads(@::)"))
   ++ "}\n"
```

(To pass the template to `-T`, join it onto one line.) The rows come out newest first, in topological order. Sample row from the test repo:

```json
{"commit":"…","change":"…","parents":["…"],"bookmarks":["feat-b","feat-b2"],"conflicted":[],"wc":false,"empty":false,"base":false,"root":false,"fork":false,"head":false}
```

The three parts of `REVSET`:

1. `fork_point(trunk() | @)` is the **base**: the last commit that `@` shares with trunk. It is the "from" side of the lowest segment. The row has `base: true`.
2. `trunk()..@` is the **lower part**: the commits after the base, up to and including `@`.
3. `@:: ~ ((@:: & forks())+:: | (@:: & merges() ~ @)::)` is the **upper part**: `@` and its descendants, cut off above the first fork and before the first merge.

The bookmarks of the stack are the `bookmarks` fields of the non-base rows. Walk from the base row up to the top row. Each row with bookmarks closes a segment.

## Each point in the ticket

### Bookmarks from `trunk()` to `@`

```text
trunk()..@ & bookmarks()
```

`x..y` means `::y ~ ::x` (ancestors of y that are not ancestors of x). `bookmarks()` is "all local bookmark targets" (revsets doc). Result in the test repo: `c4 [feat-b, feat-b2]`, `c2 [feat-a]`. The bookmark on trunk (`main`) is not in the result, because `trunk()..@` excludes trunk itself.

### Bookmarks on the straight line above `@`

```text
(@:: ~ (@:: & forks())+::) & bookmarks()
```

The revsets doc defines `forks()` as the commits with more than one child. `(@:: & forks())+::` is every commit above a fork child. Taking it away leaves the straight line. The fork commit itself stays in the line. Its own bookmark counts, but nothing above it does.

Tested: `@ = c5`, line `c5 → c6 [feat-c] → c7 [feat-d]`, and `c7` has two children (`c8`, `c9`). The result is `c5, c6, c7`. If `@ = c8` (a head), the result is just `c8`.

Add `| (@:: & merges() ~ @)::` inside the brackets to also stop before a merge commit above `@`. A merge segment mixes in the other side's changes. Whether to stop there is a plan decision. The full `REVSET` above includes it.

**Do not use `@::fork_point(heads(@::))`.** It looks right on a plain fork. But if two branches above `@` join again in a merge, it is wrong. Tested: `@ → A2, B2 → M2 (merge)`. `heads(@::)` is only `M2`, so the line becomes `c2, A2, B2, M2`. The `forks()` form gives `c2` only, which is correct.

### How to tell that the line above `@` forks

Look at the top row of the upper part (the newest row):

- `fork: true` means the top commit has more than one child. The line forks there.
- `head: false` with `fork: false` means the top commit has one child, but that child is a merge. The line stopped before a merge.
- `head: true` means the line ran to the end with no fork.

If nothing above `@` forks, the stand-alone revset `@:: & forks()` is empty.

### One bookmark segment

Let `B` be a bookmark and `L` the next lower bookmark. If there is no lower bookmark, `L` is the base. Then:

```text
L..B                      commits in the segment
jj diff --from L --to B   one cumulative diff
```

Tested: `feat-a..feat-b` gives `c3, c4`. `jj diff --from feat-a --to feat-b --summary` gives `A f3`, `A f4`. Use **commit IDs from the JSON rows**, not bookmark names. If a bookmark is conflicted, its name fails as a revision (see below). Names with special characters also need quoting.

For the lowest segment, `L` must be the `base` row (`fork_point(trunk() | @)`), **not** `trunk()`. Tested: after trunk moved ahead upstream and the stack was not rebased, `jj diff --from 'trunk()' --to feat-a` also showed `D up`, a reverse of the new trunk commit. `--from 'fork_point(trunk() | @)'` showed only the stack's own files.

### Work above the top bookmark that has no bookmark

Take the newest row with bookmarks, `T`, and the top row of the stack, `L`. The "(no bookmark)" entry is `T..L` and diffs `--from T --to L`. If `T` is `L`, the entry is empty. As one revset:

```text
coalesce(heads(S & bookmarks()), fork_point(trunk() | @))..heads(S)
where S = (trunk()..@ | @:: ~ (@:: & forks())+::)
```

Tested: `@ = c5`, top bookmark `feat-d` on the fork commit `c7`, gives empty. With `@` on `c8` above `feat-d`, it gives `c8`. The `coalesce` covers a stack with no bookmarks at all. Then the whole stack is the "(no bookmark)" entry.

If `@` is above the top bookmark, this work can lie below `@` too. It is not only "descendants of `@`".

Often the only commit in this entry is the empty working-copy commit. Its row has `wc: true, empty: true`. If every commit in the entry is empty, tuicr can hide it (`... ~ empty()` in revset form).

## Edge cases

| Case | What jj does (tested) | Recommended tuicr behaviour |
| --- | --- | --- |
| Two bookmarks on one commit | `local_bookmarks` lists both (`["feat-b","feat-b2"]`). `feat-b..feat-b2` is empty. | Show one entry with both names. Do not make an empty second segment. |
| Remote-only bookmark, tracked, local deleted | `bookmarks()` and `local_bookmarks` leave it out. The default `bookmarks` keyword shows `feat-c@origin`. `bookmark list` shows `feat-c (deleted)`. | Leave it out of the stack. Its commits join the next segment up. |
| Remote-only bookmark, untracked | Left out of `bookmarks()` as above. **It also makes the commit and all its ancestors immutable**, because `untracked_remote_bookmarks()` is in the default `immutable_heads()`. In the test, `@` sat below it and jj moved `@` to a new empty commit on top. | Same as tracked. Do not depend on `mutable()` to find the stack. |
| The `git` pseudo-remote | In a colocated repo, the `remote_bookmarks` template keyword also lists `name@git` refs. The `remote_bookmarks()` revset leaves `git` out. Only `remote=git` brings it in. | Use `local_bookmarks` only. If remote names are ever needed, filter out `b.remote() == "git"`. |
| Conflicted bookmark | The bookmark sits on every "added" target. In the test, `feat-b` was on both `c3` and `c5` (`feat-b??` in `jj log`). `.conflict()` is true. Using the name as a revision fails: `Error: Name 'feat-b' is conflicted`. | The `conflicted` field flags it. It shows up on two rows. Mark the stack or entry as conflicted and do not build a segment from it. Never pass the name to `jj diff`. |
| Bookmark on `trunk()` | Excluded by `trunk()..@`. It appears only on the base row. | Ignore bookmarks on the base row. |
| Local `main` moved ahead of `main@origin` | `trunk()` still resolves to `main@origin`, so local `main` becomes a stack bookmark. | Accept it. It is a real local bookmark in the stack. |
| No remote, so `trunk()` does not resolve | The built-in `trunk()` falls back to `root()`. The base row has `root: true`. Every local bookmark in `::@` is in the stack, including a local `main`. | When the base is root, tell the user that trunk was not found. Optionally ask whether to drop the bottom bookmark. |
| `trunk()` alias names a missing revision | jj prints `Warning: Failed to resolve 'revset-aliases.trunk()' … temporarily set to 'root()'` on stderr, exits 0, and uses root. | Same as "no remote". |
| `trunk()` alias evaluates to nothing (for example `bookmarks(nope)`) | No warning. `fork_point(none() \| @)` is `@`, so the base becomes `@`. `trunk()..@` becomes all of `::@`. The output is wrong but there is no error. | Check first, or use `exactly(trunk(), 1)` in the base expression. With 0 commits it fails with `Error: The revset has fewer than the expected 1 revisions (got 0)`. |
| Trunk moved ahead, stack not rebased | `trunk()..@` still gives only the stack. `trunk()` is no longer an ancestor of the stack. | Use the base row, not `trunk()`, as the "from" side. |
| Merge in the lower part (`@` above a merge) | `trunk()..@` takes in both sides of the merge, so bookmarks on a side branch show up. | Check `parents` in the JSON. If a non-base row has two parents, stop or mark the stack non-linear. `first_ancestors(@) ~ ::trunk()` is the alternative: it gives the first-parent chain. |
| `@` has two children | `(@:: & forks())+::` removes both. The upper part is just `@`. `fork: true` on the `@` row. | Show the lower stack only. |

## Version notes

From the jj CHANGELOG:

- `forks()` was added in **0.43.0** (2026-07-01). This is the newest feature the recommended revset needs. On older jj the revset fails to parse. Then tuicr can fall back to walking the `parents` lists in Rust, from a `@::` query. Or it can say that stacks need jj 0.43 or later.
- `json()` in templates: 0.31.0. `first_ancestors()`: 0.32.0. `fork_point()`: 0.24.0. `coalesce()` revset: 0.24.0. `Commit.contained_in()`: older still.
- 0.47.0 changed `CommitRef.added_targets()` and `.removed_targets()` to return `List<Option<Commit>>`. The template above uses `.conflict()` and `.name()` only, so it does not depend on that change. Do not serialize the whole `CommitRef` with `json(local_bookmarks)`. Its `target` field lists every side of a conflict, including removed targets (tested), and its shape moved in 0.47.
- `json(local_bookmarks.map(|b| if(...)))` does not compile: `map` with `if` gives `AnyList`, which is not `Serialize`. `map(|b| b.name())` and `map(|p| p.commit_id())` do compile.

## Not tested

- Speed on a large repo. An old `@` with many descendants can make `@::` large. The cost of the three `contained_in(...)` calls per row was not measured either.
- Divergent changes (one change ID on two commits) inside the stack.
- Multiple workspaces. `current_working_copy` refers to the current workspace only.
