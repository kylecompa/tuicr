#!/usr/bin/env python3
# `S` and `:stack` open the stack picker: one row per entry, with its title. `j` and `Enter` open the picked entry;
# `Esc` closes the picker. Issue #8.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", cwd=repo)
    tui.wait_for(r"Stack · 1 of 3")
    tui.keys("S").wait_for(r"Stack entries").expect(r"high +high2").expect(r"side +side").expect(r"low +low")
    tui.keys("j", "j", "Enter").wait_gone(r"Stack entries").wait_for(r"Stack · 3 of 3").expect(r"A low\.txt")
    tui.cmd("stack").wait_for(r"Stack entries").keys("Escape").wait_gone(r"Stack entries")
    tui.quit()
