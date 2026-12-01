# tuicr

tuicr is a terminal tool for code review. It reviews local changes and forge pull requests, and sends comments to an agent or to the forge.

## Language

### Stacks

**Stack**:
A tree of stack entries. Each entry builds on one parent entry, or on trunk, and can have several children. A root entry builds on trunk and lands first.
_Avoid_: Chain, train, series

**Stack entry**:
One step in a stack. Each stack entry is its own review, with its own session, comments and export or submit.
_Avoid_: Layer, level, step

**Stack source**:
Where tuicr finds a stack. The two sources are local jj bookmarks and forge pull requests that chain by base branch.

**Bookmark segment**:
The stack entry for one jj bookmark: the commits after the bookmark below it, up to and including this bookmark, reviewed as one cumulative diff against that lower bookmark.
_Avoid_: Bookmark diff, branch slice

**PR stack**:
A stack whose entries are forge pull requests, where each pull request's base branch is the head branch of its parent pull request. GitHub's own stacked pull requests also fit this, but tuicr does not read them as a separate kind.
_Avoid_: PR chain, dependent PRs
