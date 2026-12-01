#!/usr/bin/env python3
# `:e` in a jj stack review finds the stack again and opens the open entry at its new head: after `high` gets a new
# file, the review shows it, and the comment made before carries over. Issue #13.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for(r"Stack · 1 of 3").cursor_on("1 ▌ high1 line").comment("note on high")
    (repo / "high3.txt").write_text("high3 line\n")
    repos.run(repo, "jj", "--quiet", "squash", "--into", "high", "-u")  # rewrites high with the new file
    tui.cmd("e").wait_for(r"A high3\.txt").expect(r"◉ high +0/3 1c").expect("note on high")
    tui.quit()
