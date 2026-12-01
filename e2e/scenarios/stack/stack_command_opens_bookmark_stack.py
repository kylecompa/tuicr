#!/usr/bin/env python3
# `:stack <bookmark>` turns any jj review into a stack review: it finds the stack that holds the bookmark and opens
# that bookmark's entry. Issue #8.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("-r", "low", cwd=repo)
    tui.wait_for(r"A low\.txt").reject(r"Stack · ")
    tui.cmd("stack side").wait_for(r"Stack · 2 of 3").expect(r"A side\.txt")
    tui.quit()
