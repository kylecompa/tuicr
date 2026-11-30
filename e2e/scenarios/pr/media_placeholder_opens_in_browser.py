#!/usr/bin/env python3
# Enter on an `[image: …]` or `[video: …]` placeholder in the PR description opens the media's URL in the browser
# (`open`/`xdg-open`) and copies the URL to the clipboard. A bare GitHub attachment URL on its own line is a video.
from e2e import Scenario, scenario

IMAGE = "https://github.com/user-attachments/assets/1111-aaaa"
VIDEO = "https://github.com/user-attachments/assets/2222-bbbb"


@scenario
def main(s: Scenario) -> None:
    opener = s.fake_opener()
    clipboard = s.fake_clipboard()
    tui = s.pr_open("markdown_body")
    tui.expect(r"\[video: 2222-bbbb\]").reject("https://github.com/user-attachments")
    tui.cursor_on(r"\[image: login screen\]").keys("Enter")
    assert opener.urls() == [IMAGE], opener.urls()
    assert clipboard.text() == IMAGE, clipboard.text()
    tui.wait_for("Opened image in browser")
    tui.cursor_on(r"\[video: 2222-bbbb\]").keys("Enter")
    assert opener.urls(2) == [IMAGE, VIDEO], opener.urls(2)
    tui.wait_for("Opened video in browser")
    tui.quit()
