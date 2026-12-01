#!/usr/bin/env python3
# `tuicr --stack` in a jj repo opens the bookmark stack around @. The working copy is empty above `high`, so `high`
# opens: one cumulative diff of both its commits against `low`, with no commit pane. Issue #5.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for("Files · 0/2").expect(r"A high1\.txt").expect(r"A high2\.txt")
    tui.reject(r"low\.txt").reject(" Commits ")
    tui.quit()
