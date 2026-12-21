---
name: release
description: Cut a new launcher release via gh release create, with notes drafted from the commits since the last tag, after bumping the workspace version. Use when the user asks to release, cut a release, ship a new version, or publish a new tag.
---

# Releasing launcher

A release is a tag and its notes; there are no binaries yet, so users build the tag from source
(`docs/installation.md`). Publishing it triggers `.github/workflows/docs.yml` on
`release: published`, which publishes the docs site: the site describes the latest release, so
whatever `docs/` says on the tagged commit goes live. `gh release create <tag>` creates the tag
itself, so don't `git tag` or `git push` a tag first.

`scripts/bundle` takes the app's version (`CFBundleShortVersionString`) from `version` under
`[workspace.package]` in `Cargo.toml`, not from the tag, so the tag must match it.

The release's docs run deploys from the tag, so the `github-pages` environment needs a `v*` tag
rule beside its `main` branch rule, or the publish job is refused. Check it's there
(`gh api 'repos/{owner}/{repo}/environments/github-pages/deployment-branch-policies'`); if not,
stop: the user adds it.

## Steps

1. **Confirm the working tree is clean, on `main`, and up to date with `origin/main`**
   (`git status -sb`), and that CI passed on `HEAD`
   (`gh run list --workflow=ci.yml --branch main --limit 1 --json headSha,conclusion`). Then run
   the checks:
   ```sh
   cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
   ```

2. **Find the last release tag and the commits since it:**
   ```sh
   git tag --sort=-v:refname | head -1
   git log <last-tag>..HEAD --oneline
   ```
   Versions are plain `vX.Y.Z`. Bump the patch for a normal release; ask before bumping minor or
   major.

   With no tag yet, this is the first release: ask for the starting version (`v0.1.0` matches
   `Cargo.toml`), and write notes summarising what Launcher does rather than a changelog.

3. **Check the docs describe `HEAD`.** They go live with the release, so a page a commit since the
   last tag made wrong ships wrong. `scripts/docs` must pass with no warnings.

4. **Bump the version, unless `Cargo.toml` already has it.** Change `version` under
   `[workspace.package]`, run `cargo check` to update `Cargo.lock`, and land both through a pull
   request (the `pr` skill), never a commit on `main`. Once it merges, pull `main` and release
   from there.

5. **Draft release notes from the commits and their diffs**, not just their subjects. Read them
   (`git show <sha>`) and group what a user would notice under `### Added`, `### Changed` and
   `### Fixed`, skipping internal refactors unless they're the whole release. Call out settings
   the new version renames or rejects, since a config file that worked before then fails to load.

6. **Create the release** at `HEAD`, after showing the user the notes and getting a go-ahead: it
   publishes a tag and the docs site.
   ```sh
   gh release create vX.Y.Z --title "vX.Y.Z" --notes "$(cat <<'EOF'
   ### Added
   - ...
   EOF
   )" --target "$(git rev-parse HEAD)"
   ```

7. **Check the docs workflow started:**
   ```sh
   gh run list --workflow=docs.yml --event release --limit 1 --json databaseId,status,url
   ```
   Give the user the run's URL; if it fails, the release stands but the site still shows the
   previous one.

## Notes

- Fix notes with `gh release edit vX.Y.Z --notes '...'`; editing doesn't retrigger the workflow.
- To fix a docs page between releases, run the docs workflow by hand on a branch or tag with the
  fix (`docs/contributing/writing-docs.md`).
