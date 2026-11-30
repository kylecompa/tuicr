#!/usr/bin/env python3
# PR description and PR conversation comments render their markdown (headings without `#`, bullets, task boxes,
# image placeholders, tables). `;m` and `:set markdown!` switch every block to the raw source and back.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    tui = s.pr_open("markdown_body")
    tui.expect("PR #1 Add greeting and tweak README")
    # rendered: markers are gone, structure is drawn
    tui.expect("Summary").reject("## Summary").reject(r"\*\*greet\*\*")
    tui.expect("• first point").expect(r"☑ tested locally")
    tui.expect(r"\[image: login screen\]").reject(r"!\[login screen\]")
    tui.expect(r"│ Key\s+│ Value\s+│").expect(r"│ mode\s+│ rendered │")
    tui.expect("Looks good").reject("### Looks good").expect(r"• nit: rename x")
    # ;m shows the raw markdown everywhere
    tui.keys(";m").wait_for("## Summary")
    tui.expect(r"\*\*greet\*\*").expect(r"!\[login screen\]").expect("### Looks good")
    tui.reject(r"\[image: login screen\]")
    # :set markdown! renders it again
    tui.cmd("set markdown!").wait_gone("## Summary").wait_for(r"\[image: login screen\]")
    tui.quit()
