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

windows_setting() {
	awk -v wanted="$1" 'BEGIN {
		for (name in ENVIRON) {
			if (toupper(name) != wanted) continue
			print ENVIRON[name]
			found = 1
			exit
		}
		exit
	}
	END { exit !found }' || fail "fixture: missing Windows setting $1"
}

git_clean() {
	env -i PATH="$system_path" HOME="$root/home" LC_ALL=C \
		SYSTEMROOT="$system_root" GIT_CONFIG_NOSYSTEM=1 GIT_NO_REPLACE_OBJECTS=1 \
		GIT_CONFIG_GLOBAL="$empty_git_config" "$real_git" "$@"
}

copy_tracked_judge() {
	git_clean -C "$source" ls-tree -r HEAD -- justfile scripts/ .githooks/ \
		.github/workflows/ .config/pins.txt rust-toolchain.toml Cargo.toml Cargo.lock \
		tests/proof/m0_fake_engine.rs tests/proof/native/ >"$case_dir/entries"
	while IFS="$tab" read -r metadata relative; do
		case "$metadata" in "100644 blob "* | "100755 blob "*) ;; *) fail "fixture: nonregular tracked entry" ;; esac
		case "$relative" in
		justfile | scripts/* | .githooks/* | .github/workflows/* | .config/pins.txt | rust-toolchain.toml | Cargo.toml | Cargo.lock | tests/proof/m0_fake_engine.rs | tests/proof/native/*) ;;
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

build_native_recorder() {
	recorder_shell=$(native_path "$real_sh")
	case "$recorder_shell" in *.exe) ;; *) recorder_shell=$recorder_shell.exe ;; esac
	cat >"$root/native-recorder.rs" <<'RUST'
use std::process::{Command, exit};

fn main() {
    let program = std::env::current_exe().expect("recorder path");
    let script = program.with_extension("");
    let script = script.to_str().expect("UTF-8 recorder path").replace('\\', "/");
    let status = Command::new(env!("ADH_RECORDER_SHELL"))
        .arg(script)
        .args(std::env::args_os().skip(1))
        .status()
        .expect("recorder shell");
    exit(status.code().unwrap_or(1));
}
RUST
	recorder_source=$(native_path "$root/native-recorder.rs")
	recorder_output=$(native_path "$root")/native-recorder.exe
	ADH_RECORDER_SHELL="$recorder_shell" "$real_rustc" --edition 2024 "$recorder_source" -o "$recorder_output" ||
		fail 'fixture: cannot compile the native Windows recorder'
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
	cp -- "$root/cargo-version" "$case_dir/cargo-version"
	cat >"$case_dir/recorder" <<'RECORDER'
#!/bin/sh
set -eu
PATH=${PATH:+$PATH:}/usr/bin:/bin
base=$(CDPATH='' cd "${0%/*}/../.." && pwd -P)
tool=${0##*/}
tool=${tool%.exe}
scenario=$(cat "$base/case")
suffix=$(cat "$base/suffix")
windows=$(cat "$base/windows")
host=$(cat "$base/host")
pin=${ADH_BUILD_ENGINE_PIN-}
git_pin=${ADH_M0_BUILD_GIT-}
inner_pin=${ADH_M0_BUILD_INNER_RUSTFMT-}
epoch_pin=${ADH_M0_BUILD_NATIVE_EPOCH-}
receipts=${ADH_M0_RECEIPTS-}
case "$tool" in cargo | rustc | rustup) phase=$tool:${1-} ;; *) phase=$tool ;; esac
printf '%s\n' "$phase" >>"$base/order"
if [ -n "$pin$git_pin$inner_pin$epoch_pin" ] && [ "$phase" != cargo:build ]; then printf '%s\n' "$phase" >>"$base/leaked-pin"; fi
if [ -n "$receipts" ] && [ "$phase" != cargo:nextest ]; then printf '%s\n' "$phase" >>"$base/leaked-root"; fi
if [ -n "${ADH_M0_JUDGE_ROOT-}" ]; then printf '%s\n' "$phase" >>"$base/leaked-root"; fi

refuse() {
	printf 'recorder %s: %s\n' "$phase" "$*" >>"$base/refusals"
	printf 'recorder %s: %s\n' "$phase" "$*" >&2
	exit 1
}

posix_path() {
	case "$windows" in yes) cygpath -au "$1" ;; no) printf '%s\n' "$1" ;; esac
}

native_path() {
	case "$windows" in yes) cygpath -aw "$1" ;; no) printf '%s\n' "$1" ;; esac
}

inside() {
	case "$1" in "$2/"*) ;; *) return 1 ;; esac
	case "/$1/" in *'/../'* | *'/./'*) return 1 ;; esac
	probe=$1
	while [ ! -e "$probe" ]; do
		[ ! -L "$probe" ] || return 1
		probe=${probe%/*}
	done
	[ ! -L "$probe" ] || return 1
	if [ ! -d "$probe" ]; then probe=${probe%/*}; fi
	resolved=$(CDPATH='' cd "$probe" && pwd -P) || return 1
	case "$resolved" in "$2" | "$2/"*) ;; *) return 1 ;; esac
}

hex_leaf() {
	case "$2" in "$1"*) ;; *) return 1 ;; esac
	digits=${2#"$1"}
	[ "${#digits}" -eq 16 ] || return 1
	case "$digits" in *[!0-9a-f]*) return 1 ;; esac
}

private_directory() {
	[ -d "$1" ] && [ ! -L "$1" ] || return 1
	if [ "$windows" = yes ]; then return 0; fi
	[ -n "$(/usr/bin/find "$1" -prune -type d -perm 700)" ]
}

private_executable() {
	[ -f "$1" ] && [ ! -L "$1" ] && [ -x "$1" ] || return 1
	[ -n "$(/usr/bin/find "$1" -prune -type f -links 1)" ] || return 1
	if [ "$windows" = yes ]; then return 0; fi
	[ -n "$(/usr/bin/find "$1" -prune -type f -perm 700)" ]
}

native_copy() {
	inside "$1" "$base" || refuse "output escaped the case: $1"
	mkdir -p -- "${1%/*}"
	cp -- "$base/native-artifact" "$1"
	chmod 700 -- "$1"
}

one_line() {
	IFS= read -r line <"$1" || refuse "no LF-terminated line in $1"
	[ -n "$line" ] || refuse "empty line in $1"
	printf '%s\n' "$line" | cmp -s - "$1" || refuse "more than one line in $1"
}

prepare() {
	mode=$1
	prepare_status=0
	(
		cd "$base/repo"
		unset ADH_M0_RECEIPTS
		inherited=$base/adh-inherited
		export CARGO_TARGET_DIR="$inherited" CARGO_BUILD_TARGET=adh-inherited
		export RUSTFLAGS='--cfg adh-inherited' CARGO_ENCODED_RUSTFLAGS=adh-inherited
		export RUSTC_WRAPPER="$inherited" RUSTC_WORKSPACE_WRAPPER="$inherited"
		export MAKEFLAGS=adh-inherited CARGO_MAKEFLAGS=adh-inherited NEXTEST_RUN_ID=adh-inherited
		exec sh scripts/m0-acceptance-prepare.sh "$mode"
	) >"$base/$mode.prepared" 2>"$base/$mode.prepare.err" || prepare_status=$?
	printf '%s\n' "$prepare_status" >"$base/$mode.prepare.status"
	if [ "$prepare_status" -ne 0 ]; then
		cat "$base/$mode.prepare.err" >&2
		exit 100
	fi
	one_line "$base/$mode.prepared"
	fixture=$(posix_path "$line")
	hex_leaf adh-m0- "${fixture##*/}" || refuse "malformed $mode base: $line"
	private_directory "$fixture" || refuse "$mode base is not a private directory"
	resolved=$(CDPATH='' cd "$fixture" && pwd -P)
	[ "$resolved" = "$base/tmp/${fixture##*/}" ] || refuse "$mode base is not a direct child of scratch: $line"
	fixture=$resolved
	tree=$fixture/$mode
	for directory in "$tree" "$tree/repo" "$tree/home" "$tree/home/hooks" "$tree/tmp"; do
		private_directory "$directory" || refuse "missing or shared directory: $directory"
	done
	[ -f "$tree/home/m0-test.gitconfig" ] && [ ! -L "$tree/home/m0-test.gitconfig" ] &&
		[ ! -s "$tree/home/m0-test.gitconfig" ] || refuse "$mode Git configuration is not an empty file"
	for other in positive usage refusal; do
		if [ "$other" != "$mode" ] && [ -e "$fixture/$other" ]; then refuse "$mode base also holds $other"; fi
	done
	if [ "$mode" != positive ]; then
		[ "$(ls -A "$fixture")" = "$mode" ] || refuse "$mode base holds more than its mode"
		[ ! -e "$tree/bin" ] || refuse "$mode received an engine directory"
	fi
	[ -d "$tree/repo/.git" ] || refuse "$mode seed is not a standalone repository"
	[ -f "$tree/repo/src/lib.rs" ] || refuse "$mode seed has no src/lib.rs"
	branch=$(git -C "$tree/repo" symbolic-ref HEAD) || refuse "$mode seed has no branch"
	[ "$branch" = refs/heads/main ] || refuse "$mode seed is not on main"
	git -C "$tree/repo" cat-file -e HEAD:src/lib.rs || refuse "$mode seed did not commit src/lib.rs"
	changes=$(git -C "$tree/repo" status --porcelain --untracked-files=all) || refuse "$mode seed status failed"
	[ -z "$changes" ] || refuse "$mode seed is not clean"
}

verify_positive() {
	recorded_pin=$(cat "$base/pin")
	[ "$recorded_pin" = "$tree/bin/m0-fake-engine$suffix" ] || refuse 'build pinned an engine outside this fixture'
	private_executable "$recorded_pin" || refuse 'engine is not a private single-link executable'
	one_line "$tree/pinned-harness.path"
	descriptor=$(posix_path "$line")
	inside "$descriptor" "$fixture" || refuse "harness descriptor escaped the base: $line"
	private_executable "$descriptor" || refuse 'pinned harness is not a private single-link executable'
	cmp -s -- "$base/native-artifact" "$descriptor" || refuse 'pinned harness differs from the built artifact'
	if [ "$windows" = yes ]; then
		printf F | cmp -s - "$tree/native-epoch.slot" || refuse 'epoch slot is not exactly F'
	else
		[ ! -e "$tree/native-epoch.slot" ] || refuse 'unexpected epoch slot'
	fi
}

discard() {
	rm -rf -- "$fixture"
	[ ! -e "$fixture" ] || refuse 'cannot remove a handed-off base'
}

publish() {
	[ -n "$receipts" ] || return 0
	(
		set -C
		printf 'ok\n' >"$base/tmp/$receipts/$1"
	) || refuse "cannot publish $1 exclusively"
	printf '%s\n' "$1" >>"$base/published"
}

if [ "$windows" = yes ]; then
	case "$phase" in
	rustc:* | cargo:-vV | cargo:build)
		own=$(CDPATH='' cd "${0%/*}" && pwd -P)
		[ "$own" = "$base/toolchain/bin" ] || refuse "ran the $tool on PATH, not the pinned toolchain's own"
		;;
	esac
fi

case "$phase" in
rustup:which)
	release=$(awk '$1 == "release:" { sub(/\r$/, "", $2); print $2 }' "$base/rustc-version")
	[ "$*" = "which --toolchain $release-$host rustc" ] || refuse 'unexpected rustup query'
	native_path "$base/toolchain/bin/rustc.exe"
	;;
rustc:-vV | cargo:-vV)
	[ "$#" -eq 1 ] || refuse 'unexpected version query'
	cat "$base/$tool-version"
	;;
rustc:--print)
	[ "$#" -eq 2 ] && [ "$2" = sysroot ] || refuse 'unexpected rustc query'
	native_path "$base/toolchain"
	;;
rustc:*)
	out='' engine_source=''
	while [ "$#" -gt 0 ]; do
		case "$1" in
		-o)
			[ "$#" -gt 1 ] || refuse 'missing engine output'
			out=$2
			shift
			;;
		*.rs) engine_source=$1 ;;
		esac
		shift
	done
	[ -n "$out" ] || refuse 'no engine output'
	[ -n "$engine_source" ] || refuse 'no engine source'
	engine_source=$(posix_path "$engine_source")
	if [ ! -f "$engine_source" ]; then
		printf 'error: cannot read %s\n' "$engine_source" >&2
		exit 1
	fi
	cmp -s -- "$base/repo/tests/proof/m0_fake_engine.rs" "$engine_source" || refuse 'compiled another engine source'
	out=$(posix_path "$out")
	native_copy "$out"
	;;
cargo:build)
	[ -n "$pin" ] || refuse 'no engine pin'
	[ -n "$git_pin" ] || refuse 'no Git pin'
	[ -n "$inner_pin" ] || refuse 'no inner Rustfmt pin'
	inner_pin=$(posix_path "$inner_pin")
	[ "$inner_pin" = "$base/toolchain/bin/rustfmt$suffix" ] || refuse 'inner Rustfmt is not from the pinned sysroot'
	[ -x "$inner_pin" ] || refuse 'inner Rustfmt is not executable'
	git_pin=$(posix_path "$git_pin")
	case "$git_pin" in /*) ;; *) refuse 'Git pin is not absolute' ;; esac
	[ -f "$git_pin" ] && [ -x "$git_pin" ] || refuse 'Git pin is not an executable file'
	if [ "$windows" = yes ]; then
		[ "${#epoch_pin}" -eq 48 ] || refuse 'epoch pin is not 48 digits'
		case "$epoch_pin" in *[!0-9a-f]*) refuse 'epoch pin is not lowercase hex' ;; esac
	else
		[ -z "$epoch_pin" ] || refuse 'unexpected epoch pin'
	fi
	pin=$(posix_path "$pin")
	inside "$pin" "$base" || refuse 'engine pin escaped the case'
	[ -f "$pin" ] && [ -x "$pin" ] || refuse 'engine pin is not an executable file'
	fixture=${pin%"/positive/bin/m0-fake-engine$suffix"}
	[ "$fixture" != "$pin" ] || refuse 'engine pin is not the positive fake engine'
	[ "${fixture%/*}" = "$base/tmp" ] || refuse 'build base is not a direct child of scratch'
	hex_leaf adh-m0- "${fixture##*/}" || refuse 'build base has a malformed name'
	printf '%s\n' "$pin" >"$base/pin"
	if env | grep adh-inherited >/dev/null; then refuse 'inherited build settings reached the pinned build'; fi
	case "$windows" in yes) build_temp=${TMP-} ;; no) build_temp=${TMPDIR-} ;; esac
	[ -n "$build_temp" ] || refuse 'build has no temp directory'
	build_temp=$(posix_path "$build_temp")
	[ -d "$build_temp" ] || refuse 'build temp directory is missing'
	inside "$build_temp" "$fixture" || refuse 'build temp directory is not private to the base'
	out='' target='' package='' bin='' manifest='' locked=no offline=${CARGO_NET_OFFLINE-}
	while [ "$#" -gt 0 ]; do
		case "$1" in
		--target-dir | --target | --package | -p | --bin | --profile | --manifest-path)
			[ "$#" -gt 1 ] || refuse "missing value for $1"
			;;
		esac
		case "$1" in
		--manifest-path)
			manifest=$2
			shift
			;;
		--manifest-path=*) manifest=${1#*=} ;;
		--target-dir)
			out=$2
			shift
			;;
		--target)
			target=$2
			shift
			;;
		--package | -p)
			package=$2
			shift
			;;
		--bin)
			bin=$2
			shift
			;;
		--profile)
			[ "$2" = dev ] || refuse 'build is not the dev profile'
			shift
			;;
		--release | -r | --profile=*) refuse 'build is not the dev profile' ;;
		--locked) locked=yes ;;
		--offline) offline=true ;;
		esac
		shift
	done
	if [ -n "$manifest" ]; then
		manifest=$(posix_path "$manifest")
		case "$manifest" in /*/Cargo.toml) ;; *) refuse 'manifest is not an absolute Cargo.toml' ;; esac
		workspace=$(CDPATH='' cd "${manifest%/*}" && pwd -P) || refuse 'manifest directory is missing'
	else
		workspace=$(pwd -P)
	fi
	[ "$workspace" = "$base/repo" ] || refuse 'built another workspace'
	[ "$target" = "$host" ] || refuse 'build target is not the native host'
	[ "$package" = harness ] || refuse 'wrong package'
	[ "$bin" = harness ] || refuse 'wrong binary'
	[ "$locked" = yes ] || refuse 'build is not locked'
	[ "$offline" = true ] || refuse 'build is not offline'
	[ -n "$out" ] || refuse 'no target directory'
	out=$(posix_path "$out")
	inside "$out" "$fixture" || refuse 'target directory is outside the base'
	case "$out/" in "$fixture/positive/"*) refuse 'target directory is inside the mode' ;; esac
	artifact=$out/$host/debug/harness$suffix
	[ ! -e "$artifact" ] || refuse 'target directory is stale'
	printf '%s\n' "$artifact" >"$base/artifact.path"
	case "$scenario" in missing-artifact) exit 0 ;; esac
	native_copy "$artifact"
	mkdir -p -- "$out/$host/debug/deps"
	ln -- "$artifact" "$out/$host/debug/deps/harness-recorded$suffix"
	case "$scenario" in build-fails) exit 17 ;; esac
	;;
cargo:nextest)
	printf '%s\n' "$#" "$@" >"$base/nextest.argv"
	[ -z "$pin$git_pin$inner_pin$epoch_pin" ] || refuse 'build pins reached Nextest'
	if [ -n "$receipts" ]; then
		hex_leaf adh-results- "$receipts" || refuse 'malformed receipt directory name'
		private_directory "$base/tmp/$receipts" || refuse 'receipt directory is not a private child of scratch'
		[ -z "$(ls -A "$base/tmp/$receipts")" ] || refuse 'receipt directory is not fresh'
		printf '%s\n' "$receipts" >"$base/nextest.receipts"
	fi
	prepare positive
	verify_positive
	: >"$base/dispatched"
	discard
	case "$scenario" in missing-task-result) ;; *) publish task.ok ;; esac
	prepare usage
	discard
	prepare refusal
	discard
	case "$scenario" in missing-refusal-result) ;; *) publish refusal.ok ;; esac
	: >"$base/nextest.done"
	case "$scenario" in original-gate-fails) exit 19 ;; esac
	;;
cargo:fmt | cargo:deny | cargo:clippy | shellcheck | shfmt | actionlint) ;;
*) exit 29 ;;
esac
RECORDER
	for tool in cargo rustc shellcheck shfmt actionlint; do
		plant_recorder "$case_dir/cargo/bin/$tool"
	done
	for tool in cargo rustc; do
		plant_recorder "$case_dir/toolchain/bin/$tool"
	done
	if [ "$windows" = yes ]; then plant_recorder "$case_dir/cargo/bin/rustup"; fi
}

plant_recorder() {
	cp -- "$case_dir/recorder" "$1"
	chmod 700 -- "$1"
	if [ "$windows" = yes ]; then
		cp -- "$root/native-recorder.exe" "$1.exe"
		chmod 700 -- "$1.exe"
	fi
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
	set --
	if [ "$windows" = yes ]; then
		for name in PROGRAMFILES 'PROGRAMFILES(X86)' PROGRAMDATA WINDIR PROCESSOR_ARCHITECTURE PATHEXT; do
			value=$(windows_setting "$name")
			set -- "$@" "$name=$value"
		done
	fi
	gate_status=0
	(
		cd "$case_dir/repo" || exit 2
		env -i PATH="$case_dir/cargo/bin:$system_path" HOME="$home" USERPROFILE="$home" \
			TMPDIR="$case_dir/tmp" TMP="$temp" TEMP="$temp" CARGO_HOME="$cargo_home" \
			RUSTUP_HOME="$rustup_home" LC_ALL=C SYSTEMROOT="$system_root" \
			COMSPEC="$comspec" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL="$empty_git_config" \
			"$@" "$real_just" check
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

isolated_case() {
	if [ -e "$case_dir/refusals" ]; then
		cat "$case_dir/refusals" >&2
		fail "$scenario: a recorder rejected the real preparation or gate"
	fi
	for helper in scripts/m0-acceptance-prepare.sh tests/proof/native/m0-acceptance-native.ps1; do
		[ -f "$case_dir/repo/$helper" ] || fail "$scenario: missing copied per-test helper $helper"
	done
	[ -s "$case_dir/nextest.receipts" ] || fail "$scenario: original gate did not receive a private receipt directory"
	[ ! -e "$case_dir/leaked-pin" ] || fail "$scenario: build pin escaped the pinned build"
	[ ! -e "$case_dir/leaked-root" ] || fail "$scenario: fixture coordinates escaped original Nextest"
	for leftover in "$case_dir"/tmp/adh-m0-*; do
		if [ -e "$leftover" ] || [ -L "$leftover" ]; then fail "$scenario: left a fixture base behind"; fi
	done
	for leftover in "$case_dir"/tmp/adh-results-*; do
		if [ -e "$leftover" ] || [ -L "$leftover" ]; then fail "$scenario: left a receipt directory behind"; fi
	done
}

rejected_setup() {
	[ -s "$case_dir/positive.prepare.status" ] || fail "$scenario: Nextest did not reach the real preparer"
	prepare_status=$(cat "$case_dir/positive.prepare.status")
	[ "$prepare_status" -gt 0 ] && [ "$prepare_status" -lt 126 ] ||
		fail "$scenario: expected the preparer to reject setup, got $prepare_status"
	[ ! -s "$case_dir/positive.prepared" ] || fail "$scenario: failed preparation still handed off a base"
	[ ! -e "$case_dir/dispatched" ] || fail "$scenario: dispatched after failed setup"
	[ ! -e "$case_dir/published" ] || fail "$scenario: published a receipt after failed setup"
}

completed_tests() {
	[ -e "$case_dir/dispatched" ] || fail "$scenario: positive fixture was not dispatched"
	[ -e "$case_dir/nextest.done" ] || fail "$scenario: recorded tests did not finish"
	printf '%s\n' "$@" >"$case_dir/expected.published"
	cmp -s -- "$case_dir/expected.published" "$case_dir/published" || fail "$scenario: wrong published receipts"
}

complete_case() {
	run_gate complete
	first=$(awk '$0 == "cargo:build" || $0 == "cargo:nextest" { print; exit }' "$case_dir/order")
	if [ "$first" = cargo:build ]; then
		fail 'M0_SELF_PREPARED_ORDER_MISSING: real just check built the pinned harness before the original Nextest gate'
	fi
	if [ "$gate_status" -ne 0 ]; then
		cat "$case_dir/gate.log" >&2
		if [ -e "$case_dir/refusals" ]; then cat "$case_dir/refusals" >&2; fi
		fail "fixture: real just check did not exit successfully"
	fi
	exact_nextest
	build_count=$(calls cargo:build)
	if [ "$build_count" -eq 0 ]; then
		printf '%s\n' 'observed: cargo nextest run --locked --workspace' >&2
		fail 'M0_PINNED_BUILD_PHASE_MISSING: real just check reached the unchanged Nextest gate without a pinned harness build'
	fi
	isolated_case
	completed_tests task.ok refusal.ok
	previous=0
	for phase in shellcheck shfmt cargo:deny cargo:fmt cargo:clippy cargo:nextest cargo:build; do
		current=$(position "$phase")
		[ "$previous" -lt "$current" ] || fail "$scenario: reordered $phase"
		previous=$current
	done
	actionlint_position=$(position actionlint)
	nextest_position=$(position cargo:nextest)
	[ "$actionlint_position" -lt "$nextest_position" ] || fail "$scenario: Nextest started before actionlint"
}

negative_case() {
	run_gate "$1"
	clippy_count=$(calls cargo:clippy)
	[ "$clippy_count" = 1 ] || fail "$scenario: original lint gate did not run"
	build_count=$(calls cargo:build)
	[ "$build_count" = "$2" ] || fail "$scenario: wrong build phase count"
	nextest_count=$(calls cargo:nextest)
	[ "$nextest_count" = "$3" ] || fail "$scenario: wrong Nextest phase count"
	exact_nextest
	isolated_case
	case "$scenario" in
	missing-fixture | build-fails | missing-artifact) rejected_setup ;;
	missing-task-result) completed_tests refusal.ok ;;
	missing-refusal-result) completed_tests task.ok ;;
	original-gate-fails) completed_tests task.ok refusal.ok ;;
	*) fail "fixture: unknown scenario $scenario" ;;
	esac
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
real_cargo=$(absolute_tool cargo)
system_path=/usr/bin:/bin:${real_git%/*}
tmp=$(posix_path "${TMPDIR:-/tmp}")
if [ "$windows" = yes ]; then
	real_sh=$(absolute_tool sh)
	real_pwsh=$(absolute_tool pwsh)
	system_path=$system_path:${real_pwsh%/*}
	tmp_native=$(cygpath -alm "$tmp")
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
"$real_cargo" -vV >"$root/cargo-version"
pinned_release=$(awk -F '"' '$1 == "channel = " { print $2 }' "$source/rust-toolchain.toml")
[ -n "$pinned_release" ] || fail 'fixture: no pinned Rust release'
for tool in rustc cargo; do
	awk -v release="$pinned_release" -v host="$native_host" '
		{ sub(/\r$/, "") }
		$0 == "release: " release { releases++ }
		$0 == "host: " host { hosts++ }
		END { exit !(releases == 1 && hosts == 1) }
	' "$root/$tool-version" || fail "fixture: $tool is not the pinned native release"
done
if [ "$windows" = yes ]; then build_native_recorder; fi
printf '%s\n' 4 nextest run --locked --workspace >"$root/expected-nextest.argv"

complete_case
negative_case missing-fixture 0 1
negative_case build-fails 1 1
negative_case missing-artifact 1 1
negative_case missing-task-result 1 1
negative_case missing-refusal-result 1 1
negative_case original-gate-fails 1 1
printf '%s\n' 'M0 Judge wiring: seven orchestration cases passed (no dispatch evidence)'
