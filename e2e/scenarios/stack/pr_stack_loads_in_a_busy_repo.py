#!/usr/bin/env python3
# In a busy repo, github.com answers a `gh pr list` that asks for every open PR's checks with HTTP 502. The stack
# source lists only branch names, then fetches checks and file counts for the stack's own PRs, so the stack box still
# shows with its CI marks. Issue #11.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    tui = s.pr_open("pr_stack", env={"E2E_LIST_HEAVY_502": "1"})
    tui.wait_for(r"Stack · 4 of 4")
    tui.expect(r"│○ #2 .*✗").expect(r"││ ○ #3 .*◌").expect(r"│◉ #1 .*✓")
    tui.reject(r"502")
    tui.quit()
