#!/usr/bin/env python3
# `:clip stack` exports the whole stack as one document: a `##` section per entry that has comments, base first,
# numbered 1 to N across sections. Entries with no comments are left out. Issue #14.
from e2e import TUICR_BIN, Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    out = s.dir / "stdout.txt"
    out.unlink(missing_ok=True)
    cmd = f"exec '{TUICR_BIN}' --no-update-check --stack --stdout >'{out}'"
    tui = s.start_cmd(["sh", "-c", cmd], cwd=repo)
    tui.wait_for(r"Stack · 1 of 3").cursor_on("1 ▌ high1 line").comment("note on high")
    tui.type(";]").type(";]").wait_for(r"Stack · 3 of 3").cursor_on("1 ▌ low line").comment("note on low")
    tui.cmd("clip stack").wait_exit()
    text = out.read_text()
    low, high = text.find("## Bookmark low (on trunk"), text.find("## Bookmark high (on low")
    assert 0 <= low < high, text
    assert "1. `low.txt:1` - note on low" in text[low:high], text
    assert "2. `high1.txt:1` - note on high" in text[high:], text
    assert "Bookmark side" not in text, text
