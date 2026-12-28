#!/usr/bin/env bash
# Installs cargo-mutants with one change: it leaves unsafe functions alone, and most of this DLL
# consists of them. A mutant can crash or hang the tests, which is as good as a failure.
#
# Usage: scripts/install_cargo_mutants.sh

set -euo pipefail

version=27.1.0
check='if sig.unsafety.is_some() {'

folder="$(mktemp -d)"
trap 'rm -rf "$folder"' EXIT
# Cargo must not find the target of this repository, so go somewhere else.
cd "$folder"
curl --fail --silent --show-error --location \
    "https://static.crates.io/crates/cargo-mutants/cargo-mutants-$version.crate" | tar xz
cd "cargo-mutants-$version"
# Another version may do it in another way. Then this is where the script ends.
grep --quiet --fixed-strings "$check" src/visit.rs
sed --in-place "s/$check/if false {/" src/visit.rs
cargo install --locked --path .
