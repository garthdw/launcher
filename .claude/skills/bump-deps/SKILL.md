---
name: bump-deps
description: Upgrade Launcher's Rust toolchain, crates (UniFFI included), GitHub Actions and the docs site's tools, report what changed upstream, check memory against the budget, verify in the real app, and open a PR. Use for /bump-deps or any request to bump, upgrade or update dependencies or the toolchain in this repo.
---

# Bump dependencies

Run these phases in order, and keep the user posted after each one.

Dependabot opens weekly PRs for GitHub Actions only (`.github/dependabot.yml`). List the open ones first (`gh pr list --author app/dependabot`), and close any still open once the bump merges.

## 1. Start

- Require a clean tree. `git fetch origin`, then branch from `origin/HEAD` as `deps/YYYY-MM-DD`.
- Record the current versions: `rust-toolchain.toml`, `[workspace.dependencies]` and the docs site's tools.
- Run `scripts/measure` now, on `main`, to compare with the bump side by side in the same session.

## 2. Bump

Each bullet is its own logical change; phase 5 gives the commit order.

- **Toolchain.** Set `rust-toolchain.toml`'s `channel` to the latest stable release (`rustup check` shows it). Fix new clippy lints in their own commit.
- **Crates.** Raise each version in `[workspace.dependencies]` to its latest release (`cargo info <crate>` shows it), then `cargo update`. Read a new release's dependencies (`cargo info <crate>@<version>`) when versions must move together, and check `cargo tree -d -e normal` for new duplicates.
- **UniFFI.** `crates/uniffi-bindgen` takes `uniffi` from the workspace, so the bindgen CLI moves with the library. After a `uniffi` bump, `scripts/bundle` regenerates the Swift bindings: build and test the Swift shell against them, and follow UniFFI's changelog for changes to generated Swift names.
- **GitHub Actions.** Update every `uses:` in `.github/` to its latest release, pinned by full commit SHA with a `# vX.Y.Z` comment (`gh api repos/OWNER/REPO/releases/latest`, then `gh api repos/OWNER/REPO/commits/TAG --jq .sha`).
- **Docs site.**
  - Hugo in `.github/actions/install-hugo/action.yml`, with its SHA-256 from the release's checksums file.
  - The Hextra module: `hugo mod get -u github.com/imfing/hextra` in `docs-site/`.
  - Mermaid, in two places that must agree on the major version. `scripts/docs` checks diagrams with `@mermaid-js/mermaid-cli@X`: take its latest (`npm view @mermaid-js/mermaid-cli version`) and read which Mermaid it bundles (`npm view @mermaid-js/mermaid-cli@X dependencies.mermaid`). Set `base` under `[params.mermaid]` in `docs-site/hugo.toml` to the newest release of that major (`npm view 'mermaid@^MAJOR' version`), not Mermaid's latest.
  - Leave the `go` line in `docs-site/go.mod` at Hextra's own minimum: Hugo only uses Go to fetch the module.

The macOS target (`platforms` in `macos/Package.swift`, `LSMinimumSystemVersion` in `scripts/bundle`, `MACOSX_DEPLOYMENT_TARGET` in `.cargo/config.toml`) isn't a dependency: leave it unless the user asks.

Fix what breaks, following the changelogs.

## 3. Report

For each dependency that moved a minor version or more, read its changelog or diff its source between the two versions, then report:

1. **Breaking for us:** changed or removed APIs Launcher uses, with the call sites (`rg`, `sem find`).
2. **Behaviour changes** that can change results, matching or what the panel shows while still compiling.
3. **New capabilities** Launcher could use: name the API, where it would go, and roughly how big the change is.

Ask with the question tool which new capabilities to take on. Implement them after the bump is committed, as their own commits or issues.

## 4. Verify

- `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`, then `scripts/bundle` and `swift test --package-path macos`, and `scripts/docs` if the docs site's tools moved.
- `scripts/measure` on the branch, side by side with phase 1's run. A dependency can grow memory on its own: record both in the PR, and raise the budget only if the user agrees.
- Run the real app with the `drive-app` skill: summon the panel, a calculation, an app search and a window move. Say what couldn't be checked.

## 5. Commit and open a PR

In order, each commit focused on one change, with the old and new versions in its body:

1. Toolchain and crates, with the fixes they need.
2. UniFFI, with the Swift changes it forced.
3. GitHub Actions.
4. The docs site's tools.

Open the PR through the `pr` skill, listing the version changes (old → new), the memory figures, and anything that changed in behaviour. Then ask whether any capability from phase 3 should become an issue.
