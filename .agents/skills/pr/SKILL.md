---
name: pr
description: Open or update pull requests in launcher, with screenshots of visible changes. Covers what the body says, capturing the panel and attaching images with `gh`, and follow-up commits to a PR that may have merged. Use before any `gh pr create` or `gh pr edit`, or when asked to add screenshots to a PR.
---

# Pull requests

## Body

Write it to a file in the scratchpad and pass `--body-file`:

- What changes for the user, in a sentence or two, then bullets for the details. `Closes #N.` first if it settles an issue.
- `### Screenshots` for a visible change (below).
- `**Memory:**` with what `scripts/measure` showed, for a change that adds a dependency or keeps state.
- `**Checked:**` what was run in the real app, and `**Not checked:**` what wasn't.

## Screenshots

A PR that changes what the app draws (the panel, rows, details, icons, the menu bar item) gets a `### Screenshots` section. One that only changes results' text, behaviour or internals gets none, unless it adds a kind of result worth showing.

1. Run the app and get the panel into the state to show, with the `drive-app` skill.
2. `scripts/shot "$scratchpad/after.png"` saves only the panel. Never attach a capture of the whole screen or a crop of one. For anything outside the panel, such as the menu bar item, capture its rectangle with `screencapture -x -R x,y,width,height`.
   For the app icon, draw `NSWorkspace.shared.icon(forFile:)` of the bundled app to a PNG. Show what the built app draws, never the source image: the build can drop an asset without failing.
3. Read every image before attaching it. The repository is public and an uploaded image can't be reliably taken back: no tokens, private app names, searches or account details. Use a neutral query, and an empty `LAUNCHER_CONFIG_DIR` to leave out the user's settings and frecency.

For a change to something already there, show before and after: take the first shot before changing the code, or from a build of `main` in another worktree. For a flow through several states, attach a still of each. Show both light and dark only when the change treats them differently.

Keep images in the scratchpad, never the repo. Reference them in the body by a path relative to the body file, with alt text, and pass each to `--attach`; `gh` uploads them and rewrites the references:

```markdown
### Screenshots
| Before | After |
|---|---|
| ![Rows without icons](./before.png) | ![Rows with icons](./after.png) |
```

```sh
gh pr create --title "Show icons in rows" --body-file "$scratchpad/body.md" --attach "$scratchpad/before.png" --attach "$scratchpad/after.png"
```

To add them to an open PR, put its current body (`gh pr view N --json body --jq .body`) in the file, add the section, and use `gh pr edit N` with the same flags. Then read the body back and check that no `./` image paths are left. If some uploads fail, `gh` exits non-zero but still creates the PR: attach the rest with `gh pr edit`, don't create it again.

## Follow-up commits

Before pushing to an open PR's branch, check `gh pr view N --json state`: pushing to a merged PR's branch recreates it with commits no PR will merge. If it has merged, branch from the latest `origin/main` and open a new PR. Never force-push or amend a pushed commit.
