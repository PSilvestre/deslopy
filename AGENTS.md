# Instructions for Agents

deslopy: An opinionated linter for Python code structure: deep modules, narrow interfaces. It runs deslop-please's rules on ty.

## Environment

The project uses the Rust toolchain that `rust-toolchain.toml` pins. Run the commands from the repository root.

```bash
make install   # once per clone: the toolchain, the check tools, the git hooks
make help      # every target
```

## ty's crates

`src/model/from_python` reads Python through ty's internal crates (`ty_*`, `ruff_*`). Their API changes
often, so `Cargo.toml` pins each to one version. Upgrade them all together: Dependabot opens one pull
request a week for them. ty does not pin `salsa` exactly, so pin it to the version that ty's release
uses, and pin its macro crates in `Cargo.lock`:

```bash
cargo update -p salsa-macros --precise X.Y.Z && cargo update -p salsa-macro-rules --precise X.Y.Z
```

## Code from deslop-please

`src/graph/`, `src/lint/`, `src/format/`, `src/allow.rs` and `src/model/tree.rs`, and parts of
`src/main.rs` and `src/model/mod.rs`, come from deslop-please at commit `0ab0568` (2026-11-27),
adapted to Python. Put Python rules in `src/model/from_python/`; change the copied files only when
the model cannot carry the rule. To port upstream fixes, read upstream's commits to those files:

```bash
git log 0ab0568..origin/main -- src/graph src/lint src/format src/allow.rs src/model
```

## Release

Set `version` in `Cargo.toml`, commit, then push a tag `vX.Y.Z`. The `release` workflow builds
the wheels and the sdist with maturin and publishes them to PyPI through trusted publishing. Then
it writes the GitHub release, with notes from the commit messages (`cliff.toml`).

- A candidate is `X.Y.Z-rc.N`, with the tag `vX.Y.Z-rc.N`. PyPI gets `X.Y.ZrcN`, which pip and uv
  install only when asked for it. GitHub marks it as a pre-release.
- The notes list the `feat`, `fix`, `perf` and `docs` commits since the last release that is no
  candidate. Before a release, see them with `uvx git-cliff vX.Y.Z..HEAD`.

## Checks

Run the checks before you conclude a change. CI runs `make verify` too.

```bash
make verify    # fmt-check, lint (clippy), test, deadcode (machete), deslop, deny, typos
make fmt       # format the code
cargo nextest run NAME   # while you edit: only the matching tests
cargo build --profile quick   # a fast binary to run on real projects: target/quick/deslopy
```

- Run [`deslop-please`](https://github.com/deterministic-machines/deslop-please) to check for sloppy code structure.
- Errors flagged by `deslop-please` must be fixed from first principles, don't do mechanical moves to hide them.
    - `module-cycle` & `tangle`: what is the indented layer of abstraction? Which module should be at which layer?
    - `field-leak` & `shallow-module`: Why we have these fields/functions at all? What are the patterns of use? Can they be hidden behind a narrow interface? Don't fix each leak one at a time, fix them holistically.
    - Draw a diagram to help user understand the before and proposed after structure.

## Tests

Write only high-level tests that use the public interface end to end: the binary, or the library's public API.
Do not write unit tests of private helpers. If such a test fails after your change, delete that test.

## Code goals

These goals decide every change. When in doubt, cut.

- Use minimal LOC and maximum readability. Remove code before you add code.
- Make deep modules with narrow interfaces. A module hides its fields and exports few functions.
- Design general solutions. Do not add hotfixes, special-case conditions, or patches.
- Add a dependency only when it clearly pays for itself. Keep default features off when they are not needed.
- Tell the user about simplification opportunities that you find while you read code.

## Code rules

- Do not add `#[allow(...)]`, `#[expect(...)]`, `unsafe`, or a `.deslop-please.allow` file without the user's OK.
- Return `Option` or `Result` for an expected "no answer". Use `unwrap` and `expect` only for a broken invariant.
- Convert an error from a library to your own error in one boundary function. Callers use that function.
- Make an item `pub` only when another module uses it.
- A comment says what the code means or why it is so. It carries no history and does not restate the line.

## Commits

- Use [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): summary`. The commit-msg hook runs commitlint.
- Push to `origin` after every commit.

## Language

Write code, comments, documentation and replies in ASD-STE100 Simplified Technical English. Do not be verbose.

- Use one word for one meaning. Match the words of the repository.
- Use the active voice and simple tenses. Keep sentences to 20 words or fewer.
