RM := rm -f

RS_FILES := $(shell find src -type f)
.DEFAULT_GOAL := build

# The gate: everything here must pass before a commit.
.PHONY: check
check: fmt-check clippy test c4-check

.PHONY: c4-check
c4-check:
	scripts/c4 --check

build: target/debug/repost
release: target/release/repost

target/debug/repost: Cargo.toml $(RS_FILES)
	cargo build

target/release/repost: Cargo.toml $(RS_FILES)
	cargo build --release

fmt: $(RS_FILES)
	cargo fmt

.PHONY: fmt-check
fmt-check:
	cargo fmt --check

.PHONY: clippy
clippy:
	cargo clippy --all-targets -- -D warnings

.PHONY: test
test:
	cargo test

# Slow, so it runs on demand instead of in `check`.
.PHONY: mutants
mutants:
	cargo mutants --file 'src/repl/parser/**'

.PHONY: clean
clean:
	$(RM) target/debug/repost
