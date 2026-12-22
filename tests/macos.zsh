[[ $(uname) == Darwin ]] || exit 1
export PATH="$PWD/target/release:/usr/bin:/bin"
[[ -x "$PWD/target/release/kc" ]] || exit 1
set -eu
export USER=kc-test-$(uuidgen)
export N=KC_TEST_${USER##*-}
eval "$(kc init)"
[[ -z $(kc_list) ]]
trap 'security delete-generic-password -s "env:$N" -a "$USER" >/dev/null 2>&1 || true' EXIT
printf 'dummy-one\ndummy-one\n' | kc_add --stdin "$N"
[[ $(kc_get "$N") == dummy-one ]]
[[ $(kc_list) == "$N" ]]
expect <<'EXP'
log_user 0
set timeout 5
spawn kc update $env(N)
expect "Value for *: " {send "dummy-two\r"}
expect "Confirm value: " {send "dummy-two\r"}
expect eof
exit [lindex [wait] 3]
EXP
kc_run "$N" -- zsh -fc '[[ ${(P)N} == dummy-two ]]'
expect <<'EXP'
log_user 0
set timeout 5
spawn kc rm $env(N)
expect "hidden): " {send "$env(N)\r"}
expect eof
exit [lindex [wait] 3]
EXP
[[ -z $(kc_list) ]]
if kc_get "$N" >/dev/null 2>&1; then exit 1; fi
trap - EXIT
echo PASS
