set -eu
tmp=$(mktemp -d)
trap 'rm -f "$tmp/kc"; rmdir "$tmp"' EXIT
cat >"$tmp/kc" <<'SH'
#!/bin/sh
case "$1:$2" in
  get:KC_TEST_ONE) printf '%s' 'one *' ;;
  get:KC_TEST_TWO) printf '%s' 'two=2' ;;
  *) exit 1 ;;
esac
SH
chmod +x "$tmp/kc"
PATH="$tmp:$PATH"
. ./kc.sh
kc_export KC_TEST_ONE KC_TEST_TWO
sh -c 'test "$KC_TEST_ONE" = "one *" && test "$KC_TEST_TWO" = "two=2"'
unset KC_TEST_TWO
if kc_export KC_TEST_MISSING KC_TEST_TWO; then exit 1; fi
test -z "${KC_TEST_TWO+x}"
