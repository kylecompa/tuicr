#!/usr/bin/env python3
# Opening a GitHub PR that belongs to a stack (base-branch chain) shows the whole stack in the stack box, with CI
# marks. Fork PR #4 reuses the head name `feature/greet` but is never a parent, so it is not in the stack, while #5
# (based on the same-repo `feature/greet`) is. Issue #11.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    tui = s.pr_open("pr_stack")
    tui.wait_for(r"Stack · 4 of 4")
    tui.expect(r"│○ #2 .*✗").expect(r"││ ○ #3 .*◌").expect(r"││ ○ #5").expect(r"│◉ #1 .*✓").expect(r"◆ main")
    tui.reject(r"#4\b")
    tui.quit()
