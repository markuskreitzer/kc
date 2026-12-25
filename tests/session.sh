#!/usr/bin/env bash
set -euo pipefail
[[ ${KC_ISOLATED_TEST:-} == 1 && -n ${DBUS_SESSION_BUS_ADDRESS:-} ]]
if [[ $1 == mock ]]; then
    exec python tests/metadata.py mock
fi
printf dummy | gnome-keyring-daemon --unlock --components=secrets >/dev/null
kc doctor
if [[ $1 == ssh ]]; then
    exec python tests/ssh.py
fi
printf "fixture\n" | secret-tool store --label=env:KC_SAMPLE service env name KC_SAMPLE host "$(hostname -s)"
python tests/linux.py
python tests/metadata.py real
