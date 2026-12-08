# Contributing to tpt-nova-viz

Thanks for your interest. This project accepts contributions as **issues only**: please open an issue to report a bug, ask a question, or suggest a change. Pull requests are not accepted.

Planned work is tracked in [TODO.md](TODO.md), and the design is described in [spec.txt](spec.txt).

## Naming rule

Every workspace crate is named `tpt-nova-viz` (the root facade) or starts with `tpt-nova-viz-`.

## Licensing

- Every crate manifest sets `license = "MIT OR Apache-2.0"`.
- Every source file starts with `// SPDX-License-Identifier: MIT OR Apache-2.0`.
- New dependencies must pass `cargo deny check` (policy in `deny.toml`). Do not add GPL, AGPL, LGPL, MPL or SSPL crates.

## Before you commit

- Enable the pre-commit hook once per clone: `git config core.hooksPath .githooks`. It runs `cargo fmt --check` and clippy with `-D warnings`.
- Run `cargo test --workspace`. GPU tests skip without an adapter; set `TPT_GPU_REQUIRED=1` on a GPU machine to make a missing adapter fail.
- `tpt-nova` is a git dependency pinned in the workspace `Cargo.toml`. Changing its rev is a deliberate change: say so in the commit message.
