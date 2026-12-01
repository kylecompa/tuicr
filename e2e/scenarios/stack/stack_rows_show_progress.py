#!/usr/bin/env python3
# Each stack row shows review progress: reviewed files out of the entry's total, and its comment count. The open
# entry's row updates as you review, and other rows read their saved sessions. Issue #10.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for(r"Stack · 1 of 3").wait_for(r"◉ high +0/2")
    tui.cursor_on("1 ▌ high1 line").comment("note on high")
    tui.keys("r").wait_for(r"◉ high +1/2 1c")
    tui.type(";]").wait_for(r"Stack · 2 of 3").expect(r"○ high +1/2 1c").expect(r"◉ side +0/1")
    tui.quit()
