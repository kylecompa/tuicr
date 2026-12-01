#!/usr/bin/env python3
# A bookmark segment's session follows the bookmark, not its commit IDs. A comment on `low` survives a rewrite of the
# stack (new commit IDs, same content): reopening the stack seeds the new session from the old one. Issue #9.
from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    s.use_jj()
    repo = repos.jj_stack_repo(s.dir / "repo")
    tui = s.start("--stack", "low", cwd=repo)
    tui.wait_for(r"A low\.txt").cursor_on("1 ▌ low line").comment("note on low")
    tui.quit()
    repos.run(repo, "jj", "--quiet", "describe", "low", "-m", "low, reworded")  # rewrites low and everything above it
    again = s.start("--stack", "low", cwd=repo, keep=True)
    again.wait_for(r"A low\.txt").expect("note on low")
    again.quit()
