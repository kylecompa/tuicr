#!/usr/bin/env python3
# `Tab` moves focus into the stack box, `j`/`k` move its cursor, and `Enter` opens the entry under the cursor.
# Issue #7.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for(r"Stack · 1 of 3").expect(r"A high1\.txt")
    tui.keys("Tab")  # the diff has focus at start; no commit pane or comments, so Tab reaches the stack box
    tui.keys("j", "j", "k", "j", "Enter").wait_for(r"Stack · 3 of 3").expect(r"A low\.txt")
    tui.quit()
