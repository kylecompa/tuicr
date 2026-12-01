#!/usr/bin/env python3
# Picking another PR of the stack opens it as a whole review: its full diff, with the commit pane hidden although it
# has two commits, and the stack box still showing the stack with the new PR open. Issue #12.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    tui = s.pr_open("pr_stack")
    tui.wait_for(r"Stack · 4 of 4")
    tui.keys("S").wait_for(r"Stack entries").keys("k", "k", "k", "Enter")  # rows: #2, #3, #5, #1 (open)
    tui.wait_for(r"A loud\.rs").wait_for(r"Stack · 1 of 4").expect(r"│◉ #2")
    tui.reject(r"greet\.rs").reject(" Commits ")
    tui.quit()
