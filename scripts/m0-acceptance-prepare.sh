set -eu
LC_ALL=C
export LC_ALL
umask 077

fail() {
	printf 'm0 acceptance preparation: %s\n' "$1" >&2
	exit 1
}

cleanup() {
	cleanup_status=$?
	trap - EXIT
	if ! rm -rf "$judge_root"; then
		printf 'm0 acceptance preparation: private root cleanup failed\n' >&2
		[ "$cleanup_status" -ne 0 ] || cleanup_status=1
	fi
	exit "$cleanup_status"
}

native_path() {
	if [ -n "$exe_suffix" ]; then
		cygpath -aw "$1" || fail "cannot translate $2"
	else
		printf '%s\n' "$1"
	fi
}

verify_scratch_parent() {
	ancestor=/
	remaining=${scratch_parent#/}
	while :; do
		trusted_dir=$(find "$ancestor" -prune -type d \( -user "$owner_id" -o -user 0 \) \
			! \( \( -perm -0020 -o -perm -0002 \) ! -perm -1000 \) -print) ||
			fail "cannot verify scratch directory: $ancestor"
		[ "$trusted_dir" = "$ancestor" ] || fail "unsafe scratch directory: $ancestor"
		[ -n "$remaining" ] || break
		ancestor=${ancestor%/}/${remaining%%/*}
		case $remaining in
		*/*) remaining=${remaining#*/} ;;
		*) remaining= ;;
		esac
	done
}

fixture_git() {
	git_root=$1
	shift
	env -i PATH=/usr/bin:/bin LC_ALL=C HOME="$git_root/home" XDG_CONFIG_HOME="$git_root/home" TMPDIR="$git_root/tmp" \
		GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_ATTR_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 \
		GIT_AUTHOR_NAME='Offline M0 Fixture' GIT_AUTHOR_EMAIL=fixture@example.invalid GIT_AUTHOR_DATE=2000-01-01T00:00:00Z \
		GIT_COMMITTER_NAME='Offline M0 Fixture' GIT_COMMITTER_EMAIL=fixture@example.invalid GIT_COMMITTER_DATE=2000-01-01T00:00:00Z \
		"$git_path" -C "$git_root/repo" -c core.hooksPath="$git_root/home/hooks" "$@" ||
		fail "Git fixture $1 failed in ${git_root##*/}"
}

require_owned_file() {
	[ -f "$1" ] && [ ! -L "$1" ] && [ -s "$1" ] || fail "$2 is missing, linked or empty"
	file_parent=$(CDPATH='' cd -P "${1%/*}" && pwd -P) || fail "cannot resolve $2 directory"
	[ "$file_parent" = "${1%/*}" ] || fail "$2 directory is not canonical"
	owned_file=$(find "$1" -prune -type f -user "$owner_id" -print) || fail "cannot verify $2 owner"
	[ "$owned_file" = "$1" ] || fail "$2 is not owned by this run's user"
}

require_absent() {
	if [ -e "$1" ] || [ -L "$1" ]; then
		fail "stale $2"
	fi
}

require_receipt() {
	require_owned_file "$1" "$2"
	receipt_size=$(wc -c <"$1") || fail "cannot measure $2"
	[ "$receipt_size" -eq 3 ] || fail "$2 must contain exactly ok followed by LF"
	IFS= read -r receipt_line <"$1" || fail "cannot read $2"
	[ "$receipt_line" = ok ] || fail "$2 must contain exactly ok followed by LF"
}

[ "$#" -eq 0 ] || fail 'unexpected arguments'
coordinator_names=$(awk 'BEGIN {
	for (name in ENVIRON)
		if (toupper(name) ~ /^(ADH_BUILD_ENGINE_PIN|ADH_M0_[A-Z0-9_]*)$/) print name
}') || fail 'cannot identify inherited coordinator variables'
for coordinator_name in $coordinator_names; do
	unset "$coordinator_name"
done

rustc_path=$(command -v rustc) || fail 'pinned rustc is not on PATH'
case $rustc_path in
/*) ;;
*) fail 'pinned rustc must resolve to an absolute tool path' ;;
esac
rustc_version=$("$rustc_path" -vV) || fail 'pinned rustc identity command failed'
native_host=$(awk '
	{ sub(/\r$/, "") }
	$1 == "host:" {
		if (NF != 2 || seen++) exit 2
		host = $2
	}
	END { if (seen != 1) exit 2; print host }
' <<EOF_HOST
$rustc_version
EOF_HOST
) || fail 'pinned rustc did not report exactly one native host'
case $native_host in
'' | -* | *[!a-z0-9_-]*) fail 'pinned rustc reported an invalid native host' ;;
esac

scratch_parent=${TMPDIR:-/tmp}
exe_suffix=
case $native_host in
*-pc-windows-msvc)
	exe_suffix=.exe
	scratch_parent=$(cygpath -au "$scratch_parent") || fail 'cannot translate the native scratch parent'
	;;
*-unknown-linux-gnu | *-apple-darwin) ;;
*) fail 'unsupported native host for the offline acceptance build' ;;
esac
case $scratch_parent in
/*) ;;
*) fail 'scratch parent must be absolute' ;;
esac
scratch_parent=$(CDPATH='' cd -P "$scratch_parent" && pwd -P) || fail 'cannot resolve the scratch parent'
[ "$scratch_parent" != / ] || fail 'refusing the filesystem root as scratch parent'
[ -z "$exe_suffix" ] || fail 'native Windows scratch preflight requires verified private NTFS ACLs'
owner_id=$(id -u) || fail 'cannot identify the scratch owner'
verify_scratch_parent
git_path=$(command -v git) || fail 'Git is not on the verified tool PATH'
case $git_path in
/*) ;;
*) fail 'Git must resolve to an absolute tool path' ;;
esac
judge_root=$(mktemp -d "$scratch_parent/adh-m0-acceptance.XXXXXXXX") || fail 'cannot create a private root'
case $judge_root in
"$scratch_parent"/adh-m0-acceptance.*) ;;
*) fail 'mktemp returned a path outside the requested root' ;;
esac
[ "${judge_root%/*}" = "$scratch_parent" ] && [ -d "$judge_root" ] && [ ! -L "$judge_root" ] || fail 'invalid private root'
private_root=$(find "$judge_root" -prune -type d -user "$owner_id" -perm 0700 -print) || fail 'cannot verify private root mode'
[ "$private_root" = "$judge_root" ] || fail 'private root is not owned with mode 0700'
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

for acceptance_case in positive usage refusal; do
	case_root=$judge_root/$acceptance_case
	mkdir -m 700 "$case_root" "$case_root/repo" "$case_root/home" "$case_root/home/hooks" "$case_root/tmp" ||
		fail "cannot prepare $acceptance_case root"
	fixture_git "$case_root" init --quiet --initial-branch=main --template=
	[ -d "$case_root/repo/.git" ] && [ ! -L "$case_root/repo/.git" ] || fail "missing standalone $acceptance_case Git repository"
	mkdir -m 700 "$case_root/repo/src"
	printf 'pub fn m0_fixture() {}\n' >"$case_root/repo/src/lib.rs"
	fixture_git "$case_root" add -- src/lib.rs
	fixture_git "$case_root" commit --quiet --allow-empty --no-gpg-sign -m "Offline M0 $acceptance_case fixture"
	fixture_git "$case_root" rev-parse --verify 'HEAD^{commit}' >/dev/null
done
positive_root=$judge_root/positive
pinned_target=$judge_root/pinned-target
mkdir -m 700 "$positive_root/bin" "$pinned_target" || fail 'cannot prepare private build directories'
fake_engine=$positive_root/bin/m0-fake-engine$exe_suffix
positive_receipt=$positive_root/task.ok
refusal_receipt=$judge_root/refusal/refusal.ok
fixture_source=tests/proof/m0_fake_engine.rs
[ -f "$fixture_source" ] && [ ! -L "$fixture_source" ] && [ -s "$fixture_source" ] || fail 'fixed fake engine source is missing, linked or empty'
native_fake_engine=$(native_path "$fake_engine" 'fixed fake engine path')
native_git=$(native_path "$git_path" 'fixture Git path')
native_pinned_target=$(native_path "$pinned_target" 'private Cargo target path')
native_judge_root=$(native_path "$judge_root" 'private Judge root')

"$rustc_path" --edition=2024 --crate-name m0_fake_engine --target "$native_host" -D warnings "$fixture_source" -o "$native_fake_engine" ||
	fail 'fixed fake engine compilation failed'
require_owned_file "$fake_engine" 'fixed fake engine'
[ -x "$fake_engine" ] || fail 'fixed fake engine is not executable'

toolchain=$("$rustc_path" --print sysroot) || fail 'cannot resolve the pinned Rustfmt toolchain'
formatter=$toolchain/bin/rustfmt$exe_suffix
[ -f "$formatter" ] && [ ! -L "$formatter" ] && [ -x "$formatter" ] ||
	fail 'pinned Rustfmt is unavailable for the inner Judge check'
native_formatter=$(native_path "$formatter" 'pinned inner Judge Rustfmt')

ADH_BUILD_ENGINE_PIN=$native_fake_engine ADH_M0_BUILD_GIT=$native_git ADH_M0_BUILD_INNER_RUSTFMT=$native_formatter CARGO_NET_OFFLINE=true cargo build --locked --package harness --bin harness \
	--target "$native_host" --target-dir "$native_pinned_target" --profile dev || fail 'pinned harness build failed'
pinned_harness=$pinned_target/$native_host/debug/harness$exe_suffix
require_owned_file "$pinned_harness" 'pinned harness artifact'
[ -x "$pinned_harness" ] || fail 'pinned harness artifact is not executable'
detached_harness=$(mktemp "${pinned_harness%/*}/.adh-m0-harness.XXXXXXXX") || fail 'cannot create detached harness file'
cp "$pinned_harness" "$detached_harness" || fail 'cannot copy pinned harness bytes'
chmod 700 "$detached_harness" || fail 'cannot make the detached harness executable'
require_owned_file "$detached_harness" 'detached harness artifact'
cmp -s "$pinned_harness" "$detached_harness" || fail 'detached harness bytes differ'
mv -f "$detached_harness" "$pinned_harness" || fail 'cannot install the detached harness at the Cargo path'
require_owned_file "$pinned_harness" 'pinned harness artifact'
[ -x "$pinned_harness" ] || fail 'installed pinned harness is not executable'
native_harness=$(native_path "$pinned_harness" 'pinned harness path')
lf='
'
cr=$(printf '\r')
case $native_harness in
*"$lf"* | *"$cr"*) fail 'pinned harness path is not one line' ;;
esac
require_absent "$positive_root/pinned-harness.path" 'pinned harness descriptor'
printf '%s\n' "$native_harness" >"$positive_root/pinned-harness.path" || fail 'cannot write pinned harness descriptor'

require_absent "$positive_root/task.witness" 'positive task witness'
require_absent "$positive_receipt" 'positive terminal receipt'
require_absent "$refusal_receipt" 'refusal terminal receipt'
ADH_M0_JUDGE_ROOT=$native_judge_root sh scripts/gate.sh nextest || exit "$?"
require_receipt "$positive_receipt" 'positive terminal receipt'
require_receipt "$refusal_receipt" 'refusal terminal receipt'
