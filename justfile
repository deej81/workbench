default:
    @just --list

run *args:
    cargo run -- {{args}}

build:
    cargo build --release

# Install workbench from this clone into ~/.cargo/bin
install:
    cargo install --path . --locked

# Remove the copy installed by `just install`
uninstall:
    cargo uninstall workbench

test: fixtures
    cargo test

check:
    cargo fmt --check
    cargo clippy --all-targets -- -D warnings

# Clone the repos in fixtures.txt and check out their pinned commits
fixtures:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p fixtures
    while read -r name _language url sha; do
        dir="fixtures/$name"
        [ -d "$dir" ] || git clone --quiet "$url" "$dir"
        if [ "$(git -C "$dir" rev-parse HEAD)" != "$sha" ]; then
            git -C "$dir" fetch --quiet origin "$sha"
            git -C "$dir" checkout --quiet --detach "$sha"
        fi
    done < fixtures.txt
