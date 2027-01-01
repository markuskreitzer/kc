#!/usr/bin/env bash
set -euo pipefail
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
test -x "$PWD/target/release/kc"
export PATH="$PWD/target/release:$PATH"
uv run --no-project --with pexpect --with dbus-next bash -eu -c '
  export PATH="$PWD/target/release:$PATH"
  for mode in mock real ${KC_TEST_SSH:+ssh}; do
    mkdir -m 700 "$1/$mode"
    env -i PATH="$PATH" HOME="$1/$mode" XDG_RUNTIME_DIR="$1/$mode" KC_ISOLATED_TEST=1 \
      dbus-run-session -- bash tests/session.sh "$mode"
  done
' bash "$sandbox"
