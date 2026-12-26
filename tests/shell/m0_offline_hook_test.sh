set -eu

[ "$#" -eq 1 ] || exit 2
case $1 in
/*) hook=$1 ;;
*) exit 2 ;;
esac
[ -f "$hook" ] || exit 2

parent=$(CDPATH='' cd -P -- "${TMPDIR:-/tmp}" && pwd -P)
TMPDIR=$parent
export TMPDIR
umask 077
root=$(mktemp -d "$parent/tmp.XXXXXXXXXX")
trap 'rm -rf -- "$root"' 0
trap 'exit 1' HUP INT TERM
mkdir "$root/ws" "$root/bin"
remote=$root/remote.git
git init --quiet --bare --template= "$remote"
git init --quiet --template= "$root/ws"
snapshot=$root/sealed.tar
printf 'synthetic path fixture; digest is not tested here\n' >"$snapshot"

cp -- "$hook" "$root/pre-push"
cat >"$root/bin/just" <<'SH'
#!/bin/sh
printf '%s\n' "$@" >"$TEST_LEDGER"
exit "$TEST_CHECK_STATUS"
SH
chmod 700 "$root/bin/just"
PATH="$root/bin:$PATH"
TEST_LEDGER=$root/calls
TEST_CHECK_STATUS=0
export PATH TEST_LEDGER TEST_CHECK_STATUS
cd "$root/ws"

fail() {
	printf '%s\n' "$1" >&2
	exit 1
}

invoke() {
	rm -f -- "$TEST_LEDGER"
	result=0
	sh "$root/pre-push" "$@" </dev/null >"$root/diagnostic" 2>&1 || result=$?
}

assert_check() {
	[ "$result" -eq 0 ] || fail "ordinary check did not return success"
	[ -f "$TEST_LEDGER" ] || fail "ordinary check was not called"
	printf '%s\n' check >"$root/expected"
	cmp -s "$root/expected" "$TEST_LEDGER" || fail "ordinary push did not invoke exact just check"
}

unset ADH_OFFLINE_PROOF_ROOT ADH_CI_OFFLINE_SNAPSHOT
invoke "$remote" "$remote"
assert_check
invoke origin https://example.invalid/adh.git
assert_check

ADH_OFFLINE_PROOF_ROOT=$root
ADH_CI_OFFLINE_SNAPSHOT=$snapshot
export ADH_OFFLINE_PROOF_ROOT ADH_CI_OFFLINE_SNAPSHOT
invoke origin https://example.invalid/adh.git
assert_check
ADH_OFFLINE_PROOF_ROOT=https://example.invalid
invoke https://example.invalid/remote.git https://example.invalid/remote.git
assert_check
ADH_OFFLINE_PROOF_ROOT=$root

invoke "$remote" "$remote"
printf '%s\n' check-offline "$snapshot" >"$root/expected"
if [ "$result" -ne 0 ] || [ ! -f "$TEST_LEDGER" ] || ! cmp -s "$root/expected" "$TEST_LEDGER"; then
	fail 'M0_OFFLINE_HOOK_PATH_MISSING: isolated proof did not select the pinned-snapshot check'
fi

TEST_CHECK_STATUS=27
invoke "$remote" "$remote"
[ "$result" -eq 27 ] || fail "isolated proof hid the checker failure"
cmp -s "$root/expected" "$TEST_LEDGER" || fail "failed offline check did not use the exact call"

TEST_CHECK_STATUS=0
ADH_CI_OFFLINE_SNAPSHOT=not-absolute.tar
invoke "$remote" "$remote"
[ "$result" -ne 0 ] && [ ! -e "$TEST_LEDGER" ] || fail "malformed snapshot did not fail closed before any check"
unset ADH_CI_OFFLINE_SNAPSHOT
invoke "$remote" "$remote"
[ "$result" -ne 0 ] && [ ! -e "$TEST_LEDGER" ] || fail "missing snapshot did not fail closed before any check"
printf '%s\n' 'passed offline-hook routing boundary'
