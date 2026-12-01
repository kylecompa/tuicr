# GitHub PR stack detection

Research for ticket `issues/01-github-pr-stack-detection.md`. Checked on 2026-12-01.

## Summary

- GitHub now has **native stacked pull requests**. They went GA on github.com on 2026-10-06. A native stack is an explicit object. One GraphQL query returns every entry of the stack, in order, with merged PRs included. When a native stack exists, it is the cheapest and most reliable source.
- Native stacks are opt-in. Base-chained PRs made by Graphite, older spr modes, or `jj-pr-from-bookmarks` have `stack: null` unless someone links them. So tuicr still needs a base-branch chain walk as a fallback.
- Native stacks are not on GitHub Enterprise Server yet. On GHES the `stack` field does not exist in the schema, so a query that names it fails. Keep the native query separate, or retry without it.
- The chain walk must filter fork PRs. GraphQL `headRefName` has no owner filter, and fork PRs often reuse names like `main` or `patch-1`.
- Merged rows are free with native stacks. Without them, they cost extra calls. The reason: when someone deletes the merged branch, GitHub retargets the PRs above it. The old link survives only in the `BaseRefChangedEvent` timeline item, or in a tool's stack comment or body.

## How tuicr fetches PRs today

tuicr shells out to the `gh` CLI. It does not make HTTP calls itself.

- PR list: `gh pr list --repo … --state open --json number,title,author,headRefName,baseRefName,…` (`src/forge/github/gh.rs`, `list_pull_requests`, `PR_LIST_JSON_FIELDS`).
- PR detail: `gh pr view <n> --json …,headRefName,baseRefName,…,comments` (`PR_INFO_JSON_FIELDS`). The detail fetch already pulls PR comments.
- Files, commits, compare: `gh api repos/{o}/{r}/…` (REST).
- Review threads, review summaries, review metadata, blob line counts: `gh api graphql` (`build_graphql_args`, which also routes `--hostname` for Enterprise).

`gh pr view --json stack` fails with `Unknown JSON field: "stack"` on gh 2.101.0. So native stack data needs `gh api graphql` or `gh api repos/…`, which tuicr already uses.

## 1. Native GitHub stacks (preferred)

### What a native stack is

- "A stack is a series of pull requests in the same repository", where "each pull request targets the branch of the pull request below it". "Cross-fork stacks are not supported." ([GitHub docs: stacked pull requests](https://docs.github.com/en/pull-requests/reference/stacked-pull-requests))
- GA on 2026-10-06 for all github.com plans. GHES gets it "in an upcoming release". ([changelog](https://github.blog/changelog/2026-10-06-stacked-pull-requests-generally-available))
- Stacks are explicit. Base-chained PRs are not detected automatically. Tools link them with `gh stack link` or the website. ([GitHub docs: use other tools with stacked PRs](https://docs.github.com/en/pull-requests/reference/use-other-tools-with-stacked-pull-requests))
- Observed in `coder/coder`: some open PRs are base-chained but have `stack: null` (for example #31770, whose base is the head of #32636 in stack 32658). Two open PRs (#31928, #32191) share one base branch, so a chain can fork into a tree. A native stack is always a line.

### GraphQL (checked by schema introspection on github.com)

- `PullRequest.stack: PullRequestStack`. It is null for a PR outside a stack.
- `PullRequest.stackEntry: PullRequestStackEntry`.
- `PullRequestStack { number, size, baseRefName, entries(first, after, …) }`.
- `PullRequestStackEntry { position, pullRequest, stack }`. "position … where 1 is the closest to the base branch".
- Timeline item types `ADDED_TO_STACK_EVENT` and `REMOVED_FROM_STACK_EVENT`.
- Official overview: [Stacked pull requests REST and GraphQL APIs](https://docs.github.com/en/pull-requests/reference/stacked-pull-requests-rest-and-graphql-apis) ("read-only `stack` and `stackEntry` fields on the `PullRequest` type").

One query fetches the whole stack. It cost 1 rate-limit point against `coder/coder` #32083 (a stack of 8):

```graphql
query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      stack {
        number size baseRefName
        entries(first: 100) {
          nodes {
            position
            pullRequest { number title state isDraft mergedAt headRefName baseRefName url }
          }
        }
      }
    }
  }
}
```

Entry order is by `position`, not by PR number. In `github/gh-stack` stack 350, positions 1 to 5 are PRs #330, #333, #343, #307, #321.

### Merged PRs in native stacks

Merged PRs stay in the stack. Every fully merged stack in `github/gh-stack` still lists all its entries with `state: MERGED` and the original chained `baseRefName` values. The Stacks API docs say unstack leaves "Merged or queued pull requests … in place". ([gh-stack REST reference](https://github.com/github/gh-stack/blob/main/docs/src/content/docs/reference/rest-api.md)) So greyed-out merged rows cost nothing extra.

When only the bottom PR merges, GitHub retargets the next PR to the stack base and rebases the rest. ([spr: how it works, stacks](https://github.com/spacedentist/spr/blob/master/docs/reference/how-it-works-stacks.md), based on the authors' experiments) Use `stack.entries`, not `baseRefName`, as the source of order for native stacks.

### REST

- Every PR resource carries `stack: { id, number, size, position, base: { ref, sha } }` or `null`. Verified with `gh api repos/coder/coder/pulls/32084`. It gives position but not the other members.
- `GET /repos/{owner}/{repo}/stacks?pull_request={n}` returns the stack with `pull_requests` ordered bottom to top. Each item has `number`, `state`, `draft`, `merged_at`, `head.ref`, `head.sha`. Verified against `coder/coder`. If the repo does not use stacks, it returns `404`. ([GitHub REST: stacks](https://docs.github.com/en/rest/pulls/stacks), API version `2026-03-10`)
- The REST item has no title. GraphQL is the better fit because one call returns titles and states.

## 2. Base-branch chain walk (fallback)

### Find the PR below

The PR below is the open PR whose head branch is this PR's base branch, and whose head lives in the base repository.

- GraphQL: `repository.pullRequests(headRefName: $base, states: [OPEN])`. The arguments are `states`, `labels`, `headRefName`, `baseRefName`, `orderBy`, and paging. There is **no head owner argument** (schema introspection).
- REST: `GET /repos/{o}/{r}/pulls?state=open&head={owner}:{branch}`. `head` filters "by head user or head organization and branch name in the format of user:ref-name". Pass the base repo owner to exclude forks on the server. ([GitHub REST: list pull requests](https://docs.github.com/en/rest/pulls/pulls#list-pull-requests))
- If the base is the repository default branch, stop. Querying `headRefName: "main"` in `pytorch/pytorch` returns 14 open fork PRs. `?head=pytorch:main` returns 0.

### Find the PRs above

- GraphQL: `pullRequests(baseRefName: $head, states: [OPEN])`.
- REST: `GET /repos/{o}/{r}/pulls?state=open&base={branch}`.
- This can return more than one PR. Base chains are trees, not lines. tuicr must choose a policy (for example show siblings, or follow one branch).
- If this PR is from a fork (`isCrossRepository: true`), nothing can be above it. A base branch must be "an existing branch on the current repository". ([GitHub REST: update a pull request](https://docs.github.com/en/rest/pulls/pulls#update-a-pull-request)) A same-repo branch with the same name is a different branch.

### Fork collisions

- The base ref always lives in the base repository. So a valid PR below always has `isCrossRepository: false` (or `headRepositoryOwner` equal to the repo owner).
- A fork PR can sit above a same-repo PR by targeting its branch. GitHub's native stacks reject this. tuicr can show it, but it is an edge case.
- Filter GraphQL results on `isCrossRepository` client-side. Field descriptions: `isCrossRepository` "The head and base repositories are different", `headRepositoryOwner` "The owner of the repository associated with this pull request's head Ref".
- Same-repo collisions still happen. Old closed or merged PRs can reuse a branch name. Filter by `states: [OPEN]` for live rows.

### Call counts for a stack of five

GraphQL filter arguments cannot use values from an earlier field in the same query. So one query cannot walk a chain of unknown depth.

| Strategy | Calls for 5 PRs | Notes |
| --- | --- | --- |
| Native `stack.entries` | 1 | Includes merged PRs. github.com only. |
| Walk, REST, one direction per call | up to 8 sequential | One `head=` and one `base=` call per level. |
| Walk, GraphQL, `below` and `above` aliased in one query per round | up to 4 to 5 sequential | Rounds = the longer of the two directions, plus one. Each query cost 1 point. |
| List all open PRs, build the graph locally | ceil(open PRs / 100) | `coder/coder` has 405 open, so 5 pages. `pytorch/pytorch` has 4199 open, so 42 pages. Good for small repos only. |

Recommendation: first one GraphQL query that asks for the current PR's `stack` plus aliased `below` and `above` lookups. If `stack` is set, done. If not, keep walking with aliased rounds. On GHES, drop the `stack` selection (the field is absent from the schema).

Side note: tuicr's PR picker already lists open PRs with `headRefName` and `baseRefName` through `gh pr list`. Those rows can seed the graph for free, but the picker is filtered by `review-requested`, so it is incomplete.

## 3. Merged PRs for greyed-out rows (fallback path)

- If the merged PR's branch was **not** deleted, the PR above still has the old base. Add `MERGED` to the `below` lookup states. Same call count. Beware of old merged PRs that reused the branch name. Take the most recent `mergedAt`.
- If the branch **was** deleted, GitHub retargets the PR above. GitHub docs: delete the head branch of a merged PR, and GitHub finds the open PRs in the same repo that target it. GitHub then sets their base to the base of the merged PR. ([GitHub docs: merging a pull request](https://docs.github.com/en/enterprise-cloud@latest/pull-requests/collaborating-with-pull-requests/incorporating-changes-from-a-pull-request/merging-a-pull-request), [2020 changelog](https://github.blog/changelog/2020-05-19-pull-request-retargeting)) Many repos auto-delete head branches, so this is the common case.
- After a retarget, the old link survives only in the timeline. `timelineItems(itemTypes: [BASE_REF_CHANGED_EVENT])` gives `previousRefName` and `currentRefName`. Then look up `pullRequests(headRefName: previousRefName, states: [MERGED])`. That is two extra rounds per merged level. Observed on `easifem/base` #290 (Graphite): `previousRefName: "03-08-Updates_in_Reference_Tetrahedron"` to `currentRefName: "dev"`.
- Graphite merges create temporary `graphite-base/*` base branches during rebase. ([Graphite docs, llms-full.txt, "Automatic rebasing"](https://graphite.com/docs/llms-full.txt)) A chain walk can hit these names mid-merge.
- Cheaper alternative: read the tool's stack listing (section 4). tuicr already fetches PR comments in `gh pr view`.

Verdict: merged rows are free with native stacks. For base chains they are costly and unreliable. Suggestion: a first version shows merged rows only for native stacks and for stacks that a tool comment lists.

## 4. How stacking tools set bases and metadata

### Graphite

- Each PR's base is its parent branch. Observed on `easifem/base` #290, whose base was its parent's head until merge retargeted it to `dev`. Graphite tracks "the 'parent' of a given branch". ([Graphite docs, llms-full.txt](https://graphite.com/docs/llms-full.txt))
- Graphite adds a comment with links to the other PRs in the stack ([withgraphite/docs README](https://github.com/withgraphite/docs)). The comment is posted under the PR author's account, not a bot. Observed format, top of stack first:

  ```
  * **#292** <a href="https://app.graphite.dev/github/pr/easifem/base/292?...">…</a>
  * **#290** <a href=…>…</a> 👈
  * `main`

  This stack of pull requests is managed by Graphite. …
    <!-- Current dependencies on/for this PR: -->
  ```

  The comment keeps merged PRs in the list, so it can feed greyed-out rows. The format is undocumented. Treat it as a hint only.
- Graphite PRs are not native stacks unless linked (`stack: null` on `easifem/base` #290 and `opencollective/opencollective-api` #9906).

### spr (ejoffe/spr)

- Head branch: `{branchPrefix}/{githubBranch}/{commitID}`, default prefix `spr` ([`git/helpers.go`](https://github.com/ejoffe/spr/blob/master/git/helpers.go)).
- Base: the previous commit's spr branch, or the trunk for the bottom ([`github/githubclient/client.go`](https://github.com/ejoffe/spr/blob/master/github/githubclient/client.go)). So it is a plain base chain.
- The default `prTemplateType` is `stack` ([`config/config.go`](https://github.com/ejoffe/spr/blob/master/config/config.go)).
- This template adds a stack list to the end of the PR body. The list starts with a `---` line and `**Stack**:`. Then it has one `- #N` item per PR, top first. The current PR has ` ⬅` after it. Sources: [`template_stack/template.go`](https://github.com/ejoffe/spr/blob/master/github/template/template_stack/template.go), [`template/helpers.go`](https://github.com/ejoffe/spr/blob/master/github/template/helpers.go).

### spr (spacedentist/spr, formerly getcord/spr)

Three modes ([stacking modes](https://github.com/spacedentist/spr/blob/master/docs/user/stack.md), [how it works](https://github.com/spacedentist/spr/blob/master/docs/reference/how-it-works-stacks.md)):

- `base-branches` (default with squash merge): each PR targets a **synthetic base branch**. That branch is not another PR's head. A base-chain walk finds nothing.
- `chain` (default with merge commits): plain base chain.
- `github-stack`: chain plus a native GitHub stack.

### ghstack (pytorch)

Not in the ticket, but common. Base is `gh/{user}/{n}/base` and head is `gh/{user}/{n}/head`. These are synthetic, so base-chain walks find nothing. The PR body starts with `Stack from [ghstack](…) (oldest at bottom):` and a `* #N` list with `__->__` on the current PR. Observed on `pytorch/pytorch` #207321 and #207322.

### jj-pr-from-bookmarks (user's own tool)

Source: `~/.local/share/chezmoi/scripts/crates/jj-pr-from-bookmarks/src/lib.rs` and `src/jj.rs`.

- Base: the nearest ancestor bookmark, from the revset `(::{bm} ~ {bm}) & bookmarks()`. Applied with `create_pr(head, &base, …)` or `change_base`. So it is a plain base chain.
- PR lookup uses REST `head={owner}:{bookmark}`.
- It writes **no** stack metadata. The body is the `--body` value or the repo's PR template.

### jj itself

jj has no built-in PR creation. Third-party tools vary. GitHub's docs suggest `gh stack link` to turn jj branches into a native stack.

## Answers to the ticket points

1. **PR below**: open PR with `headRefName == this.baseRefName` and `isCrossRepository == false`. Stop at the default branch. Use REST `head=owner:branch`, or GraphQL with a client-side fork filter.
2. **PRs above**: open PRs with `baseRefName == this.headRefName`. Can be several. A fork PR has nothing above it.
3. **Calls for five**: 1 with a native stack. Otherwise about 4 to 5 sequential GraphQL rounds with aliased below and above lookups. No single GraphQL query can walk a chain of unknown depth.
4. **Forks**: fork head names collide often (`main`, `patch-1`). Filter on `isCrossRepository` or `headRepositoryOwner`. Forks cannot be below anything.
5. **Merged rows**: free in native stacks. Otherwise they need timeline `BaseRefChangedEvent` lookups (two extra rounds per level) or parsing tool metadata.
6. **Tools**: Graphite, ejoffe/spr, spr `chain` mode, and jj-pr-from-bookmarks all chain by base. spacedentist/spr default mode and ghstack use synthetic bases. Graphite writes a stack comment. ejoffe/spr and ghstack write a stack list in the body. jj-pr-from-bookmarks writes nothing.
