# make install: the tools and the git hooks, once per clone. make verify: every check (CI runs it too).
TOOLS := cargo-nextest cargo-deny cargo-machete typos-cli deslop-please prek

.PHONY: help install tools hooks fmt fmt-check lint complexity deadcode deslop deny typos test prek demo verify

help: ## this list
	@awk -F':.*## ' '/^[a-z-]+:.*## /{printf "  %-11s %s\n", $$1, $$2}' Makefile

install: tools hooks ## the pinned toolchain, the check tools and the git hooks

tools: ## the toolchain of rust-toolchain.toml and the check tools (user level, ~/.cargo/bin)
	rustup toolchain install
	for t in $(TOOLS); do cargo install --locked --quiet $$t; done

hooks: ## the pre-commit and commit-msg hooks
	prek install -f

fmt: ## format the code
	cargo fmt --all

fmt-check: ## the code is formatted
	cargo fmt --all --check

lint: ## clippy, with every warning an error (includes rustc's dead-code and the complexity lint)
	cargo clippy --all-targets --locked -- -D warnings

complexity: ## only the cognitive complexity lint (threshold in clippy.toml)
	cargo clippy --all-targets --locked -- -A clippy::all -A clippy::pedantic -D clippy::cognitive_complexity

deadcode: ## unused dependencies (rustc's dead_code lint runs in lint)
	cargo machete

deslop: ## module structure: deep modules, narrow interfaces
	deslop-please

deny: ## advisories, licences, sources
	cargo deny check

typos: ## spelling
	typos

test: ## the tests
	cargo nextest run --all-targets --locked
	$(if $(wildcard src/lib.rs),cargo test --doc --locked)

# VHS drives a headless Chromium. Links with the names it looks for point it at an installed
# Chromium-family browser instead of a download.
VHS_BROWSER ?= $(shell command -v chromium chrome google-chrome brave | head -1)
demo: ## docs/terminal.gif from docs/demo/terminal.tape: VHS, in a sandbox (docs/demo/sandbox.sh)
	cargo build --release --locked
	mkdir -p target/vhs && test -x "$(VHS_BROWSER)"
	for n in chrome google-chrome chromium; do ln -sf "$(VHS_BROWSER)" target/vhs/$$n; done
	PATH="$(CURDIR)/target/vhs:$$PATH" vhs docs/demo/terminal.tape

prek: ## every hook on every file
	prek run --all-files

verify: fmt-check lint test deadcode deslop deny typos ## every check, changing nothing
