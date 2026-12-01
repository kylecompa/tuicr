#!/usr/bin/env python3
# `tuicr --stack <bookmark>` opens the jj stack that holds that bookmark, at that bookmark's segment. Issue #5.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", "low", cwd=repo)
    # A one-commit entry also lists its "Commit Message" pseudo-file.
    tui.wait_for("Files · 0/2").expect(r"A low\.txt").reject(r"high1\.txt").reject(" Commits ")
    tui.quit()
