## Summary

<!-- Briefly describe what this PR changes and why. -->

## Verification

<!-- List the exact checks you ran (and note anything NOT RUN, such as live GPU or desktop tray suites). -->

- [ ] `python -B tools/test.py` passes (fmt, clippy `-D warnings`, Rust tests, zero-GUI CLI check, version check, offline suites)
- [ ] `git diff --check` is clean
- [ ] Optional Windows desktop/tray (`--desktop --tray --lifetime`) or OpenCode (`--opencode`) suites run if relevant

## Checklist

- [ ] No vendor/model/platform hardcoding added to generic core, ops, CLI, or UI crates
- [ ] No GUI/tray dependencies added to `modelrelay-cli`
- [ ] No prompts, responses, tool arguments, permits, or credentials written to logs or diagnostics
- [ ] Relevant living docs under `docs/` and a `docs/changelog.d/<slug>.<category>.md` fragment added (if user-visible; do not edit `CHANGELOG.md` directly)
- [ ] Contributions are submitted under the dual `MIT OR Apache-2.0` license
