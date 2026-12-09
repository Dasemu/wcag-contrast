# WCAG contrast

## Overview
A FigCraft panel plug-in (WebAssembly) that checks the WCAG 2.x contrast of selected text layers. Rust `cdylib` using `craft-guest`; manifest in `craft-plugin.toml`. It only reads the document.

## Commands
- Test: `cargo test --locked`
- Lint: `cargo clippy --locked --all-targets -- -D warnings`
- Build: `cargo build --locked --release --target wasm32-unknown-unknown` (needs `rustup target add wasm32-unknown-unknown`), then copy `target/wasm32-unknown-unknown/release/wcag_contrast.wasm` to the repo root
- Check and pack (needs the `craft-ext` tool from the Craft platform repo): `craft-ext check .`, `craft-ext pack .`

## Conventions
- Everything in the repo is English. No new dependencies without asking.
- The version lives in `Cargo.toml` (bumped by CI only); `craft-plugin.toml` is stamped with the tag version when the package is built.

## Git workflow

```
feat/* ─┐
fix/*  ─┴─► development ──(release PR)──► main
                            hotfix/* ───► main
```

- `main` holds released code; `development` is the integration branch and the default branch.
  Both are protected: no deletion, no force push, no direct commits. Changes land only through
  PRs with green CI.
- New work: branch from `development` as `feat/<topic>` or `fix/<topic>` and open the PR against
  `development`. This also applies to Claude Code worktrees and cloud sessions: never use
  `claude/*` or other prefixes, and never target `main` from a feature branch.
- Urgent production fix: branch from `main` as `hotfix/<topic>` and open the PR against `main`.
  CI merges `main` back into `development` afterwards.
- Release: PR from `development` to `main`, merged with a merge commit (no squash or rebase).
- Head branches are deleted automatically after the merge.
- CI (`.github/workflows/ci.yml`, job `ci`) runs lint, tests and build on every push to every
  branch and on every PR. It must pass before merging.
- Versioning is automatic (`.github/workflows/version.yml`), `X.Y.Z` starting at `1.0.0`:
  a merge into `development` bumps Z; `development` → `main` bumps Y and resets Z; `hotfix/*` →
  `main` bumps Z. Every bump on `main` is tagged `vX.Y.Z`. X is only bumped by hand, in a PR that
  edits the files listed in `.github/version-files`. Never change the version otherwise, and leave
  `version-bot` commits alone.
- Packages: `.github/workflows/release.yml` builds the `.craftplugin` package on every `vX.Y.Z` tag (every merge into `main`) and attaches it to the release.
