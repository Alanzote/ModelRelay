# Changelog Fragments (`docs/changelog.d/`)

To prevent merge conflicts across parallel pull requests, do **not** edit `CHANGELOG.md` directly in feature or fix PRs.

## Adding an entry in a PR

For any user-visible change, add one small Markdown file in this directory named:

```text
docs/changelog.d/<slug>.<category>.md
```

- `<slug>`: lowercase ASCII (`a-z`, `0-9`, `-`, `_`, `.`), e.g. `mcp-reparse-fallback`
- `<category>`: one of `added`, `changed`, `deprecated`, `removed`, `fixed`, `security`
- Content: one concise Markdown bullet (starting with `- `), e.g.:

```markdown
- **MCP workflow:** Handle non-symlink Windows reparse points via `FSCTL_GET_REPARSE_POINT`.
```

Internal-only PRs (`docs`, `chore`, `test`, `ci`) do not need a fragment. Fragment naming and non-emptiness are checked automatically by `python -B tools/version.py check` (run by `tools/test.py`).

## Release roll-up & cleanup

When cutting a release, roll all fragments (and any existing `[Unreleased]` items) into `CHANGELOG.md` and automatically remove the consumed fragment files:

```bash
# Preview the generated release section and files to delete
python -B tools/version.py changelog 0.1.2 --dry-run

# Roll up into CHANGELOG.md and delete consumed fragments from docs/changelog.d/
python -B tools/version.py changelog 0.1.2
```

`tools/package_release.py` refuses to package a release if any unconsumed fragment files remain in `docs/changelog.d/`.
