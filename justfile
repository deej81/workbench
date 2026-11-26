default:
    @just --list

run *args:
    cargo run -- {{args}}

build:
    cargo build --release

test:
    cargo test

check:
    cargo fmt --check
    cargo clippy -- -D warnings
