#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
build=(cargo +nightly-2025-03-01)
if [[ ${1:-} == --self-test ]]; then
    cd "$root"
    "${build[@]}" build --workspace --locked --offline
    exec "${build[@]}" test --workspace --locked --offline -- --include-ignored
fi
extra=()
if [[ -n ${LENS_BINARY:-} ]]; then extra+=(--binary "$LENS_BINARY"); fi
exec "${build[@]}" run --quiet --locked --offline --manifest-path "$root/Cargo.toml" \
    -p lens-cli -- scan "$PWD" -o - "${extra[@]}" -- "$@"
