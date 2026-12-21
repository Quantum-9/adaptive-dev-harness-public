set -eu

if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
	printf 'expected path to the verified RustSec snapshot archive\n' >&2
	exit 2
fi
snapshot=$1
: "${TMPDIR:?provide the private test scratch parent}"
umask 077
root=$(mktemp -d "$TMPDIR/offline-ci-test.XXXXXXXX")
trap 'rm -rf -- "$root"' 0
trap 'exit 1' INT TERM

recorder=$root/bin
TEST_AMBIENT_HOME=$root/ambient
TEST_CARGO_LOG=$root/cargo.log
TEST_REAL_DATE=$(command -v date)
export TEST_AMBIENT_HOME TEST_CARGO_LOG TEST_REAL_DATE
mkdir "$recorder" "$TEST_AMBIENT_HOME"
ln -s "$snapshot" "$TEST_AMBIENT_HOME/known-snapshot.tar"

for tool in shellcheck shfmt actionlint; do
	printf '#!/bin/sh\nexit 0\n' >"$recorder/$tool"
	chmod 700 "$recorder/$tool"
done
cat >"$recorder/date" <<'EOF'
#!/bin/sh
set -eu
if [ "$#" -eq 2 ] && [ "$1" = -u ] && [ "$2" = +%s ]; then
	printf '%s\n' "$TEST_OFFLINE_NOW"
else
	exec "$TEST_REAL_DATE" "$@"
fi
EOF
cat >"$recorder/cargo" <<'EOF'
#!/bin/sh
set -eu
if [ "$#" -eq 2 ] && [ "$1" = deny ] && [ "$2" = --version ]; then
	printf 'cargo-deny 0.22.3\n'
	exit 0
fi
printf '%s\n' "$@" >>"$TEST_CARGO_LOG"
if [ "${CARGO_HOME-}" = "$TEST_AMBIENT_HOME" ] || [ -z "${CARGO_HOME-}" ]; then
	printf 'OFFLINE_TEST_USED_AMBIENT_HOME\n' >&2
	exit 74
fi
printf 'OFFLINE_TEST_CHECKER_REJECTED\n' >&2
exit 27
EOF
chmod 700 "$recorder/date" "$recorder/cargo"

run_rejected() {
	if PATH="$recorder:$PATH" CARGO_HOME="$TEST_AMBIENT_HOME" TEST_OFFLINE_NOW="$2" \
		just ci-offline "$1" >"$root/run.log" 2>&1; then
		printf 'offline CI unexpectedly accepted: %s\n' "$1" >&2
		return 1
	fi
}
reject_before_cargo() {
	run_rejected "$1" "$2"
	if [ -e "$TEST_CARGO_LOG" ] || ! grep -F 'offline-ci: snapshot' "$root/run.log" >/dev/null; then
		cat "$root/run.log" >&2
		printf 'M0_OFFLINE_SNAPSHOT_PREFLIGHT_MISSING: %s\n' "$3" >&2
		exit 1
	fi
}

snapshot_time=1797513823
valid_now=$((snapshot_time + 3 * 86400))
stale_now=$((snapshot_time + 8 * 86400))
cp "$snapshot" "$root/corrupt.tar"
printf 'test corruption\n' >>"$root/corrupt.tar"
reject_before_cargo "$root/missing.tar" "$valid_now" missing
reject_before_cargo "$root/corrupt.tar" "$valid_now" modified
reject_before_cargo "$snapshot" "$stale_now" stale
reject_before_cargo "$snapshot" "$((snapshot_time - 1))" future

run_rejected "$snapshot" "$valid_now"
printf '%s\n' deny --offline --locked check -D warnings >"$root/expected"
cmp "$root/expected" "$TEST_CARGO_LOG"
grep -F 'OFFLINE_TEST_CHECKER_REJECTED' "$root/run.log" >/dev/null
printf 'pass offline CI snapshot preflight and checker failure propagation\n'
