set -eu
export LC_ALL=C
umask 077

fail() {
	printf '%s\n' "$*" >&2
	exit 1
}

posix_path() {
	case "$windows" in
	yes) cygpath -au "$1" ;;
	no) printf '%s\n' "$1" ;;
	esac
}

native_path() {
	case "$windows" in
	yes) cygpath -am "$1" ;;
	no) printf '%s\n' "$1" ;;
	esac
}

absolute_tool() {
	found=$(command -v "$1")
	found=$(posix_path "$found")
	case "$found" in /*) ;; *) fail "fixture: no absolute $1" ;; esac
	if [ ! -f "$found" ] && [ -f "$found.exe" ]; then found=$found.exe; fi
	[ -f "$found" ] || fail "fixture: no native $1 executable"
	printf '%s\n' "$found"
}

git_clean() {
	env -i PATH="$system_path" HOME="$root/home" LC_ALL=C \
		SYSTEMROOT="$system_root" GIT_CONFIG_NOSYSTEM=1 GIT_NO_REPLACE_OBJECTS=1 \
		GIT_CONFIG_GLOBAL="$empty_git_config" "$real_git" "$@"
}

copy_tracked_judge() {
	git_clean -C "$source" ls-tree -r HEAD -- justfile scripts/ .githooks/ \
		.github/workflows/ .config/pins.txt rust-toolchain.toml Cargo.toml Cargo.lock \
		tests/proof/m0_fake_engine.rs >"$case_dir/entries"
	while IFS="$tab" read -r metadata relative; do
		case "$metadata" in "100644 blob "* | "100755 blob "*) ;; *) fail "fixture: nonregular tracked entry" ;; esac
		case "$relative" in
		justfile | scripts/* | .githooks/* | .github/workflows/* | .config/pins.txt | rust-toolchain.toml | Cargo.toml | Cargo.lock | tests/proof/m0_fake_engine.rs) ;;
		*) fail "fixture: disallowed tracked path" ;;
		esac
		case "/$relative/" in *'/../'* | *'/./'* | *'//'* | *'"'* | *\\* | *':'*) fail "fixture: unsafe tracked path" ;; esac
		if [ "$scenario" = missing-fixture ] && [ "$relative" = tests/proof/m0_fake_engine.rs ]; then continue; fi
		dest=$case_dir/repo/$relative
		mkdir -p -- "${dest%/*}"
		git_clean -C "$source" cat-file blob "${metadata##* }" >"$dest"
		case "$metadata" in "100755 blob "*) chmod 700 -- "$dest" ;; esac
	done <"$case_dir/entries"
	stub=$case_dir/repo/tests/proof/m0_fake_engine.rs
	if [ "$scenario" != missing-fixture ] && [ ! -f "$stub" ]; then
		mkdir -p -- "${stub%/*}"
		printf '%s\n' 'fn main() {}' >"$stub"
	fi
	git_clean -C "$case_dir/repo" init -q --template=
	git_clean -C "$case_dir/repo" -c core.autocrlf=false add --all --
	git_clean -C "$case_dir/repo" -c 'user.name=Offline Judge Fixture' \
		-c user.email=judge@example.invalid -c core.hooksPath=/dev/null \
		-c commit.gpgsign=false commit -qm fixture
}

plant_recorders() {
	cp -- "$real_just" "$case_dir/native-artifact"
	mkdir -p -- "$case_dir/toolchain/bin"
	cp -- "$real_just" "$case_dir/toolchain/bin/rustfmt$suffix"
	chmod 700 -- "$case_dir/toolchain/bin/rustfmt$suffix"
	printf '%s\n' "$scenario" >"$case_dir/case"
	printf '%s\n' "$suffix" >"$case_dir/suffix"
	printf '%s\n' "$windows" >"$case_dir/windows"
	printf '%s\n' "$native_host" >"$case_dir/host"
	cp -- "$root/rustc-version" "$case_dir/rustc-version"
	cat >"$case_dir/recorder" <<'RECORDER'
#!/bin/sh
set -eu
base=$(CDPATH='' cd "${0%/*}/../.." && pwd -P)
tool=${0##*/}
tool=${tool%.exe}
scenario=$(cat "$base/case")
suffix=$(cat "$base/suffix")
windows=$(cat "$base/windows")
host=$(cat "$base/host")
pin=${ADH_BUILD_ENGINE_PIN-}
inner_pin=${ADH_M0_BUILD_INNER_RUSTFMT-}
judge=${ADH_M0_JUDGE_ROOT-}
case "$tool" in cargo | rustc) phase=$tool:${1-} ;; *) phase=$tool ;; esac
printf '%s\n' "$phase" >>"$base/order"
if [ -n "$inner_pin" ] && [ "$phase" != cargo:build ]; then printf '%s\n' "$phase" >>"$base/leaked-pin"; fi
if [ -n "$pin" ] && [ "$phase" != cargo:build ]; then printf '%s\n' "$phase" >>"$base/leaked-pin"; fi
if [ -n "$judge" ] && [ "$phase" != cargo:nextest ]; then printf '%s\n' "$phase" >>"$base/leaked-root"; fi

posix_path() {
	case "$windows" in yes) cygpath -au "$1" ;; no) printf '%s\n' "$1" ;; esac
}

inside() {
	case "$1" in "$base/"*) ;; *) return 1 ;; esac
	case "/$1/" in *'/../'* | *'/./'*) return 1 ;; esac
	probe=$1
	while [ ! -e "$probe" ]; do
		[ ! -L "$probe" ] || return 1
		probe=${probe%/*}
	done
	[ ! -L "$probe" ] || return 1
	if [ ! -d "$probe" ]; then probe=${probe%/*}; fi
	resolved=$(CDPATH='' cd "$probe" && pwd -P) || return 1
	case "$resolved" in "$base" | "$base/"*) ;; *) return 1 ;; esac
}

native_copy() {
	inside "$1"
	mkdir -p -- "${1%/*}"
	cp -- "$base/native-artifact" "$1"
	chmod 700 -- "$1"
}

case "$phase" in
rustc:-vV) cat "$base/rustc-version" ;;
rustc:--print)
	[ "$#" -eq 2 ] && [ "$2" = sysroot ]
	printf '%s\n' "$base/toolchain"
	;;
rustc:*)
	out=
	while [ "$#" -gt 0 ]; do
		case "$1" in -o)
			out=$2; shift
			;;
		esac
		shift
	done
	[ -n "$out" ]
	out=$(posix_path "$out")
	native_copy "$out"
	;;
cargo:build)
	[ -n "$pin" ]
	[ -n "$inner_pin" ]
	[ "$(posix_path "$inner_pin")" = "$base/toolchain/bin/rustfmt$suffix" ]
	[ -x "$(posix_path "$inner_pin")" ]
	pin=$(posix_path "$pin")
	inside "$pin"
	[ -f "$pin" ]
	[ -x "$pin" ]
	printf '%s\n' "$pin" >"$base/pin"
	out='' target='' package='' bin='' locked=no
	while [ "$#" -gt 0 ]; do
		case "$1" in
		--target-dir)
			out=$2; shift
			;;
		--target)
			target=$2; shift
			;;
		--package)
			package=$2; shift
			;;
		--bin)
			bin=$2; shift
			;;
		--locked) locked=yes ;;
		esac
		shift
	done
	[ "$target" = "$host" ]
	[ "$package" = harness ]
	[ "$bin" = harness ]
	[ "$locked" = yes ]
	[ -n "$out" ]
	out=$(posix_path "$out")
	inside "$out"
	artifact=$out/$host/debug/harness$suffix
	printf '%s\n' "$artifact" >"$base/artifact.path"
	case "$scenario" in missing-artifact) exit 0 ;; esac
	native_copy "$artifact"
	case "$scenario" in build-fails) exit 17 ;; esac
	;;
cargo:nextest)
	printf '%s\n' "$#" "$@" >"$base/nextest.argv"
	[ -z "$pin" ]
	if [ -n "$judge" ]; then
		judge=$(posix_path "$judge")
		inside "$judge"
		IFS= read -r descriptor <"$judge/positive/pinned-harness.path"
		descriptor=$(posix_path "$descriptor")
		artifact=$(cat "$base/artifact.path")
		[ "$descriptor" = "$artifact" ]
		recorded_pin=$(cat "$base/pin")
		[ "$recorded_pin" = "$judge/positive/bin/m0-fake-engine$suffix" ]
		[ -d "$judge/usage" ]
		printf '%s\n' "$judge" >"$base/nextest.root"
		case "$scenario" in missing-task-result) ;; *) (
			set -C
			printf 'ok\n' >"$judge/positive/task.ok"
		) ;; esac
		case "$scenario" in missing-refusal-result) ;; *) (
			set -C
			printf 'ok\n' >"$judge/refusal/refusal.ok"
		) ;; esac
		case "$scenario" in original-gate-fails) exit 19 ;; esac
	fi
	;;
cargo:fmt | cargo:deny | cargo:clippy | shellcheck | shfmt | actionlint) ;;
*) exit 29 ;;
esac
RECORDER
	for tool in cargo rustc shellcheck shfmt actionlint; do
		cp -- "$case_dir/recorder" "$case_dir/cargo/bin/$tool"
		chmod 700 -- "$case_dir/cargo/bin/$tool"
		if [ "$windows" = yes ]; then
			cp -- "$case_dir/recorder" "$case_dir/cargo/bin/$tool.exe"
			chmod 700 -- "$case_dir/cargo/bin/$tool.exe"
		fi
	done
}

run_gate() {
	scenario=$1
	case_dir=$root/$scenario
	mkdir -p -- "$case_dir/repo" "$case_dir/home" "$case_dir/tmp" "$case_dir/cargo/bin" "$case_dir/rustup"
	: >"$case_dir/order"
	copy_tracked_judge
	plant_recorders
	home=$(native_path "$case_dir/home")
	temp=$(native_path "$case_dir/tmp")
	cargo_home=$(native_path "$case_dir/cargo")
	rustup_home=$(native_path "$case_dir/rustup")
	gate_status=0
	(
		cd "$case_dir/repo" || exit 2
		env -i PATH="$case_dir/cargo/bin:$system_path" HOME="$home" USERPROFILE="$home" \
			TMPDIR="$case_dir/tmp" TMP="$temp" TEMP="$temp" CARGO_HOME="$cargo_home" \
			RUSTUP_HOME="$rustup_home" LC_ALL=C SYSTEMROOT="$system_root" \
			COMSPEC="$comspec" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL="$empty_git_config" \
			"$real_just" check
	) >"$case_dir/gate.log" 2>&1 || gate_status=$?
}

calls() {
	awk -v phase="$1" '$0 == phase { count++ } END { print count+0 }' "$case_dir/order"
}

position() {
	awk -v phase="$1" '$0 == phase { count++; line=NR } END { if (count != 1) { print "missing or repeated phase: " phase > "/dev/stderr"; exit 1 }; print line }' "$case_dir/order"
}

exact_nextest() {
	nextest_count=$(calls cargo:nextest)
	[ "$nextest_count" = 1 ] || fail "$scenario: expected precisely one original Nextest call"
	cmp -s -- "$root/expected-nextest.argv" "$case_dir/nextest.argv" || fail "$scenario: rewrote original Nextest argv"
}

complete_case() {
	run_gate complete
	exact_nextest
	if [ "$gate_status" -ne 0 ]; then
		cat "$case_dir/gate.log" >&2
		fail "fixture: real just check did not exit successfully"
	fi
	build_count=$(calls cargo:build)
	if [ "$build_count" -eq 0 ]; then
		printf '%s\n' 'observed: cargo nextest run --locked --workspace' >&2
		fail 'M0_PINNED_BUILD_PHASE_MISSING: real just check reached the unchanged Nextest gate without a pinned harness build'
	fi
	[ -s "$case_dir/nextest.root" ] || fail "$scenario: original gate did not receive private fixture coordinates"
	[ ! -e "$case_dir/leaked-pin" ] || fail "$scenario: build pin escaped the pinned build"
	[ ! -e "$case_dir/leaked-root" ] || fail "$scenario: fixture coordinates escaped original Nextest"
	previous=0
	for phase in shellcheck shfmt cargo:deny cargo:fmt cargo:clippy cargo:build cargo:nextest; do
		current=$(position "$phase")
		[ "$previous" -lt "$current" ] || fail "$scenario: reordered $phase"
		previous=$current
	done
	actionlint_position=$(position actionlint)
	build_position=$(position cargo:build)
	[ "$actionlint_position" -lt "$build_position" ] || fail "$scenario: prep started before actionlint"
}

negative_case() {
	run_gate "$1"
	clippy_count=$(calls cargo:clippy)
	[ "$clippy_count" = 1 ] || fail "$scenario: original lint gate did not run"
	build_count=$(calls cargo:build)
	[ "$build_count" = "$2" ] || fail "$scenario: wrong build phase count"
	nextest_count=$(calls cargo:nextest)
	[ "$nextest_count" = "$3" ] || fail "$scenario: wrong Nextest phase count"
	if [ "$3" -eq 1 ]; then exact_nextest; fi
	[ "$gate_status" -gt 0 ] && [ "$gate_status" -lt 126 ] || fail "$scenario: expected normal Judge rejection, got $gate_status"
}

platform=$(uname -s)
case "$platform" in
MINGW* | MSYS*) windows=yes suffix=.exe ;;
Linux | Darwin) windows=no suffix= ;;
*) fail 'fixture: unsupported native shell platform' ;;
esac
system_root=${SYSTEMROOT:-${SystemRoot:-}}
comspec=${COMSPEC:-${ComSpec:-}}
source=$(pwd -P)
real_git=$(absolute_tool git)
real_just=$(absolute_tool just)
real_rustc=$(absolute_tool rustc)
system_path=/usr/bin:/bin:${real_git%/*}
tmp=$(posix_path "${TMPDIR:-/tmp}")
if [ "$windows" = yes ]; then
	tmp_native=$(native_path "$tmp")
	tmp=$(posix_path "$tmp_native")
fi
tmp=$(CDPATH='' cd "$tmp" && pwd -P)
root=$(mktemp -d "$tmp/adh-judge-recording.XXXXXXXX")
case "$root" in "$tmp"/adh-judge-recording.*) ;; *) fail "fixture: unexpected private root" ;; esac
trap 'rm -rf -- "$root"' EXIT
mkdir -p -- "$root/home"
empty_git_config=$(native_path "$root/home/empty.gitconfig")
: >"$root/home/empty.gitconfig"
tab=$(printf '\t')
"$real_rustc" -vV >"$root/rustc-version"
native_host=$(awk '$1 == "host:" { sub(/\r$/, "", $2); print $2 }' "$root/rustc-version")
case "$native_host" in '' | *[!a-zA-Z0-9_-]*) fail 'fixture: invalid native Rust host' ;; esac
printf '%s\n' 4 nextest run --locked --workspace >"$root/expected-nextest.argv"

complete_case
negative_case missing-fixture 0 0
negative_case build-fails 1 0
negative_case missing-artifact 1 0
negative_case missing-task-result 1 1
negative_case missing-refusal-result 1 1
negative_case original-gate-fails 1 1
printf '%s\n' 'M0 Judge wiring: seven orchestration cases passed (no dispatch evidence)'
