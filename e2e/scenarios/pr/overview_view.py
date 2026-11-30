#!/usr/bin/env python3
# `;o` (or `:overview`) opens the full-screen PR overview: title, status, CI checks, rendered description and
# conversation comments. Tab/Shift-Tab select media, `o` opens the selected one in the browser, q/Esc close.
from e2e import Scenario, scenario

IMAGE = "https://github.com/user-attachments/assets/1111-aaaa"
VIDEO = "https://github.com/user-attachments/assets/2222-bbbb"


@scenario
def main(s: Scenario) -> None:
    opener = s.fake_opener()
    s.fake_clipboard()
    tui = s.pr_open("markdown_body")
    tui.expect("PR #1 Add greeting and tweak README")
    tui.keys(";o").wait_for("PR #1 Overview")
    tui.expect("Adds a greet function").expect("✓ build").expect("Looks good").expect(r"\[image: login screen\]")
    tui.reject("README.md")  # the diff is hidden behind the overview
    # Tab selects the first media item, Tab again the next, Shift-Tab goes back
    tui.keys("Tab").wait_for(r"▶ \[image: login screen\]")
    tui.keys("Tab").wait_for(r"▶ \[video: 2222-bbbb\]")
    tui.keys("BTab").wait_for(r"▶ \[image: login screen\]")
    tui.keys("o")
    assert opener.urls() == [IMAGE], opener.urls()
    tui.keys("q").wait_gone("PR #1 Overview").wait_for("README.md")
    # :overview opens it too; Esc closes
    tui.cmd("overview").wait_for("PR #1 Overview")
    tui.keys("Escape").wait_gone("PR #1 Overview")
    tui.quit()
