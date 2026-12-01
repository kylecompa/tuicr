#!/usr/bin/env python3
# The stack box under the files box draws a jj bookmark stack like `jj log`: the top first, `side` in a side lane
# closed by `├─╯` above its parent `low`, and a trunk row at the bottom. `◉` marks the open entry. Issue #6.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for(r"Stack · 1 of 3")
    tui.expect(r"│◉ high").expect(r"││ ○ side").expect(r"│├─╯").expect(r"│○ low").expect(r"│◆ trunk\(\)")
    tui.quit()
