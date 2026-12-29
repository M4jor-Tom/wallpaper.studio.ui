# wallpaper.studio.ui

Guidance for any coding agent working in this repository. `CLAUDE.md` is a
symlink to this file; `README.md` covers the editor and moving the generator pin.

`wallpaper-studio-ui` is a browser editor for `wallpaper-studio-svg` configs:
one binary serving one page on 127.0.0.1, with htmx and the stylesheet compiled
in and the generator linked as a library.

## Architecture

- The posted form is the config: every control's `name` is its dotted path
  (`background.trihex.motion`), and `cfg::build` walks `schema::FIELDS` to turn
  those pairs into the JSON the generator parses. Nothing sits between them.
- `src/schema.rs` lists the fields, their kinds and the gates that make them
  visible. Its tests walk the generator's protobuf descriptor, so a schema
  change there fails here until `FIELDS` follows.
- `src/page.rs` resolves every control to exactly what `templates/` print; a
  template branches on a variant and never computes.
- Patch Bay uses the same `wallpaper-bind` revision as `wallpaper-play` for
  cables, mapping validation and evaluation. `main.rs` builds `Samples` from
  the form only; Clippy forbids the live `Sampler`. `bindings.rs` checks
  Design targets and rounds integer fields after evaluation. `effects.rs`
  decides whether a target can have an effect.
- `reactive.rs` declares visual signals in `.reactive.svg`
  (`urn:wallpaper-play:signals:3`) and puts sources in a matching version 1
  `.reactive.json`. Its limits mirror `wallpaper-play`'s. `main.rs` stages
  both files and publishes the mapping before the selectable SVG.
  `project.rs` holds browser drafts and the legacy project import.
- `main.rs` is the HTTP boundary: loopback only, `Host` checked on every
  request, `Origin` and a per-process token on every POST, bodies capped.
  Exports go to `$XDG_DOWNLOAD_DIR` or `~/Downloads` and never overwrite.

## Shared mechanisms

- `.harnesses/` holds the hooks and the reviewer any harness can use;
  `.claude/` and `.pi/` wire them into Claude Code and pi. Before merging a
  change to `src/main.rs` or `src/reactive.rs`, follow the review in
  `.harnesses/agents/http-reviewer.md`.
- `.harnesses/hooks/format.sh <file>` formats a Rust file the way `make check`
  expects. Call it after an edit when your harness has no hook for that.
- Every tool comes from the flake's dev shell: run the commands below as
  `nix develop --command make verify`, and one test as
  `nix develop --command cargo test <name>`. On Linux, `make verify` includes
  `make browser` (Playwright with headless Chromium).

<!-- bootstrap:begin (managed block: rerun /bootstrap to update) -->
## Commands

```bash
make verify        # the gate: format check, lint, types, tests, mutation on the diff, build
make check         # format check, lint, types (fast)
make test
make mutate        # mutation testing on the diff against master; fails under 80 %
make mutate-full   # mutation testing on the whole code base (CI)
make fmt
```

`make verify` is the command the Definition of Done and CI run. Mutation reports land in `reports/mutation/`;
surviving mutants are printed as `survivor file:line`.
<!-- bootstrap:end -->
