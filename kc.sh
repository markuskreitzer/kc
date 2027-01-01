kc_get() { command kc get "$@"; }
kc_add() { command kc add "$@"; }
kc_update() { command kc update "$@"; }
kc_rm() { command kc rm "$@"; }
kc_list() { command kc list "$@"; }
kc_sync() { command kc sync "$@"; }
kc_run() { command kc run "$@"; }
kc_export() {
  if [ "$#" -eq 0 ] || [ "$1" = "-h" ] || [ "$1" = "--help" ]; then
    printf '%s\n' 'Usage: kc_export NAME [NAME ...]' >&2
    return 64
  fi
  case $- in *x*|*v*) printf '%s\n' 'Disable shell tracing first' >&2; return 1;; esac
  local kc_value
  while [ "$#" -gt 0 ]; do
    kc_value=$(command kc get "$1") || return
    export "$1=$kc_value" || return
    shift
  done
}
