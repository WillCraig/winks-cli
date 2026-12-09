# winks-cli

## Versioning (hard rule)

**Versioning (hard rule)**

Will's rule: the version goes up with every push to the default branch (`main`), so any build shows exactly which point on `main` it is, like `0.0.257` or `1.2.62`. No more runs of TestFlight builds that all say `1.0.0 (x)`.

1. **Format.** The version is `MAJOR.MINOR.PATCH`, always three numbers (so `1.0`, not `1.0.0`, is not allowed).
2. **PATCH follows `main`.** Each squash merge, merge commit or direct push to the default branch adds 1 to `PATCH`. Side-branch commits don't count until they land. To work it out:
   - Use first-parent commit counts on the default branch: `count(c)` is the number of first-parent commits from the root through commit `c`.
   - Pick a baseline commit `B`, the commit where the current `MAJOR.MINOR` line started, and its starting `PATCH`. If a release tag marks that line, `B` is the tagged commit and the starting `PATCH` is the tag's. With no such tag, `B` is the root commit with starting `PATCH` 1, so the root commit is `MAJOR.MINOR.1`.
   - `PATCH(c) = starting PATCH + count(c) - count(B)`.
3. **MINOR and MAJOR are deliberate.** Only Will bumps them. A MINOR or MAJOR bump makes that commit the new baseline. `PATCH` starts again from 0 there (or from another starting value Will picks) and climbs again from there. `PATCH` never resets otherwise.
4. **Never go backwards.** A new version must be higher than every version already released or uploaded (Apple and most package managers reject lower ones). Don't move a `1.x` app to `0.0.x`; keep its current `MAJOR.MINOR` and let `PATCH` climb.
5. **Nobody bumps by hand.** `PATCH` is calculated from git when a build runs, never typed into a PR:
   - `PATCH` uses the baseline formula in point 2.
   - One checked-in version file per repo records `MAJOR.MINOR` and the baseline commit (for example `Config/Version.xcconfig`, `package.json`, `Cargo.toml`, or a small `VERSION` file). It changes only on a deliberate MINOR or MAJOR bump.
   - Apps, CLIs, `--version`, packages and release notes take their version from that calculation, not from a hardcoded string.
   - Hand-bumped PRs are out because two open PRs would both claim the same next `PATCH`, and the second to merge would collide.
6. **Apple build number (`CFBundleVersion`).** It is derived from `main`: the first-parent commit count of the commit being built. It only goes up, it is never reused, and it doesn't reset on a MINOR or MAJOR bump. Each TestFlight upload then matches exactly one commit on `main`. Don't take it from App Store Connect's "latest build + 1" or from `GITHUB_RUN_NUMBER`. If the same commit has to be uploaded again, use a dotted suffix (`123.1`) rather than a new unrelated number.
7. **Enforcement without extra Actions minutes.** Add a step to the CI workflow the repo already runs instead of adding a workflow. The step:
   - calculates the version from git and fails if any checked-in version string or built product disagrees with it, or if a version isn't `X.Y.Z`;
   - fails a PR that changes `MAJOR.MINOR` or the baseline without saying it is a deliberate bump (for example a `version-bump` label or a line in the PR body);
   - uses Bun, not Node, for any script logic, and checks out full history (`fetch-depth: 0`) because a shallow clone gives the wrong count.
8. **Tags.** Every commit on the default branch gets an annotated tag `vX.Y.Z` that matches its version. Push the tag from a workflow that already runs on pushes to the default branch (for TestFlight repos, the existing upload workflow). If pushing a `v*` tag starts a release or publish workflow in that repo, switch that workflow to `workflow_dispatch`, or ask Will before turning on per-commit tags.
9. **Agents.** Every agent follows this rule. It goes in `AGENTS.md` and in any other agent rules files in the repo (`CLAUDE.md`, `.cursor/rules/`, `.claude/agents/`). Releasing docs that say otherwise are updated to match.
