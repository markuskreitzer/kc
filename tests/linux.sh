#!/usr/bin/env bash
set -eu
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
export PATH="$PWD/target/release:$PATH"
uv run --no-project --with pexpect bash -c 'exec env -i PATH="$PATH" HOME="$1" XDG_RUNTIME_DIR="$1" dbus-run-session -- bash -eu -c "$2"' bash "$sandbox" '
printf dummy | gnome-keyring-daemon --unlock --components=secrets >/dev/null
kc doctor
printf "fixture\n" | secret-tool store --label=env:KC_SAMPLE service env name KC_SAMPLE host "$(hostname -s)"
KC_ISOLATED_TEST=1 python tests/linux.py
' bash
