set -eu
LC_ALL=C
export LC_ALL
umask 077

fail() {
	printf 'm0 acceptance preparation: %s\n' "$1" >&2
	exit 1
}

[ "$#" -eq 1 ] || fail 'expected one acceptance mode'
mode=$1
case $mode in
usage | refusal | positive) ;;
*) fail 'unknown acceptance mode' ;;
esac

platform=$(uname -s)
case $platform in
MINGW* | MSYS* | CYGWIN*)
	exec pwsh.exe -NoProfile -NonInteractive -File tests/proof/native/m0-acceptance-native.ps1 -Mode "$mode"
	;;
Linux) scratch_parent=${TMPDIR-/tmp} ;;
Darwin) scratch_parent=${TMPDIR-$(getconf DARWIN_USER_TEMP_DIR)} ;;
*) fail 'unsupported platform' ;;
esac

base_identity() {
	[ -d "$base" ] && [ ! -L "$base" ] || fail 'lost private root'
	case $platform in
	Darwin) stat -f '%d:%i:%u:%Lp' "$base" ;;
	Linux) stat -c '%d:%i:%u:%a' "$base" ;;
	esac
}

cleanup() {
	status=$?
	trap - EXIT
	current=$(base_identity)
	[ "$current" = "$identity" ] || fail 'private root changed'
	if ! rm -rf "$base"; then
		fail 'private root cleanup failed'
	fi
	exit "$status"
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
	env -i PATH=/usr/bin:/bin LC_ALL=C HOME="$root/home" XDG_CONFIG_HOME="$root/home" TMPDIR="$root/tmp" \
		GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL="$root/home/m0-test.gitconfig" GIT_ATTR_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 \
		GIT_AUTHOR_NAME='Offline M0 Fixture' GIT_AUTHOR_EMAIL=fixture@example.invalid GIT_AUTHOR_DATE=2000-01-01T00:00:00Z \
		GIT_COMMITTER_NAME='Offline M0 Fixture' GIT_COMMITTER_EMAIL=fixture@example.invalid GIT_COMMITTER_DATE=2000-01-01T00:00:00Z \
		"$git_path" -C "$root/repo" -c core.hooksPath="$root/home/hooks" "$@" ||
		fail "Git fixture $1 failed in $mode"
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

require_private_executable() {
	require_owned_file "$1" "$2"
	private=$(find "$1" -prune -type f -links 1 -perm 0700 -print)
	[ "$private" = "$1" ] && [ -x "$1" ] || fail "invalid $2 permissions or link count"
}

build_tool() {
	env -i PATH="$PATH" LC_ALL=C HOME="$HOME" TMPDIR="$base/build-tmp" \
		CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
		RUSTUP_AUTO_INSTALL=0 CARGO_NET_OFFLINE=true CARGO_BUILD_BUILD_DIR="$base/build" "$@"
}

lf='
'
cr=$(printf '\r')
case $scratch_parent in
*"$lf"* | *"$cr"*) fail 'scratch parent must be one line' ;;
/*) ;;
*) fail 'scratch parent must be absolute' ;;
esac
scratch_parent=$(CDPATH='' cd -P "$scratch_parent" && pwd -P) || fail 'cannot resolve the scratch parent'
[ "$scratch_parent" != / ] || fail 'refusing the filesystem root as scratch parent'
owner_id=$(id -u) || fail 'cannot identify the scratch owner'
verify_scratch_parent
df -Pl "$scratch_parent" >/dev/null || fail 'scratch parent must be local'
git_path=$(command -v git) || fail 'Git is not on PATH'
case $git_path in
/*) ;;
*) fail 'Git must resolve to an absolute tool path' ;;
esac
if [ "$platform" = Darwin ]; then
	git_path=$(readlink -f "$git_path") || fail 'cannot resolve the Git executable'
fi
[ -f "$git_path" ] && [ -x "$git_path" ] || fail 'Git executable is unavailable'

random=$(od -An -N8 -tx1 /dev/urandom)
suffix=$(printf '%s' "$random" | tr -d ' ')
case $suffix in
*[!0-9a-f]*) fail 'invalid scratch suffix' ;;
esac
[ "${#suffix}" -eq 16 ] || fail 'incomplete scratch suffix'
base=$scratch_parent/adh-m0-$suffix
mkdir -m 700 "$base" || fail 'cannot create a private root'
trap 'rmdir "$base" || fail "cannot remove empty private root"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
identity=$(base_identity)
trap cleanup EXIT
[ "${identity#*:*:}" = "$owner_id:700" ] || fail 'private root is not owned with mode 0700'

root=$base/$mode
mkdir -m 700 "$root" "$root/repo" "$root/home" "$root/home/hooks" "$root/tmp" "$root/repo/src"
set -C
: >"$root/home/m0-test.gitconfig"
fixture_git init --quiet --initial-branch=main --template= >&2
[ -d "$root/repo/.git" ] && [ ! -L "$root/repo/.git" ] || fail 'missing standalone Git repository'
printf 'pub fn m0_fixture() {}\n' >"$root/repo/src/lib.rs"
fixture_git add -- src/lib.rs >&2
fixture_git commit --quiet --no-gpg-sign -m "Offline M0 $mode fixture" >&2
fixture_git rev-parse --verify 'HEAD^{commit}' >/dev/null

if [ "$mode" = positive ]; then
	workspace=$(pwd -P)
	fixture_source=tests/proof/m0_fake_engine.rs
	source_parent=$(CDPATH='' cd -P "$workspace/tests/proof" && pwd -P)
	[ "$source_parent" = "$workspace/tests/proof" ] || fail 'linked fake engine source directory'
	[ -f "$fixture_source" ] && [ ! -L "$fixture_source" ] && [ -s "$fixture_source" ] || fail 'fixed fake engine source is missing, linked or empty'
	target=$base/pinned-target
	mkdir -m 700 "$root/bin" "$target" "$base/build" "$base/build-tmp"
	rustc_version=$(build_tool rustc -vV)
	native_host=$(awk '
		$1 == "host:" {
			if (NF != 2 || seen++) exit 2
			host = $2
		}
		END { if (seen != 1) exit 2; print host }
	' <<EOF_HOST
$rustc_version
EOF_HOST
	) || fail 'pinned rustc did not report exactly one native host'
	case $platform-$native_host in
	Linux-x86_64-unknown-linux-gnu | Darwin-aarch64-apple-darwin) ;;
	*) fail 'unsupported native host for the offline acceptance build' ;;
	esac
	toolchain=$(build_tool rustc --print sysroot)
	case $toolchain in
	/*) ;;
	*) fail 'pinned Rustfmt path must be absolute' ;;
	esac
	formatter_parent=$(CDPATH='' cd -P "$toolchain/bin" && pwd -P)
	formatter=$formatter_parent/rustfmt
	[ -f "$formatter" ] && [ ! -L "$formatter" ] && [ -x "$formatter" ] ||
		fail 'pinned Rustfmt is unavailable for the inner Judge check'

	fake_engine=$root/bin/m0-fake-engine
	build_tool rustc --edition=2024 --crate-name m0_fake_engine --target "$native_host" -D warnings "$fixture_source" -o "$fake_engine" >&2
	require_private_executable "$fake_engine" 'fixed fake engine'

	build_tool ADH_BUILD_ENGINE_PIN="$fake_engine" ADH_M0_BUILD_GIT="$git_path" ADH_M0_BUILD_INNER_RUSTFMT="$formatter" \
		cargo build --locked --package harness --bin harness --target "$native_host" --target-dir "$target" --profile dev >&2
	pinned_harness=$target/$native_host/debug/harness
	require_owned_file "$pinned_harness" 'pinned harness artifact'
	[ -x "$pinned_harness" ] || fail 'pinned harness artifact is not executable'
	detached=$base/harness
	require_absent "$detached" 'detached harness'
	cat "$pinned_harness" >"$detached"
	chmod 700 "$detached"
	require_private_executable "$detached" 'detached harness'
	cmp -s "$pinned_harness" "$detached" || fail 'detached harness bytes differ'
	require_private_executable "$fake_engine" 'fixed fake engine'
	require_absent "$root/task.witness" 'positive task witness'
	require_absent "$root/pinned-harness.path" 'pinned harness descriptor'
	printf '%s\n' "$detached" >"$root/pinned-harness.path"
fi

current=$(base_identity)
[ "$current" = "$identity" ] || fail 'private root changed'
printf '%s\n' "$base"
trap - EXIT
