#!/bin/bash
# Run a single opt-in XCTest against the endpoints you own. Build WorkTests
# first so the compiler and package manager never need the test environment.
set +x
set -euo pipefail
umask 077
ulimit -c 0
cd "$(dirname "$0")/.."
bundle="${BLS_WORK_XCTEST:-$PWD/.build/debug/WorkTests.xctest}"
case "${1:-}" in
  https)
    test -n "${WORK_HTTPS_HOSTS:-}" || { echo "Set WORK_HTTPS_HOSTS to comma-separated DNS names." >&2; exit 2; }
    unset OPENAI_API_KEY WORK_SSH_PASSPHRASE WORK_SSH_PASSWORD WORK_SSH_KEY_FILE
    ;;
  ssh|work)
    if [[ "$1" == "work" ]]; then
      : "${OPENAI_API_KEY:?Missing model key}" "${BLS_WORK_SSH_FIXTURE:?Missing ssh_e2e test executable}"
    else
      unset OPENAI_API_KEY
    fi
    : "${WORK_SSH_HOST:?Missing SSH host}" "${WORK_SSH_USER:?Missing SSH user}" "${WORK_SSH_FINGERPRINT:?Missing verified SSH fingerprint}"
    if [[ -z "${WORK_SSH_KEY_FILE:-}" && -z "${WORK_SSH_PASSWORD:-}" ]]; then
      echo "Supply WORK_SSH_KEY_FILE or WORK_SSH_PASSWORD in the environment." >&2
      exit 2
    fi
    if [[ -n "${WORK_SSH_KEY_FILE:-}" && -n "${WORK_SSH_PASSWORD:-}" ]]; then
      echo "Select only one SSH authentication method." >&2
      exit 2
    fi
    ;;
  openai)
    unset WORK_SSH_PASSPHRASE WORK_SSH_PASSWORD WORK_SSH_KEY_FILE
    : "${OPENAI_API_KEY:?OPENAI_API_KEY is unavailable}"
    ;;
  *) echo "Usage: test-connections.sh https|ssh|openai|work" >&2; exit 2 ;;
esac
test -d "$bundle" || { echo "Build macos WorkTests first or specify BLS_WORK_XCTEST." >&2; exit 2; }
root="$(mktemp -d "${TMPDIR:-/tmp}/work-connections.XXXXXXXX")"
fixture=""
cleanup() {
  rm -f -- "$root/work-test.marker"
  if [[ -n "$fixture" ]]; then wait "$fixture" || true; fi
  rm -rf -- "$root"
}
trap cleanup EXIT
export HOME="$root" CFFIXED_USER_HOME="$root" WORK_TEST_DIR="$root" WORK_CONNECTION_TEST="$1"
touch "$root/work-test.marker"
if [[ "$1" == work ]]; then
  # Never expose provider or real SSH credentials to the virtual host.
  env -i WORK_TEST_DIR="$root" HOME="$root" "$BLS_WORK_SSH_FIXTURE" \
    --ignored --exact native::serve_work_fixture >/dev/null &
  fixture=$!
  for ((i=0; i<150; i++)); do
    [[ -s "$root/port" ]] && break
    kill -0 "$fixture" || exit 1
    sleep 0.1
  done
  [[ -s "$root/port" ]] || exit 1
fi
xcrun xctest -XCTest WorkTests.ConnectionTests/testConfiguredEndpoint "$bundle"
