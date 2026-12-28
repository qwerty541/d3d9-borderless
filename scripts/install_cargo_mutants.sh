#!/usr/bin/env bash
# Installs cargo-mutants with one change: it leaves unsafe functions alone, and most of this DLL
# consists of them. A mutant can crash or hang the tests, which is as good as a failure.
#
# Usage: scripts/install_cargo_mutants.sh

set -euo pipefail

version=27.1.0
# As in https://index.crates.io/ca/rg/cargo-mutants, which `cargo install` would look at.
checksum=07072e7bcdeb425d5e5fdbfd9f15a2c749e23cb2edf5ef40aee5876760ae1cf9
check='if sig.unsafety.is_some() {'

folder="$(mktemp -d)"
trap 'rm -rf "$folder"' EXIT
# Cargo must not find the target of this repository, so go somewhere else.
cd "$folder"
name="cargo-mutants-$version"
curl --fail --silent --show-error --location --output "$name.crate" \
    "https://static.crates.io/crates/cargo-mutants/$name.crate"
sha256sum --check --quiet <<< "$checksum  $name.crate"
tar xzf "$name.crate"
cd "$name"
# Another version may do it in another way. Then this is where the script ends.
grep --quiet --fixed-strings "$check" src/visit.rs
sed --in-place "s/$check/if false {/" src/visit.rs
cargo install --locked --path .
