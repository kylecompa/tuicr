#!/usr/bin/env python3
# `<leader>]` opens the next stack entry, one row down toward the base, and `<leader>[` the previous one. Moving
# saves the review: a comment on `high` is still there after a round trip. The header names the open entry. Issue #7.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for(r"Stack · 1 of 3").expect(r"A high1\.txt")
    tui.cursor_on("1 ▌ high1 line").comment("note on high")
    tui.type(";]").wait_for(r"Stack · 2 of 3").expect(r"A side\.txt").reject(r"high1\.txt").expect(r"jj:side ")
    tui.type(";]").wait_for(r"Stack · 3 of 3").expect(r"A low\.txt")
    tui.type(";[").wait_for(r"Stack · 2 of 3")
    tui.type(";[").wait_for(r"Stack · 1 of 3").expect(r"A high1\.txt").expect("note on high")
    tui.quit()
