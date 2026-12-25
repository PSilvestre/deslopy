# make install: the tools and the git hooks, once per clone. make verify: every check (CI runs it too).
TOOLS := cargo-nextest@0.9.152 cargo-deny@0.22.2 cargo-machete@0.10.1 typos-cli@1.52.2 deslop-please@0.3.0 prek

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
	deslop-please --lang rust

deny: ## advisories, licences, sources
	cargo deny check

typos: ## spelling
	typos

test: ## the tests
	cargo nextest run --all-targets --locked
	$(if $(wildcard src/lib.rs),cargo test --doc --locked)

demo: ## record docs/terminal.webp with VHS 2, FFmpeg and ImageMagick 7
	cargo build --release --locked
	mkdir -p target/vhs
	vhs docs/demo/terminal.tape
	magick -delay 60 target/vhs/0.png -delay 9 target/vhs/[1-6].png \
		-delay 42 target/vhs/7.png -delay 1200 target/vhs/8.png \
		-loop 0 -define webp:lossless=true docs/terminal.webp

prek: ## every hook on every file
	prek run --all-files

verify: fmt-check lint test deadcode deslop deny typos ## every check, changing nothing
