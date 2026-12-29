#!/usr/bin/env bash
set -euo pipefail
out=${1:?usage: server/release.sh <new release directory>}
mkdir "$out"
out=$(realpath "$out")
cd "$(dirname "$0")/.."
cargo build --locked --release --manifest-path server/Cargo.toml --target-dir server/target
curl -fsSL https://github.com/thisismydesign/umber/releases/download/v0.2.0/umber-x86_64-linux.tar.gz | tar xz -C "$out"
install -m 755 server/target/release/stash-server "$out/server"
cp -R supabase/migrations "$out/"
