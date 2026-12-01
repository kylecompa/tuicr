#!/usr/bin/env python3
# `<leader>t` and `:set stack!` hide and show the stack box. Issue #6.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for(r"Stack · 1 of 3")
    tui.type(";t").wait_gone(r"Stack · ")
    tui.type(";t").wait_for(r"Stack · 1 of 3")
    tui.cmd("set stack!").wait_gone(r"Stack · ")
    tui.quit()
