#!/usr/bin/env bash
set -euo pipefail
[[ $(uname) == Darwin ]]
sandbox=$(mktemp -d /private/tmp/kc-test.XXXXXXXX)
trap 'rm -rf "$sandbox"' EXIT
mkdir -p "$sandbox/.config/codex"
index="$sandbox/.config/codex/secret-env-names"
printf 'invalid-name\nSTALE\n' > "$index"
before=$(security list-keychains)
default=$(security default-keychain)
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
HOME="$sandbox" KC_TEST_HOME="$sandbox" cargo test --locked private_keychain -- --ignored --test-threads=1
[[ $(security list-keychains) == "$before" && $(security default-keychain) == "$default" ]]
printf 'invalid-name\nSTALE\n' | cmp - "$index"
[[ -f "$sandbox/.config/kc/credentials.lock" ]]
