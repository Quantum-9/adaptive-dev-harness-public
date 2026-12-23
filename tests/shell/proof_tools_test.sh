set -eu
LC_ALL=C
export LC_ALL

repo=$(CDPATH='' cd "$(dirname "$0")/../.." && pwd -P)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
trap 'exit 1' HUP INT TERM
system=$(uname -s)
passed=0
failed=0
hash=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
wrong_hash=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
kani_version=0.68.0
tlc_version=1.7.4
java_version=21.0.13+9
tlc_url=https://github.com/tlaplus/tlaplus/releases/download/v$tlc_version/tla2tools.jar
java_url=https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13%2B9
kani_url=https://github.com/model-checking/kani/releases/download/kani-$kani_version
proof=red_is_needed
full_proof=identity::proofs::$proof
source_file=docs/rules.md
rule='Red keeps the signal visible.'
limits='One signal with no concurrent writers.'
code=crates/identity/src/lib.rs
patch=tests/kani/identity/$proof.patch
GIT_CONFIG_GLOBAL=$scratch/gitconfig
GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM
printf '[user]\n\tname = Proof Tools Tester\n\temail = tester@example.invalid\n[core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n' >"$GIT_CONFIG_GLOBAL"

complain() {
	printf '%s\n' "$1"
	exit 1
}

write_fakes() {
	cat >"$FX/bin/uname" <<'FAKE'
#!/bin/sh
set -eu
case "$*" in
-s) cat "$FX/system" ;;
-m) cat "$FX/machine" ;;
*) exit 99 ;;
esac
FAKE
	cat >"$FX/bin/cygpath" <<'FAKE'
#!/bin/sh
set -eu
case "$*" in
'-u -S') printf '%s\n' "$FX/system directory" ;;
*) exit 99 ;;
esac
FAKE
	cat >"$FX/system directory/tar.exe" <<'FAKE'
#!/bin/sh
set -eu
for arg in "$@"; do
	if [ -f "$arg" ] && cmp -s "$arg" "$FX/windows.zip"; then
		printf 'system tar\n' >>"$FX/zip-extractions"
		exec tar "$@"
	fi
done
exit 99
FAKE
	cat >"$FX/bin/curl" <<'FAKE'
#!/bin/sh
set -eu
[ "$#" -eq 11 ]
[ "$1 $2 $3 $4 $5 $6 $7 $8 $9" = '-q --proto =https --tlsv1.2 --fail --silent --show-error --location --output' ]
shift 9
case $1 in
"$TMPDIR"/proof-tools.*/*) ;;
*) exit 98 ;;
esac
printf '%s\n' "$2" >>"$FX/downloads"
printf 'fake curl: %s\n' "$2" >&2
[ ! -f "$FX/download-fails" ] || exit 22
case $2 in
*/tla2tools.jar) asset=tlc.jar ;;
*/OpenJDK21U-jre_x64_linux_hotspot_21.0.13_9.tar.gz) asset=linux.tar.gz ;;
*/OpenJDK21U-jre_aarch64_mac_hotspot_21.0.13_9.tar.gz) asset=mac.tar.gz ;;
*/OpenJDK21U-jre_x64_windows_hotspot_21.0.13_9.zip) asset=windows.zip ;;
*/kani-0.68.0-*.tar.gz) asset=kani.tar.gz ;;
*) exit 97 ;;
esac
cp "$FX/$asset" "$1"
FAKE
	cat >"$FX/bin/sha256sum" <<'FAKE'
#!/bin/sh
set -eu
[ "$#" -eq 1 ]
printf 'sha256sum\n' >>"$FX/hashes"
if [ -f "$FX/wrong-hash" ] && ! cmp -s "$FX/tlc.jar" "$1"; then
	cat "$FX/wrong-hash"
else
	cat "$FX/hash"
fi
FAKE
	cat >"$FX/bin/shasum" <<'FAKE'
#!/bin/sh
set -eu
[ "$#" -eq 3 ] && [ "$1 $2" = '-a 256' ]
printf 'shasum\n' >>"$FX/hashes"
cat "$FX/hash"
FAKE
	cat >"$FX/bin/rustup" <<'FAKE'
#!/bin/sh
set -eu
printf '%s\n' "$*" >>"$FX/rustup-calls"
env >"$FX/env-rustup"
case "$*" in
'toolchain install nightly-fixture --profile minimal --component rust-src,llvm-tools,rustc-dev') printf 'fake rustup install\n' ;;
'show home') printf '%s\n' "$FX/rustup-home" ;;
*) exit 99 ;;
esac
FAKE
	cat >"$FX/bin/cargo" <<'FAKE'
#!/bin/sh
set -eu
case ${1-} in
fetch)
	[ "$*" = 'fetch --locked' ]
	case $PWD in
	"$TMPDIR"/kani.*/*) run_dir=${PWD%/*} ;;
	*) exit 96 ;;
	esac
	[ "${CARGO_HOME-}" = "$run_dir/cargo" ]
	grep -qx 'rust-version = "1.100"' Cargo.toml
	[ -f Cargo.lock ]
	printf '%s\n' "$run_dir" >"$FX/run-dir"
	env >"$FX/env-fetch"
	printf 'fetch\n' >>"$FX/kani-calls"
	if [ -f "$FX/fetch-fails" ]; then
		cat "$FX/fetch.log" >&2
		exit 19
	fi
	;;
metadata)
	printf '%s\n' "$@" >"$FX/metadata-args"
	[ "$#" -eq 5 ]
	[ "$2" = --locked ] && [ "$3" = --no-deps ] && [ "$4" = --format-version ] && [ "$5" = 1 ] || exit 99
	case $PWD in
	"$TMPDIR"/kani.*/*) run_dir=${PWD%/*} ;;
	*) exit 96 ;;
	esac
	[ "${CARGO_HOME-}" = "$run_dir/cargo" ]
	if [ -f "$FX/metadata-fails" ]; then
		cat "$FX/metadata.log" >&2
		exit 21
	fi
	target_kind=lib
	if [ -f "$FX/target-kind" ]; then
		IFS= read -r target_kind <"$FX/target-kind"
	fi
	package_id=path+file:///workspace/crates/identity#0.1.0
	printf '{"packages":[{"name":"identity","version":"0.1.0","id":"%s",' "$package_id"
	printf '"license":null,"license_file":null,"description":null,"source":null,"dependencies":[],"targets":['
	printf '{"kind":["bin"],"crate_types":["bin"],"name":"identity","src_path":"/workspace/crates/identity/src/main.rs","edition":"2021","doc":true,"doctest":false,"test":true},'
	if [ "$target_kind" = custom-build ]; then
		printf '{"kind":["custom-build"],"crate_types":["bin"],"name":"build-script-build","src_path":"/workspace/crates/identity/build.rs","edition":"2021","doc":false,"doctest":false,"test":false},'
		target_kind=lib
	fi
	printf '{"kind":["%s"],"crate_types":["%s"],"name":"identity","src_path":"/workspace/crates/identity/src/lib.rs","edition":"2021","doc":true,"doctest":true,"test":true}' "$target_kind" "$target_kind"
	printf '],"features":{},"manifest_path":"/workspace/crates/identity/Cargo.toml","metadata":null,"publish":null,'
	printf '"authors":[],"categories":[],"keywords":[],"readme":null,"repository":null,"homepage":null,"documentation":null,'
	printf '"edition":"2021","links":null,"default_run":null,"rust_version":null}],"workspace_members":["%s"],' "$package_id"
	printf '"workspace_default_members":["%s"],"resolve":null,"target_directory":"/workspace/target","build_directory":"/workspace/target","version":1,"workspace_root":"/workspace","metadata":null}\n' "$package_id"
	;;
check)
	: >"$FX/check-started"
	[ "$*" = 'check --locked --workspace' ]
	[ "${CARGO_NET_OFFLINE-}" = true ]
	case $PWD in
	"$TMPDIR"/kani.*/*) run_dir=${PWD%/*} ;;
	*) exit 96 ;;
	esac
	[ "${CARGO_HOME-}" = "$run_dir/cargo" ]
	[ "${CARGO_TARGET_DIR-}" = "$run_dir/build" ]
	[ "${CARGO_BUILD_BUILD_DIR-}" = "$run_dir/build" ]
	grep -qx 'rust-version = "1.100"' Cargo.toml
	[ -f Cargo.lock ]
	printf '%s\n' "$run_dir" >"$FX/run-dir"
	env >"$FX/env-check"
	printf 'check\n' >>"$FX/kani-calls"
	if [ -f "$FX/check-fails" ]; then
		cat "$FX/check.log" >&2
		exit 23
	fi
	mkdir -p "$CARGO_TARGET_DIR/debug/deps"
	sed "s|@COPY@|$PWD|g" "$FX/dep-template" >"$CARGO_TARGET_DIR/debug/deps/identity.d"
	;;
kani)
	shift
	exec cargo-kani "$@"
	;;
*) exit 99 ;;
esac
FAKE
	cat >"$FX/rustup-home/toolchains/nightly-fixture/bin/rustc" <<'FAKE'
#!/bin/sh
set -eu
[ "$*" = '--version' ]
cat "$FX/rustc-version"
FAKE
	cat >"$FX/kani-package/bin/kani-driver" <<'FAKE'
#!/bin/sh
set -eu
[ "${0##*/}" = cargo-kani ]
[ "${CARGO_NET_OFFLINE-}" = true ]
case $PWD in
"$TMPDIR"/kani.*/*) run_dir=${PWD%/*} ;;
*) exit 96 ;;
esac
[ "${CARGO_HOME-}" = "$run_dir/cargo" ]
printf '%s\n' "$run_dir" >"$FX/run-dir"
grep -qx 'rust-version = "1.100"' Cargo.toml
if grep -Fxq '    false' crates/identity/src/lib.rs ||
	{ [ -f crates/identity/src/sub/shipped.rs ] && grep -Fxq '    false' crates/identity/src/sub/shipped.rs; } ||
	{ [ -f 'crates/identity/src/sub/shipped file.rs' ] && grep -Fxq '    false' 'crates/identity/src/sub/shipped file.rs'; }; then
	harness=
	package=
	for arg in "$@"; do
		case $arg in
		identity::proofs::red_is_needed | --harness=identity::proofs::red_is_needed) harness=full ;;
		identity | --package=identity) package=identity ;;
		esac
	done
	[ "$harness:$package" = full:identity ]
	printf 'planted\n' >>"$FX/kani-calls"
	run=planted
else
	printf 'baseline\n' >>"$FX/kani-calls"
	run=baseline
fi
env >"$FX/env-$run"
if [ -x "$FX/hang" ]; then
	exec "$FX/hang"
fi
cat "$FX/$run.log"
IFS= read -r status <"$FX/$run.status"
exit "$status"
FAKE
	cat >"$FX/java" <<'FAKE'
#!/bin/sh
set -eu
[ "$#" -eq 13 ]
[ "$1" = -XX:+UseParallelGC ] && [ "$2" = -cp ]
case $3 in
/*/tla2tools.jar|?:/*/tla2tools.jar) [ -f "$3" ] ;;
*) exit 99 ;;
esac
[ "$4 $5 $6 $7 $8 $9" = 'tlc2.TLC -workers 1 -coverage 1 -config' ]
shift 9
[ "$2" = -metadir ]
[ -f "${4-}" ]
case "$PWD" in
*/target/tla/*) ;;
*) exit 98 ;;
esac
[ -z "${JAVA_TOOL_OPTIONS+x}${JDK_JAVA_OPTIONS+x}${_JAVA_OPTIONS+x}" ]
config=${1##*/}
printf '%s\n' "$config" >>"$FX/tlc-calls"
if [ -x "$FX/hang" ]; then
	exec "$FX/hang"
fi
cat "$FX/$config.log"
IFS= read -r status <"$FX/$config.status"
exit "$status"
FAKE
	chmod +x "$FX/bin/"* "$FX/system directory/tar.exe" \
		"$FX/rustup-home/toolchains/nightly-fixture/bin/rustc" "$FX/kani-package/bin/kani-driver" "$FX/java"
}

fixture() {
	FX=$scratch/$case_name
	export FX
	mkdir -p "$FX/bin" "$FX/project/.config" "$FX/system directory" "$FX/tmp" \
		"$FX/rustup-home/toolchains/nightly-fixture/bin" "$FX/kani-package/bin"
	TMPDIR=$(CDPATH='' cd "$FX/tmp" && pwd -P)
	PATH=$FX/bin:$PATH
	export PATH TMPDIR
	cd "$FX/project"
	git init -q
	cp -R "$repo/scripts" scripts
	printf '%s\n' Linux >"$FX/system"
	printf '%s\n' x86_64 >"$FX/machine"
	printf '%s  fixture\n' "$hash" >"$FX/hash"
	printf '%s\n' 'rustc fixture compiler' >"$FX/rustc-version"
	printf '%s\n' 'nightly-fixture' >"$FX/kani-package/rust-toolchain-version"
	cp "$FX/rustc-version" "$FX/kani-package/rustc-version"
	printf '%s\n' 'fake TLC jar' >"$FX/tlc.jar"
	for triple in x86_64-unknown-linux-gnu aarch64-apple-darwin x86_64-pc-windows-msvc; do
		printf 'kani %s %s %s\ntlc %s %s %s\ntemurin-jre %s %s %s\n' \
			"$kani_version" "$triple" "$hash" "$tlc_version" "$triple" "$hash" \
			"$java_version" "$triple" "$hash"
	done >.config/pins.txt
	: >"$FX/downloads"
	: >"$FX/hashes"
	: >"$FX/rustup-calls"
	: >"$FX/tlc-calls"
	: >"$FX/kani-calls"
	write_fakes
}

run() {
	command_name=$1
	shift
	if sh "scripts/$command_name.sh" "$@" >"$FX/stdout" 2>"$FX/stderr"; then
		status=0
	else
		status=$?
	fi
}

equal_file() {
	if ! cmp -s "$1" "$2"; then
		printf 'expected %s:\n' "${2##*/}"
		cat "$2"
		printf 'actual %s:\n' "${1##*/}"
		cat "$1"
		exit 1
	fi
}

download_dir_removed() {
	remaining=$(ls -A "$TMPDIR")
	[ -z "$remaining" ] || complain "private download directory remains: $remaining"
}

lines() {
	compared=$1
	shift
	printf '%s\n' "$@" >"$FX/expected"
	equal_file "$compared" "$FX/expected"
}

expect_status() {
	if [ "$status" -ne "$1" ]; then
		cat "$FX/stderr"
		complain "exit status $status, expected $1"
	fi
}

usage_error() {
	tool=$1
	message=$2
	shift 2
	run "$tool" "$@"
	expect_status 2
	equal_file "$FX/stdout" /dev/null
	lines "$FX/stderr" "$tool: $message"
}

install_error() {
	message=$1
	shift
	run proof-tools "$@"
	expect_status 1
	equal_file "$FX/stdout" /dev/null
	lines "$FX/stderr" "$message"
}

success() {
	expect_status 0
	equal_file "$FX/stderr" /dev/null
	if [ "$#" -eq 0 ]; then
		equal_file "$FX/stdout" /dev/null
	else
		lines "$FX/stdout" "$@"
	fi
}

java_archive() {
	mkdir -p "$FX/jre/bin" "$FX/jre/Contents/Home/bin"
	cp "$FX/java" "$FX/jre/bin/java"
	cp "$FX/java" "$FX/jre/bin/java.exe"
	cp "$FX/java" "$FX/jre/Contents/Home/bin/java"
	case $1 in
	linux | mac) tar -czf "$FX/$1.tar.gz" -C "$FX" jre ;;
	windows) tar -cf "$FX/windows.zip" -C "$FX" jre ;;
	esac
}

kani_archive() {
	tar -czf "$FX/kani.tar.gz" -C "$FX" kani-package
}

installer_platform() {
	printf '%s\n' "$1" >"$FX/system"
	printf '%s\n' "$2" >"$FX/machine"
	java_archive "$3"
	run proof-tools tlc
	success
	lines "$FX/downloads" "$tlc_url" "$java_url/OpenJDK21U-jre_${4}_hotspot_21.0.13_9.$5"
	lines "$FX/hashes" "$6" "$6"
	if [ "$3" = windows ]; then
		lines "$FX/zip-extractions" 'system tar'
	fi
	lines "target/proof-tools/tlc-$tlc_version/.sha256" "$hash"
	lines "target/proof-tools/temurin-jre-$java_version/.sha256" "$hash"
	equal_file "target/proof-tools/tlc-$tlc_version/tla2tools.jar" "$FX/tlc.jar"
	equal_file "target/proof-tools/temurin-jre-$java_version/$7" "$FX/java"
	download_dir_removed
}

installer_custom_folder() {
	java_archive linux
	run proof-tools tlc custom-tools
	success
	lines "$FX/downloads" "$tlc_url" "$java_url/OpenJDK21U-jre_x64_linux_hotspot_21.0.13_9.tar.gz"
	lines "$FX/hashes" sha256sum sha256sum
	lines "custom-tools/tlc-$tlc_version/.sha256" "$hash"
	lines "custom-tools/temurin-jre-$java_version/.sha256" "$hash"
	equal_file "custom-tools/tlc-$tlc_version/tla2tools.jar" "$FX/tlc.jar"
	equal_file "custom-tools/temurin-jre-$java_version/bin/java" "$FX/java"
	grep -Fxq "fake curl: $tlc_url" custom-tools/install.log
	[ ! -e target/proof-tools ] || complain 'default folder was created'
	download_dir_removed
}

unsupported_platform() {
	printf '%s\n' FreeBSD >"$FX/system"
	install_error 'proof-tools: unsupported platform FreeBSD-x86_64' tlc
	equal_file "$FX/downloads" /dev/null
}

windows_refuses_kani() {
	printf '%s\n' "$1" >"$FX/system"
	install_error 'proof-tools: Kani does not run on Windows itself' kani
	equal_file "$FX/downloads" /dev/null
}

download_failure() {
	: >"$FX/download-fails"
	install_error "proof-tools: download failed: $tlc_url" tlc
	lines "$FX/downloads" "$tlc_url"
	grep -Fxq "fake curl: $tlc_url" target/proof-tools/install.log
	equal_file "$FX/hashes" /dev/null
	download_dir_removed
}

hash_failure() {
	java_archive linux
	java_linux_url=$java_url/OpenJDK21U-jre_x64_linux_hotspot_21.0.13_9.tar.gz
	java_dir=target/proof-tools/temurin-jre-$java_version
	mkdir -p "$java_dir"
	printf '%s\n' old >"$java_dir/original"
	printf '%s  fixture\n' "$wrong_hash" >"$FX/wrong-hash"
	cat >"$FX/bin/tar" <<'FAKE'
#!/bin/sh
printf 'unpacked\n' >>"$FX/unpack"
exit 99
FAKE
	chmod +x "$FX/bin/tar"
	install_error "proof-tools: sha256 mismatch for $java_linux_url" tlc
	lines "$FX/downloads" "$tlc_url" "$java_linux_url"
	[ ! -e "$FX/unpack" ] || complain 'wrong-hash archive reached tar'
	[ ! -e "$java_dir/bin/java" ] || complain 'wrong-hash archive was unpacked'
	[ ! -e "$java_dir/.sha256" ] || complain 'wrong-hash archive became installed'
	lines "$java_dir/original" old
	download_dir_removed
}

resume_install() {
	java_dir=target/proof-tools/temurin-jre-$java_version
	mkdir -p "$java_dir/bin"
	printf 'partial\n' >"$java_dir/bin/java"
	printf 'partial\n' >"$java_dir/partial-only"
	installer_platform Linux x86_64 linux x64_linux tar.gz sha256sum bin/java
	[ ! -e "$java_dir/partial-only" ] || complain 'partial install directory was reused'
}

reuse_install() {
	installer_platform Linux x86_64 linux x64_linux tar.gz sha256sum bin/java
	: >"$FX/downloads"
	: >"$FX/hashes"
	: >"$FX/download-fails"
	run proof-tools tlc
	success
	equal_file "$FX/downloads" /dev/null
	equal_file "$FX/hashes" /dev/null
}

kani_install() {
	case $system in
	MINGW* | MSYS*)
		MSYS=winsymlinks:lnk
		export MSYS
		;;
	esac
	kani_archive
	install_dir=target/proof-tools/kani-$kani_version
	case $1 in
	mismatch)
		printf '%s\n' 'rustc wrong compiler' >"$FX/rustc-version"
		install_error "proof-tools: Kani's compiler is 'rustc wrong compiler', expected 'rustc fixture compiler'" kani
		;;
	reuse)
		run proof-tools kani
		success
		run proof-tools kani
		success
		[ -L "$install_dir/toolchain" ] && [ "$install_dir/toolchain" -ef "$FX/rustup-home/toolchains/nightly-fixture" ]
		[ -L "$install_dir/bin/cargo-kani" ] && [ "$install_dir/bin/cargo-kani" -ef "$install_dir/bin/kani-driver" ]
		lines "$install_dir/.sha256" "$hash"
		lines "$FX/rustup-calls" \
			'toolchain install nightly-fixture --profile minimal --component rust-src,llvm-tools,rustc-dev' 'show home' \
			'toolchain install nightly-fixture --profile minimal --component rust-src,llvm-tools,rustc-dev' 'show home'
		;;
	esac
	lines "$FX/downloads" "$kani_url/kani-$kani_version-x86_64-unknown-linux-gnu.tar.gz"
}
failure() {
	expected_reason=$1
	log=${2-}
	expect_status 1
	equal_file "$FX/stdout" /dev/null
	IFS= read -r actual_reason <"$FX/stderr" || complain 'missing diagnostic'
	[ "$actual_reason" = "$expected_reason" ] || complain "expected '$expected_reason', got '$actual_reason'"
	if [ -z "$log" ]; then
		lines "$FX/stderr" "$expected_reason"
		return
	fi
	printf '%s\n' "$expected_reason" >"$FX/expected-error"
	sed -n '2p' "$FX/stderr" >"$FX/log-heading"
	IFS= read -r heading <"$FX/log-heading" || complain 'missing log heading'
	case $heading in
	'last 40 lines of '*:)
		log_path=${heading#last 40 lines of }
		log_path=${log_path%:}
		[ -f "$log_path" ] || complain "reported log is missing: $log_path"
		if [ "${3-}" = marker ]; then
			grep -Fxq -f "$log" "$log_path" || complain 'the log did not confirm that both processes survived TERM'
			log=$log_path
		else
			equal_file "$log_path" "$log"
		fi
		printf '%s\n' "$heading" >>"$FX/expected-error"
		;;
	*) complain "invalid log heading '$heading'" ;;
	esac
	tail -n 40 "$log" >>"$FX/expected-error"
	equal_file "$FX/stderr" "$FX/expected-error"
}

write_kani_log() {
	printf 'Checking harness %s...\n\nVERIFICATION RESULT:\n' "$1"
	if [ "$2" = SUCCESSFUL ]; then
		printf ' ** 0 of 4 failed\n'
	else
		printf ' ** 1 of 4 failed\nFailed Checks: "%s"\n' "$4"
	fi
	if [ "$3" != absent ]; then
		printf '\n ** %s of 1 cover properties satisfied\n' "$3"
	fi
	printf '\n\nVERIFICATION:- %s\nVerification Time: 0.0149079s\n\n' "$2"
}

write_kani_failed_summary() {
	printf 'Manual Harness Summary:\nVerification failed for - %s\nComplete - 0 successfully verified harnesses, 1 failures, 1 total.\n' "$1"
}

timeout_fixture() {
	if limit_command=$(command -v timeout); then
		limiter='timeout'
	else
		limiter='perl'
		limit_command=$(command -v perl)
		cat >"$FX/FixtureAlarm.pm" <<'FAKE'
BEGIN {
    *CORE::GLOBAL::alarm = sub {
        my ($seconds) = @_;
        return CORE::alarm($seconds) if $seconds != 600;
        open my $used, '>', "$ENV{FX}/limit-used" or die $!;
        print {$used} "perl\n";
        close $used or die $!;
        return CORE::alarm(1);
    };
}
1;
FAKE
	fi
	export limit_command
	cat >"$FX/bin/$limiter" <<'FAKE'
#!/bin/sh
set -eu
case ${0##*/} in
timeout)
	[ "$1 $2 $3" = '-s KILL 600' ]
	shift 3
	printf 'timeout\n' >"$FX/limit-used"
	set -- -s KILL 1 "$@"
	;;
perl) set -- -I "$FX" -MFixtureAlarm "$@" ;;
esac
{
	if "$limit_command" "$@" 2>&3; then
		result=0
	else
		result=$?
	fi
} 3>&2 2>/dev/null
printf '%s\n' "$result" >"$FX/limit-status"
exit "$result"
FAKE
	cat >"$FX/hang" <<'FAKE'
#!/bin/sh
set -eu
trap '' TERM
printf '%s\n' "$$" >"$FX/parent.pid"
sh -c 'set -eu; trap "" TERM; printf "%s\n" "$$" >"$FX/child.pid"; sleep 4' &
child=$!
attempt=0
while [ ! -s "$FX/child.pid" ]; do
	[ "$attempt" -lt 10 ] || exit 99
	attempt=$((attempt + 1))
	sleep 0.05
done
IFS= read -r child_pid <"$FX/child.pid"
[ "$child_pid" = "$child" ]
kill -0 "$$" "$child"
kill -s TERM "$$" "$child"
kill -0 "$$" "$child"
printf 'fixture parent and child survived TERM\n'
wait "$child"
printf 'fixture exited naturally\n' >"$FX/limit-missed"
FAKE
	chmod +x "$FX/bin/$limiter" "$FX/hang"
	printf 'fixture parent and child survived TERM\n' >"$FX/hang.log"
}

timeout_failure() {
	expect_status 1
	lines "$FX/limit-used" "$limiter"
	IFS= read -r limit_status <"$FX/limit-status" || complain 'the limit did not return a status'
	[ "$limit_status" -ne 0 ] || complain 'the limit returned success'
	[ ! -e "$FX/limit-missed" ] || complain 'the process exited naturally'
	for process in parent child; do
		IFS= read -r pid <"$FX/$process.pid" || complain "the $process never started"
		if kill -0 "$pid" 2>/dev/null; then
			case $system in
			MINGW* | MSYS*) ;;
			*)
				if process_state=$(ps -o state= -p "$pid"); then
					case $process_state in
					*Z*) continue ;;
					esac
				else
					if ! kill -0 "$pid" 2>/dev/null; then continue; fi
				fi
				;;
			esac
			complain "the $process survived the limit"
		fi
	done
	failure "$1 (exit $limit_status)" "$FX/hang.log" marker
}

write_patch() {
	destination=$1
	changed_file=$2
	mkdir -p "$(dirname "$destination")"
	printf 'Rule: %s\nSource: %s\nLimits: %s\n\n' "$rule" "$source_file" "$limits" >"$destination"
	git diff -- "$changed_file" >>"$destination"
	git checkout -- "$changed_file"
}

kani_fixture() {
	kani_archive
	mkdir -p crates/identity/src tests/kani/identity docs
	printf '[workspace]\nmembers = ["crates/identity"]\n\n[workspace.package]\nrust-version = "1.100.1"\n' >Cargo.toml
	printf 'version = 4\n' >Cargo.lock
	printf '[package]\nname = "identity"\nversion = "0.1.0"\nedition = "2021"\n' >crates/identity/Cargo.toml
	cat >"$code" <<'FIXTURE'
#[cfg(kani)]
mod proofs;

pub fn visible() -> bool {
    true
}
FIXTURE
	cat >crates/identity/src/proofs.rs <<'FIXTURE'
#![cfg(kani)]
#[kani::proof]
fn red_is_needed() {
    kani::cover!(super::visible());
    assert!(super::visible(), "proof: Red keeps the signal visible.");
}
FIXTURE
	printf '%s\n' "$rule" >"$source_file"
	printf 'crates/identity/src/lib.rs:\n' >"$FX/dep-template"
	git add Cargo.toml Cargo.lock crates docs
	sed 's/^    true$/    false/' "$code" >"$FX/changed"
	cp "$FX/changed" "$code"
	write_patch "$patch" "$code"
	write_kani_log "$full_proof" SUCCESSFUL 1 >"$FX/baseline.log"
	printf 'Manual Harness Summary:\nComplete - 1 successfully verified harnesses, 0 failures, 1 total.\n' >>"$FX/baseline.log"
	write_kani_log "$full_proof" FAILED 0 "proof: $rule" >"$FX/planted.log"
	write_kani_failed_summary "$full_proof" >>"$FX/planted.log"
	printf '0\n' >"$FX/baseline.status"
	printf '1\n' >"$FX/planted.status"
}

kani_case() {
	kani_fixture
	diagnostic=
	log=
	link_path=
	proof_file=crates/identity/src/proofs.rs
	case $1 in
	head)
		git add -A
		git commit -qm fixture
		printf 'uncommitted\n' >Cargo.toml
		rm "$patch"
		;;
	dirty-pins | dirty-script | dirty-proof-tools-script | missing-kani-proofs-script | dirty-source | dirty-kani-script)
		if [ "$1" = dirty-kani-script ]; then
			diagnostic='scripts/kani.sh differs from HEAD'
		fi
		;;
	wrapped) printf 'Red keeps  the\nsignal visible.\n' >"$source_file" ;;
	rust-version)
		printf '[workspace]\n' >Cargo.toml
		diagnostic='cannot find rust-version'
		;;
	cargo-config-toml | cargo-config)
		parent_dir=$FX/parent
		mkdir -p "$parent_dir/.cargo" "$parent_dir/tmp"
		config_name=.cargo/config
		if [ "$1" = cargo-config-toml ]; then config_name=.cargo/config.toml; fi
		printf '\n' >"$parent_dir/$config_name"
		TMPDIR=$(CDPATH='' cd "$parent_dir/tmp" && pwd -P)
		export TMPDIR
		parent_real=$(CDPATH='' cd "$parent_dir" && pwd -P)
		diagnostic="$parent_real/$config_name would change the build"
		;;
	head-cargo-dir | similar-cargo-dir | head-target-dir | similar-target-dir)
		mkdir -p "$(dirname "$2")"
		: >"$2"
		if [ "$#" -eq 3 ]; then
			mkdir -p "$(dirname "$3")"
			: >"$3"
		fi
		if [ "$1" = head-cargo-dir ] || [ "$1" = head-target-dir ]; then
			diagnostic="$2 would change the build"
			{
				cat <<'FIXTURE'
printf 'ran\n' >"$FX/archived-kani-proofs-ran"
FIXTURE
				cat scripts/kani-proofs.sh
			} >"$FX/changed"
			cp "$FX/changed" scripts/kani-proofs.sh
		fi
		;;
	kani-outside)
		printf '%s\n' 'pub fn kani() {}' >crates/identity/src/extra.rs
		diagnostic='crates/identity/src/extra.rs:1 uses kani outside a proofs module'
		;;
	judge-mutants-allowed)
		mkdir -p crates/judge/src
		printf '    const PROOFS_ONLY: &[u8] = b"#![cfg(kani)]";\n' >crates/judge/src/mutants.rs
		;;
	judge-mutants-extra)
		mkdir -p crates/judge/src
		printf 'const PROOFS_ONLY: &[u8] = b"#![cfg(kani)]"; // extra\n' >crates/judge/src/mutants.rs
		diagnostic='crates/judge/src/mutants.rs:1 uses kani outside a proofs module'
		;;
	judge-mutants-wrong-file)
		printf 'const PROOFS_ONLY: &[u8] = b"#![cfg(kani)]";\n' >crates/identity/src/extra.rs
		diagnostic='crates/identity/src/extra.rs:1 uses kani outside a proofs module'
		;;
	stub)
		printf '\nfn stub() {}\n' >>crates/identity/src/proofs.rs
		diagnostic='crates/identity/src/proofs.rs replaces code'
		;;
	hidden-proof)
		if [ "$2" = undeclared ]; then
			mkdir -p crates/identity/src/unused
			proof_file=crates/identity/src/unused/proofs.rs
			printf '%s\n' '#![cfg(kani)]' >"$proof_file"
		fi
		printf '%s\n' '#[kani::proof]' >>"$proof_file"
		case $2 in
		feature)
			printf '\n[features]\noptional = []\n' >>crates/identity/Cargo.toml
			printf '%s\n' '#[cfg(feature = "optional")]' >>"$proof_file"
			;;
		cfg) printf '%s\n' '#[cfg(any())]' >>"$proof_file" ;;
		esac
		printf '%s\n' 'fn hidden_case() {' '    kani::cover!(true);' '}' >>"$proof_file"
		diagnostic='hidden_case did not run'
		log=$FX/baseline.log
		;;
	archive-ignore)
		hidden_file=crates/identity/src/unused/proofs.rs
		hidden_patch=tests/kani/identity/hidden_case.patch
		mkdir -p "${hidden_file%/*}"
		printf '%s\n' '#![cfg(kani)]' '#[kani::proof]' 'fn hidden_case() {' '    kani::cover!(true);' '}' >"$hidden_file"
		cp "$patch" "$hidden_patch"
		printf '%s export-ignore\n' "$hidden_file" "$hidden_patch" >.gitattributes
		diagnostic='the copy differs from HEAD'
		;;
	archive-subst)
		printf '%s\n' "\$Format:%H\$" >docs/archive.md
		printf '%s\n' 'docs/archive.md export-subst' >.gitattributes
		diagnostic='the copy differs from HEAD'
		;;
	link-proof)
		link_path=crates/identity/src/unused/proofs.rs
		link_target=../proofs.rs
		mkdir -p "${link_path%/*}"
		printf '%s\n' '#[cfg(kani)]' 'mod proofs;' >crates/identity/src/unused/mod.rs
		{
			printf '%s\n' '#[cfg(any())]' 'mod unused;' ''
			cat "$code"
		} >"$FX/changed"
		cp "$FX/changed" "$code"
		diagnostic="$link_path is not an ordinary file"
		;;
	link-elsewhere)
		link_path=docs/link.md
		link_target=rules.md
		diagnostic="$link_path is not an ordinary file"
		;;
	inherited-git | replaced-git) ;;
	proof-header)
		sed '1d' "$proof_file" >"$FX/changed"
		cp "$FX/changed" "$proof_file"
		diagnostic="$proof_file does not start with #![cfg(kani)]"
		;;
	proof-form)
		printf '%s\n' "$2" >>"$proof_file"
		diagnostic="$proof_file:7 is not a readable proof"
		;;
	contract-shown)
		sed '2s/\[kani::proof\]/[kani::proof_for_contract(super::visible)]/' "$proof_file" >"$FX/changed"
		cp "$FX/changed" "$proof_file"
		diagnostic="$proof_file:2 is not a readable proof"
		;;
	contract-hidden)
		printf '%s\n' '#[kani::proof_for_contract(super::visible)]' '#[cfg(any())]' 'fn hidden_case() {' '    kani::cover!(true);' '}' >>"$proof_file"
		diagnostic="$proof_file:7 is not a readable proof"
		;;
	proof-parameters)
		sed 's/^fn red_is_needed() {/fn red_is_needed(value: bool) {/' "$proof_file" >"$FX/changed"
		cp "$FX/changed" "$proof_file"
		diagnostic="$proof_file:3 is not a readable proof"
		;;
	proof-attributes)
		{
			sed -n '1,2p' "$proof_file"
			printf '%s\n' '#[cfg(all())]' '#[cfg(not(any()))]'
			sed '1,2d' "$proof_file"
		} >"$FX/changed"
		cp "$FX/changed" "$proof_file"
		;;
	proof-only-helper)
		helper=crates/identity/src/helper.rs
		printf 'pub fn helper() -> bool {\n    true\n}\n' >"$helper"
		git add -- "$helper"
		sed 's/^    true$/    false/' "$helper" >"$FX/changed"
		cp "$FX/changed" "$helper"
		write_patch "$patch" "$helper"
		diagnostic="$proof.patch changes $helper, not the code"
		;;
	shipped-subfolder)
		sub_file=$2
		mkdir -p "${sub_file%/*}"
		printf 'pub fn shipped() -> bool {\n    true\n}\n' >"$sub_file"
		git add -- "$sub_file"
		sed 's/^    true$/    false/' "$sub_file" >"$FX/changed"
		cp "$FX/changed" "$sub_file"
		write_patch "$patch" "$sub_file"
		printf '%s\n' "$3" >"$FX/dep-template"
		;;
	rename | copy)
		from=docs/transfer.rs
		to=crates/identity/src/transfer.rs
		printf 'pub fn transferred() {}\n' >"$from"
		printf '%s\n' "diff --git a/$from b/$to" 'similarity index 100%' "$1 from $from" "$1 to $to" >>"$patch"
		diagnostic="$proof.patch renames or copies a file"
		;;
	ordinary-reference)
		printf '%s\n' "$2" >crates/identity/src/extra.rs
		diagnostic='crates/identity/src/extra.rs:1 uses kani outside a proofs module'
		;;
	planted-reference)
		sed 's/^    true$/    false/' "$code" >"$FX/changed"
		cp "$FX/changed" "$code"
		printf '%s\n' "$2" >>"$code"
		write_patch "$patch" "$code"
		diagnostic="$code:7 uses kani outside a proofs module"
		;;
	fetch)
		: >"$FX/fetch-fails"
		diagnostic='could not fetch dependencies'
		log=$FX/fetch.log
		printf '%s\n' 'fake Cargo could not fetch the locked dependencies' >"$log"
		;;
	metadata-kind)
		printf '%s\n' "$2" >"$FX/target-kind"
		diagnostic='a package of ours runs code during the build'
		;;
	metadata-fails)
		: >"$FX/metadata-fails"
		diagnostic='could not read the packages'
		log=$FX/metadata.log
		n=1
		while [ "$n" -le 43 ]; do
			printf 'metadata error line %s\n' "$n"
			n=$((n + 1))
		done >"$log"
		;;
	metadata-ordinary) ;;
	check-fails)
		: >"$FX/check-fails"
		diagnostic='could not build the shipped code'
		log=$FX/check.log
		printf '%s\n' 'fake Cargo could not check the shipped code' >"$log"
		;;
	empty-deps)
		: >"$FX/dep-template"
		diagnostic='cannot read what the build compiled'
		;;
	env-isolation) ;;
	whole-fail)
		n=1
		while [ "$n" -le 43 ]; do
			printf 'compiler output line %s\n' "$n"
			n=$((n + 1))
		done >"$FX/baseline.log"
		printf '9\n' >"$FX/baseline.status"
		diagnostic='the proofs did not pass (exit 9)'
		log=$FX/baseline.log
		;;
	no-proofs)
		printf 'Complete - 0 successfully verified harnesses, 0 failures, 0 total.\n' >"$FX/baseline.log"
		diagnostic='no proofs'
		log=$FX/baseline.log
		;;
	bad-report)
		printf 'Complete - 2 successfully verified harnesses, 0 failures, 2 total.\n' >>"$FX/baseline.log"
		diagnostic="cannot read Kani's report"
		log=$FX/baseline.log
		;;
	no-cover | unreachable-cover)
		cover=absent
		if [ "$1" = unreachable-cover ]; then cover=0; fi
		write_kani_log "$full_proof" SUCCESSFUL "$cover" >"$FX/baseline.log"
		printf 'Complete - 1 successfully verified harnesses, 0 failures, 1 total.\n' >>"$FX/baseline.log"
		diagnostic="$proof proves nothing: no cover property, or one that cannot happen"
		log=$FX/baseline.log
		;;
	duplicate-proof)
		write_kani_log "$full_proof" SUCCESSFUL 1 >"$FX/baseline.log"
		write_kani_log "second::proofs::$proof" SUCCESSFUL 1 >>"$FX/baseline.log"
		printf 'Complete - 2 successfully verified harnesses, 0 failures, 2 total.\n' >>"$FX/baseline.log"
		diagnostic="two proofs are named $proof"
		log=$FX/baseline.log
		;;
	missing-patch)
		rm "$patch"
		diagnostic="$proof has no planted bug"
		;;
	orphan-patch)
		orphan=tests/kani/identity/unmatched.patch
		cp "$patch" "$orphan"
		diagnostic="$orphan has no proof"
		;;
	duplicate-patch)
		mkdir -p tests/kani/second
		cp "$patch" "tests/kani/second/$proof.patch"
		diagnostic="two planted bugs for $proof"
		;;
	missing-rule)
		sed '/^Rule: /d' "$patch" >"$FX/changed"
		cp "$FX/changed" "$patch"
		diagnostic="$patch needs one Rule line"
		;;
	empty-source)
		sed 's/^Source: .*$/Source: /' "$patch" >"$FX/changed"
		cp "$FX/changed" "$patch"
		diagnostic="$patch needs one Source line"
		;;
	duplicate-limits)
		printf 'Limits: Twice.\n' >"$FX/changed"
		cat "$patch" >>"$FX/changed"
		cp "$FX/changed" "$patch"
		diagnostic="$patch needs one Limits line"
		;;
	different-rule)
		printf 'Red starts a different signal.\n' >"$source_file"
		diagnostic="the rule of $proof is not in $source_file"
		;;
	patch-edits-proof)
		proof_file=crates/identity/src/proofs.rs
		printf '\nfn unrelated() {}\n' >>"$proof_file"
		write_patch "$patch" "$proof_file"
		diagnostic="$proof.patch changes $proof_file, not the code"
		;;
	patch-does-not-apply)
		sed 's/^    true$/    false == false/' "$code" >"$FX/changed"
		cp "$FX/changed" "$code"
		diagnostic="cannot plant $patch"
		;;
	compile-error)
		printf 'error[E0308]: mismatched types\n' >"$FX/planted.log"
		diagnostic="$proof did not catch its planted bug"
		log=$FX/planted.log
		;;
	other-check)
		write_kani_log "$full_proof" FAILED 0 'unwinding assertion loop 0' >"$FX/planted.log"
		write_kani_failed_summary "$full_proof" >>"$FX/planted.log"
		diagnostic="$proof did not catch its planted bug"
		log=$FX/planted.log
		;;
	wrong-proof)
		write_kani_log "$full_proof" FAILED 0 "proof: $rule" >"$FX/planted.log"
		write_kani_failed_summary identity::proofs::different_proof >>"$FX/planted.log"
		diagnostic="$proof did not catch its planted bug"
		log=$FX/planted.log
		;;
	timeout) timeout_fixture ;;
	esac
	if [ "$1" != head ]; then
		git add -A
		if [ -n "$link_path" ]; then
			printf '%s' "$link_target" >"$FX/link-target"
			link_blob=$(git hash-object -w "$FX/link-target")
			git update-index --add --cacheinfo "120000,$link_blob,$link_path"
		fi
		git commit -qm fixture
	fi
	case $1 in
	dirty-pins) sed "s/$hash/$wrong_hash/g" .config/pins.txt >"$FX/changed" && cp "$FX/changed" .config/pins.txt ;;
	dirty-script)
		printf '#!/bin/sh\nprintf "ran\\n" >"%s"\nexit 77\n' "$FX/working-tree-marker" >scripts/kani-proofs.sh
		;;
	dirty-proof-tools-script)
		printf '#!/bin/sh\nprintf "ran\\n" >"%s"\nexit 78\n' "$FX/working-tree-marker" >scripts/proof-tools.sh
		;;
	missing-kani-proofs-script)
		rm scripts/kani-proofs.sh
		;;
	dirty-source)
		printf '\npub fn kani() {}\n' >>"$code"
		printf 'uncommitted\n' >Cargo.toml
		rm "$patch"
		;;
	dirty-kani-script) printf '\n' >>scripts/kani.sh ;;
	env-isolation)
		GIT_SENTINEL=1
		CARGO_SENTINEL=1
		RUST_SENTINEL=1
		KANI_SENTINEL=1
		RUSTUP_SENTINEL=1
		git_sentinel=1
		cargo_sentinel=1
		rust_sentinel=1
		kani_sentinel=1
		rustup_home=$FX/wrong-rustup
		RUSTUP_HOME=$FX/rustup-home
		CARGO_NET_OFFLINE=true
		CARGO_HOME=$FX/wrong-cargo
		CARGO_TARGET_DIR=$FX/wrong-target
		CARGO_BUILD_BUILD_DIR=$FX/wrong-build
		export GIT_SENTINEL CARGO_SENTINEL RUST_SENTINEL KANI_SENTINEL RUSTUP_SENTINEL \
			git_sentinel cargo_sentinel rust_sentinel kani_sentinel rustup_home \
			RUSTUP_HOME CARGO_NET_OFFLINE CARGO_HOME CARGO_TARGET_DIR CARGO_BUILD_BUILD_DIR
		;;
	inherited-git)
		git init -q "$FX/other-repo"
		GIT_DIR=$FX/other-repo/.git
		GIT_WORK_TREE=$FX/other-repo
		GIT_INDEX_FILE=$FX/other-index
		GIT_LITERAL_PATHSPECS=1
		export GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_LITERAL_PATHSPECS
		if git rev-parse --verify HEAD >"$FX/other-head" 2>&1; then
			complain 'the inherited Git variables still resolve HEAD'
		fi
		;;
	replaced-git)
		original=$(git rev-parse HEAD)
		printf '\npub fn kani() {}\n' >>"$code"
		git add -- "$code"
		replacement_tree=$(git write-tree)
		replacement=$(git commit-tree "$replacement_tree" -p "$original" -m replacement)
		git replace "$original" "$replacement"
		unset GIT_NO_REPLACE_OBJECTS
		git cat-file blob "HEAD:$code" >"$FX/replaced-code"
		cmp -s "$code" "$FX/replaced-code" || complain 'Git did not read the replacement'
		;;
	esac
	run kani
	case $1 in
	head-cargo-dir)
		[ ! -e "$FX/archived-kani-proofs-ran" ] || complain "archived script ran with $2 in HEAD"
		;;
	metadata-kind | metadata-fails)
		[ ! -e "$FX/check-started" ] ||
			complain "cargo check ran despite expected refusal: $diagnostic${2:+ ($2)}"
		;;
	esac
	if [ "$1" = timeout ]; then
		timeout_failure 'FAIL kani: the proofs did not pass'
	elif [ -n "$diagnostic" ]; then
		failure "FAIL kani: $diagnostic" "$log"
		case $1 in
		head-target-dir)
			[ ! -e "$FX/archived-kani-proofs-ran" ] || complain "archived script ran with $2 in HEAD"
			equal_file "$FX/kani-calls" /dev/null
			;;
		metadata-kind | metadata-fails)
			lines "$FX/metadata-args" metadata --locked --no-deps --format-version 1
			;;
		dirty-kani-script)
			equal_file "$FX/downloads" /dev/null
			equal_file "$FX/hashes" /dev/null
			equal_file "$FX/rustup-calls" /dev/null
			[ ! -e target/proof-tools ] || complain 'installation started before checking scripts/kani.sh'
			;;
		whole-fail | check-fails)
			IFS= read -r run_dir <"$FX/run-dir" || complain 'missing recorded RUN directory'
			[ -d "$run_dir" ] || complain "RUN directory was removed after failure: $run_dir"
			[ ! -e "$run_dir/build" ] || complain "build folder remains after failure: $run_dir/build"
			case $log_path in
			"$run_dir"/*) ;;
			*) complain "reported log is not inside RUN: $log_path" ;;
			esac
			;;
		esac
	else
		success "$proof: $rule [$source_file] Limits: $limits" 'pass kani: 1 proofs, 1 planted bugs caught'
		lines "$FX/kani-calls" fetch check baseline planted
		[ ! -e "$FX/working-tree-marker" ] || complain 'working-tree script ran instead of HEAD'
		IFS= read -r run_dir <"$FX/run-dir" || complain 'missing recorded RUN directory'
		case $run_dir in
		"$FX/project"/*) complain "RUN is inside the checkout: $run_dir" ;;
		esac
		[ ! -e "$run_dir" ] || complain "RUN remains after success: $run_dir"
		if [ "$1" = env-isolation ]; then
			for env_file in "$FX/env-fetch" "$FX/env-check" "$FX/env-baseline" "$FX/env-planted" "$FX/env-rustup"; do
				[ -f "$env_file" ] || complain "missing env snapshot: $env_file"
				while IFS= read -r line; do
					name=${line%%=*}
					case $name in
					GIT_SENTINEL | CARGO_SENTINEL | RUST_SENTINEL | KANI_SENTINEL | RUSTUP_SENTINEL | git_sentinel | cargo_sentinel | rust_sentinel | kani_sentinel | rustup_home)
						complain "$name leaked into ${env_file##*/}"
						;;
					esac
				done <"$env_file"
				grep -Fxq "RUSTUP_HOME=$FX/rustup-home" "$env_file" || complain "RUSTUP_HOME missing in ${env_file##*/}"
			done
			if grep -Fxq 'CARGO_NET_OFFLINE=true' "$FX/env-fetch"; then
				complain 'CARGO_NET_OFFLINE=true leaked into fetch'
			fi
		fi
	fi
}

write_coverage() {
	printf 'The coverage statistics at 2026-12-22 18:53:01\n'
	printf '<Init line 5, col 1 to line 5, col 4 of module T>: 1:1\n'
	if [ "$1" != absent ]; then
		printf '<Step line 6, col 1 to line 6, col 4 of module T>: 3:%s\n' "$1"
		printf '  line 6, col 9 to line 6, col 13 of module T: 3\n'
	fi
	printf '<Small line 12, col 1 to line 12, col 5 of module T>\n'
	printf '  line 12, col 10 to line 12, col 15 of module T: 4\nEnd of statistics.\n'
}

write_tlc_log() {
	printf 'Model checking completed. No error has been found.\n'
	for count in "$@"; do
		write_coverage "$count"
	done
	printf '7 states generated, 4 distinct states found, 0 states left on queue.\n'
}

tla_fixture() {
	java_archive linux
	mkdir -p tests/tla crates/identity/src docs
	printf 'pub fn visible() {}\n' >"$code"
	printf '%s\n' "$rule" >"$source_file"
	cat >tests/tla/T.tla <<'FIXTURE'
---- MODULE T ----
CONSTANT Bug
VARIABLE lamp
Init == lamp = TRUE
Step == lamp' = IF Bug THEN FALSE ELSE TRUE
Spec == Init /\ [][Step]_lamp
Small == lamp = TRUE
====
FIXTURE
	printf 'SPECIFICATION Spec\nCONSTANT Bug = FALSE\nINVARIANT Small\n' >tests/tla/T.cfg
	printf 'SPECIFICATION Spec\nCONSTANT Bug = TRUE\nINVARIANT Small\n' >tests/tla/T.Small.planted.cfg
	printf 'limits %s\nproperty Small %s %s\naction Step %s visible\n' "$limits" "$source_file" "$rule" "$code" >tests/tla/T.map
	write_tlc_log 3 >"$FX/T.cfg.log"
	printf '0\n' >"$FX/T.cfg.status"
	printf 'Error: Invariant Small is violated.\n' >"$FX/T.Small.planted.cfg.log"
	printf '12\n' >"$FX/T.Small.planted.cfg.status"
	JAVA_TOOL_OPTIONS='fixture sentinel'
	JDK_JAVA_OPTIONS='fixture sentinel'
	_JAVA_OPTIONS='fixture sentinel'
	export JAVA_TOOL_OPTIONS JDK_JAVA_OPTIONS _JAVA_OPTIONS
}

tla_case() {
	tla_fixture
	diagnostic=
	log=
	outside=none
	map=tests/tla/T.map
	cfg=tests/tla/T.cfg
	planted_cfg=tests/tla/T.Small.planted.cfg
	case $1 in
	ok) ;;
	outside)
		printf 'limits %s\nproperty Small %s %s\noutside Step A physical switch moves.\n' "$limits" "$source_file" "$rule" >"$map"
		outside=Step
		;;
	temporal)
		printf 'SPECIFICATION Spec\nCONSTANT Bug = FALSE\nPROPERTY Small\n' >"$cfg"
		printf 'SPECIFICATION Spec\nCONSTANT Bug = TRUE\nPROPERTY Small\n' >"$planted_cfg"
		sed 's/^Small == lamp = TRUE$/Small == [](lamp = TRUE)/' tests/tla/T.tla >"$FX/changed"
		cp "$FX/changed" tests/tla/T.tla
		printf 'Error: Temporal properties were violated.\n' >"$FX/T.Small.planted.cfg.log"
		printf '13\n' >"$FX/T.Small.planted.cfg.status"
		;;
	no-model)
		rm tests/tla/T.tla "$cfg" "$planted_cfg" "$map"
		diagnostic='no models'
		;;
	no-config)
		rm "$cfg"
		diagnostic='T has no configuration'
		;;
	no-property)
		printf 'SPECIFICATION Spec\nCONSTANT Bug = FALSE\n' >"$cfg"
		diagnostic='T.cfg names no property'
		;;
	unreadable)
		printf 'CONSTRAINT Guard\n' >>"$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	extra-config-word)
		sed "s/^$2 .*/& CHECK_DEADLOCK FALSE/" "$cfg" >"$FX/changed"
		cp "$FX/changed" "$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	extra-property-word)
		sed 's/^INVARIANT Small$/PROPERTY Small CHECK_DEADLOCK FALSE/' "$cfg" >"$FX/changed"
		cp "$FX/changed" "$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	config-keyword-name)
		sed 's/^SPECIFICATION Spec$/SPECIFICATION CHECK_DEADLOCK/' "$cfg" >"$FX/changed"
		cp "$FX/changed" "$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	missing-specification)
		sed '/^SPECIFICATION /d' "$cfg" >"$FX/changed"
		cp "$FX/changed" "$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	double-specification)
		printf 'SPECIFICATION Other\n' >>"$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	double-property)
		printf 'INVARIANT Small\n' >>"$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	config-value)
		printf 'CONSTANT Fixture = %s\n' "$2" >>"$cfg"
		printf 'CONSTANT Fixture = %s\n' "$2" >>"$planted_cfg"
		sed 's/^CONSTANT Bug$/CONSTANTS Bug, Fixture/' tests/tla/T.tla >"$FX/changed"
		cp "$FX/changed" tests/tla/T.tla
		;;
	bad-config-value)
		printf '%s\n' "$2" >>"$cfg"
		diagnostic='T.cfg has an unreadable line'
		;;
	config-spaces)
		printf '  SPECIFICATION   Spec  \n CONSTANT  Bug  =   TRUE  \n  INVARIANT  Small \n' >"$planted_cfg"
		;;
	config-tabs)
		printf '\tSPECIFICATION\tSpec\t\n\tCONSTANT\tBug\t=\tTRUE\t\n\tINVARIANT\tSmall\t\n' >"$planted_cfg"
		;;
	config-crlf)
		printf 'SPECIFICATION Spec\r\nCONSTANT Bug = TRUE\r\nINVARIANT Small\r\n' >"$planted_cfg"
		;;
	no-map)
		rm "$map"
		diagnostic='T has no map'
		;;
	no-limits)
		sed '/^limits /d' "$map" >"$FX/changed"
		cp "$FX/changed" "$map"
		diagnostic='T.map states no limits'
		;;
	duplicate-name)
		printf 'outside Step A physical switch moves.\n' >>"$map"
		diagnostic='T.map names Step twice'
		;;
	extra-property)
		printf 'property Giant %s %s\n' "$source_file" "$rule" >>"$map"
		diagnostic='T.map names Giant, which T.cfg does not check'
		;;
	missing-rule)
		sed '/^property /d' "$map" >"$FX/changed"
		cp "$FX/changed" "$map"
		diagnostic='T.map gives no rule for Small'
		;;
	different-rule)
		printf 'Red starts a different signal.\n' >"$source_file"
		diagnostic="the rule of Small is not in $source_file"
		;;
	forbidden-action-path)
		printf 'limits %s\nproperty Small %s %s\naction Step docs/switch.rs visible\n' "$limits" "$source_file" "$rule" >"$map"
		diagnostic='Step is not in docs/switch.rs'
		;;
	unreadable-map-name)
		printf '%s\n' "$2" >>"$map"
		diagnostic='T.map has an unreadable line'
		;;
	missing-function)
		printf 'pub fn different() {}\n' >"$code"
		diagnostic="$code has no function visible"
		;;
	unmapped-action)
		sed '/^action /d' "$map" >"$FX/changed"
		cp "$FX/changed" "$map"
		diagnostic='T.map does not say which code does Step'
		log=$FX/T.cfg.log
		;;
	untaken-action)
		write_tlc_log 0 >"$FX/T.cfg.log"
		diagnostic='Step of T never happens'
		log=$FX/T.cfg.log
		;;
	no-action)
		sed '/^action /d' "$map" >"$FX/changed"
		cp "$FX/changed" "$map"
		write_tlc_log absent >"$FX/T.cfg.log"
		diagnostic='T has no action'
		log=$FX/T.cfg.log
		;;
	extra-action)
		printf 'outside Extra A physical switch moves.\n' >>"$map"
		diagnostic='T.map names Extra, which is no action of T'
		log=$FX/T.cfg.log
		;;
	bad-state-count)
		sed 's/0 states left/1 states left/' "$FX/T.cfg.log" >"$FX/changed"
		cp "$FX/changed" "$FX/T.cfg.log"
		diagnostic='cannot read the state count of T'
		log=$FX/T.cfg.log
		;;
	real-deadlock)
		printf 'Error: Deadlock reached.\n' >"$FX/T.cfg.log"
		printf '11\n' >"$FX/T.cfg.status"
		diagnostic='T did not pass (exit 11)'
		log=$FX/T.cfg.log
		;;
	missing-plant)
		rm "$planted_cfg"
		diagnostic='Small of T has no planted bug'
		;;
	orphan-config)
		cp "$planted_cfg" tests/tla/Orphan.cfg
		diagnostic='Orphan.cfg has no model or property'
		;;
	orphan-map)
		cp "$map" tests/tla/Orphan.map
		diagnostic='Orphan.map has no model'
		;;
	wrong-planted-property)
		printf 'SPECIFICATION Spec\nCONSTANT Bug = TRUE\nINVARIANT Other\n' >"$planted_cfg"
		diagnostic='T.Small.planted.cfg must name only Small'
		;;
	no-constant-change)
		cp "$cfg" "$planted_cfg"
		diagnostic='T.Small.planted.cfg must differ from T.cfg in one CONSTANT line'
		;;
	plant-constant-name | plant-line-order | plant-two-values)
		printf 'SPECIFICATION Spec\nCONSTANT Bug = FALSE\nCONSTANT Other = 1\nINVARIANT Small\n' >"$cfg"
		case $1 in
		plant-constant-name) printf 'SPECIFICATION Spec\nCONSTANT Bug = FALSE\nCONSTANT Renamed = 1\nINVARIANT Small\n' ;;
		plant-line-order) printf 'SPECIFICATION Spec\nCONSTANT Other = 1\nCONSTANT Bug = TRUE\nINVARIANT Small\n' ;;
		plant-two-values) printf 'SPECIFICATION Spec\nCONSTANT Bug = TRUE\nCONSTANT Other = 2\nINVARIANT Small\n' ;;
		esac >"$planted_cfg"
		diagnostic='T.Small.planted.cfg must differ from T.cfg in one CONSTANT line'
		;;
	plant-passes)
		cp "$FX/T.cfg.log" "$FX/T.Small.planted.cfg.log"
		printf '0\n' >"$FX/T.Small.planted.cfg.status"
		diagnostic='Small of T did not catch its planted bug (exit 0)'
		log=$FX/T.Small.planted.cfg.log
		;;
	wrong-invariant)
		printf 'Error: Invariant Other is violated.\n' >"$FX/T.Small.planted.cfg.log"
		diagnostic='Small of T did not catch its planted bug (exit 12)'
		log=$FX/T.Small.planted.cfg.log
		;;
	planted-deadlock)
		printf 'Error: Deadlock reached.\n' >"$FX/T.Small.planted.cfg.log"
		printf '11\n' >"$FX/T.Small.planted.cfg.status"
		diagnostic='Small of T did not catch its planted bug (exit 11)'
		log=$FX/T.Small.planted.cfg.log
		;;
	planted-parse-error)
		printf 'Error: Parsing or semantic analysis failed.\n' >"$FX/T.Small.planted.cfg.log"
		printf '150\n' >"$FX/T.Small.planted.cfg.status"
		diagnostic='Small of T did not catch its planted bug (exit 150)'
		log=$FX/T.Small.planted.cfg.log
		;;
	several-reports) write_tlc_log 0 0 3 >"$FX/T.cfg.log" ;;
	timeout) timeout_fixture ;;
	crlf)
		for log_file in "$FX/T.cfg.log" "$FX/T.Small.planted.cfg.log"; do
			while IFS= read -r line; do
				printf '%s\r\n' "$line"
			done <"$log_file" >"$FX/changed"
			cp "$FX/changed" "$log_file"
		done
		;;
	esac
	run tla
	if [ "$1" = timeout ]; then
		timeout_failure 'FAIL tla: T did not pass'
	elif [ -n "$diagnostic" ]; then
		failure "FAIL tla: $diagnostic" "$log"
	else
		success "T: 4 distinct states, 1 actions happened. Not done by the code: $outside. Limits: $limits" 'pass tla: 1 models, 1 planted bugs caught'
		lines "$FX/tlc-calls" T.cfg T.Small.planted.cfg
	fi
}

run_case() {
	case_name=$1
	shift
	set +e
	(
		set -eu
		fixture
		"$@"
	) >"$scratch/case-output" 2>&1
	case_status=$?
	set -e
	if [ "$case_status" -eq 0 ]; then
		printf 'ok %s\n' "$case_name"
		passed=$((passed + 1))
	else
		detail=$(tr '\n' ' ' <"$scratch/case-output")
		printf 'FAIL %s: %s\n' "$case_name" "${detail:-fixture command failed}"
		failed=$((failed + 1))
	fi
}

run_case installer_requires_one_argument usage_error proof-tools 'expected kani or tlc, and at most one folder'
run_case installer_rejects_extra_arguments usage_error proof-tools 'expected kani or tlc, and at most one folder' kani folder extra
run_case installer_rejects_unknown_tool usage_error proof-tools 'expected kani or tlc, and at most one folder' java
run_case tla_rejects_arguments usage_error tla 'expected no arguments' T
run_case installer_rejects_unsupported_platform unsupported_platform
run_case mingw_rejects_kani windows_refuses_kani MINGW64_NT-10.0
run_case msys_rejects_kani windows_refuses_kani MSYS_NT-10.0
run_case linux_installs_tlc_and_java installer_platform Linux x86_64 linux x64_linux tar.gz sha256sum bin/java
run_case mac_installs_tlc_and_java installer_platform Darwin arm64 mac aarch64_mac tar.gz shasum Contents/Home/bin/java
run_case mingw_installs_tlc_and_java installer_platform MINGW64_NT-10.0 x86_64 windows x64_windows zip sha256sum bin/java.exe
run_case msys_installs_tlc_and_java installer_platform MSYS_NT-10.0 x86_64 windows x64_windows zip sha256sum bin/java.exe
run_case installer_installs_and_logs_in_chosen_folder installer_custom_folder
run_case download_failure_names_the_url download_failure
run_case wrong_hash_protects_the_existing_directory_and_never_unpacks hash_failure
run_case interrupted_install_is_replaced resume_install
run_case installed_assets_are_not_downloaded_again reuse_install
run_case installer_checks_kanis_rustc_version kani_install mismatch
run_case kani_install_reuses_archive_and_checks_toolchain_again kani_install reuse

case $system in
MINGW* | MSYS*) ;;
*)
	run_case kani_rejects_arguments usage_error kani 'expected no arguments' identity
	run_case kani_checks_head_and_catches_the_planted_bug kani_case head
	run_case kani_ignores_working_tree_pin_changes kani_case dirty-pins
	run_case kani_ignores_working_tree_script_changes kani_case dirty-script
	run_case kani_ignores_working_tree_proof_tools_script_changes kani_case dirty-proof-tools-script
	run_case kani_ignores_missing_working_tree_kani_proofs_script kani_case missing-kani-proofs-script
	run_case kani_ignores_working_tree_source_changes kani_case dirty-source
	run_case kani_rejects_working_tree_kani_script_changes kani_case dirty-kani-script
	run_case kani_refuses_cargo_config_toml_above_run kani_case cargo-config-toml
	run_case kani_refuses_cargo_config_above_run kani_case cargo-config
	run_case kani_refuses_root_cargo_directory_in_head kani_case head-cargo-dir .cargo/config.toml
	run_case kani_refuses_nested_cargo_directory_in_head kani_case head-cargo-dir crates/identity/sub/.cargo/a
	run_case kani_refuses_mixed_case_cargo_directory_in_head kani_case head-cargo-dir crates/identity/.CaRgO/config
	run_case kani_allows_similarly_named_cargo_directory_in_head kani_case similar-cargo-dir x.cargo/a
	run_case kani_refuses_first_root_target_file_in_head kani_case head-target-dir target/a target/z
	run_case kani_refuses_mixed_case_root_target_directory_in_head kani_case head-target-dir TaRgEt/a
	run_case kani_allows_nested_target_directory_in_head kani_case similar-target-dir docs/target/a
	run_case kani_allows_similarly_named_root_target_directory_in_head kani_case similar-target-dir targets/a
	run_case kani_allows_the_judge_mutants_proofs_line kani_case judge-mutants-allowed
	run_case kani_refuses_extra_text_on_the_judge_mutants_proofs_line kani_case judge-mutants-extra
	run_case kani_refuses_the_judge_mutants_proofs_line_in_another_file kani_case judge-mutants-wrong-file
	run_case kani_refuses_a_patch_that_edits_a_proof_only_helper kani_case proof-only-helper
	run_case kani_accepts_a_shipped_file_in_a_subfolder_relative kani_case shipped-subfolder crates/identity/src/sub/shipped.rs 'crates/identity/src/sub/shipped.rs:'
	run_case kani_accepts_a_shipped_file_in_a_subfolder_absolute kani_case shipped-subfolder crates/identity/src/sub/shipped.rs '@COPY@/crates/identity/src/sub/shipped.rs:'
	run_case kani_accepts_a_shipped_file_with_a_space_in_path kani_case shipped-subfolder 'crates/identity/src/sub/shipped file.rs' 'crates/identity/src/sub/shipped\ file.rs:'
	run_case kani_strips_inherited_env_and_isolates_cargo kani_case env-isolation
	run_case kani_refuses_a_planted_file_rename kani_case rename
	run_case kani_refuses_a_planted_file_copy kani_case copy
	run_case kani_accepts_a_wrapped_source_rule kani_case wrapped
	run_case kani_requires_one_rust_version kani_case rust-version
	run_case kani_refuses_conditional_code_outside_proofs kani_case kani-outside
	run_case kani_refuses_stubs_in_proofs kani_case stub
	run_case kani_requires_a_feature_gated_proof_to_run kani_case hidden-proof feature
	run_case kani_requires_a_cfg_gated_proof_to_run kani_case hidden-proof cfg
	run_case kani_requires_an_undeclared_proof_to_run kani_case hidden-proof undeclared
	run_case kani_rejects_an_archive_that_omits_committed_files kani_case archive-ignore
	run_case kani_rejects_an_archive_that_substitutes_blob_bytes kani_case archive-subst
	run_case kani_refuses_a_cfg_disabled_proof_link kani_case link-proof
	run_case kani_refuses_a_link_outside_the_proof_tree kani_case link-elsewhere
	run_case kani_ignores_inherited_git_variables kani_case inherited-git
	run_case kani_ignores_a_git_replacement kani_case replaced-git
	run_case kani_requires_the_proof_file_header kani_case proof-header
	run_case kani_refuses_cfg_attr_proof kani_case proof-form '#[cfg_attr(kani, kani::proof)]'
	run_case kani_refuses_a_reported_contract_proof kani_case contract-shown
	run_case kani_refuses_an_unreported_contract_proof kani_case contract-hidden
	run_case kani_refuses_imported_proof_attribute kani_case proof-form '#[proof]'
	run_case kani_refuses_macro_proof kani_case proof-form 'macro_rules! proof { () => {} }'
	run_case kani_refuses_proof_in_a_comment kani_case proof-form '// proof'
	run_case kani_refuses_a_proof_with_parameters kani_case proof-parameters
	run_case kani_accepts_several_one_line_proof_attributes kani_case proof-attributes
	run_case kani_refuses_an_unguarded_proofs_declaration kani_case ordinary-reference 'mod proofs;'
	run_case kani_refuses_a_proofs_path_attribute kani_case ordinary-reference '#[path = "proofs.rs"] mod hidden;'
	run_case kani_refuses_a_proofs_include kani_case ordinary-reference 'include!("proofs.rs");'
	run_case kani_refuses_a_planted_unguarded_proofs_declaration kani_case planted-reference 'mod proofs;'
	run_case kani_refuses_a_planted_proofs_path_attribute kani_case planted-reference '#[path = "proofs.rs"] mod hidden;'
	run_case kani_refuses_a_planted_proofs_include kani_case planted-reference 'include!("proofs.rs");'
	run_case kani_refuses_failed_dependency_fetch kani_case fetch
	run_case kani_refuses_workspace_custom_build_targets kani_case metadata-kind custom-build
	run_case kani_refuses_workspace_proc_macro_targets kani_case metadata-kind proc-macro
	run_case kani_allows_ordinary_workspace_targets kani_case metadata-ordinary
	run_case kani_refuses_failed_metadata_and_reports_exact_log_tail kani_case metadata-fails
	run_case kani_refuses_failed_shipped_code_check kani_case check-fails
	run_case kani_refuses_empty_dependency_report kani_case empty-deps
	run_case kani_reports_whole_run_failure_and_exact_log_tail kani_case whole-fail
	run_case kani_rejects_a_run_with_no_proofs kani_case no-proofs
	run_case kani_rejects_inconsistent_summary kani_case bad-report
	run_case kani_requires_a_cover kani_case no-cover
	run_case kani_requires_every_cover_to_be_reachable kani_case unreachable-cover
	run_case kani_rejects_duplicate_proof_names kani_case duplicate-proof
	run_case kani_requires_one_patch_per_proof kani_case missing-patch
	run_case kani_rejects_an_orphan_patch kani_case orphan-patch
	run_case kani_rejects_duplicate_patch_names kani_case duplicate-patch
	run_case kani_requires_a_rule_line kani_case missing-rule
	run_case kani_requires_a_nonempty_source_line kani_case empty-source
	run_case kani_refuses_repeated_limits kani_case duplicate-limits
	run_case kani_checks_the_quoted_rule kani_case different-rule
	run_case kani_refuses_a_patch_that_edits_the_proof kani_case patch-edits-proof
	run_case kani_rejects_a_patch_that_does_not_apply kani_case patch-does-not-apply
	run_case kani_does_not_count_a_compile_error kani_case compile-error
	run_case kani_does_not_count_an_unrelated_check kani_case other-check
	run_case kani_does_not_count_a_different_failed_proof kani_case wrong-proof
	run_case kani_limit_kills_a_term_ignoring_process_and_child kani_case timeout
	;;
esac

run_case tla_catches_a_planted_invariant tla_case ok
run_case tla_catches_a_planted_temporal_property tla_case temporal
run_case tla_lists_outside_actions tla_case outside
run_case tla_requires_a_model tla_case no-model
run_case tla_requires_a_configuration tla_case no-config
run_case tla_requires_a_property_in_the_configuration tla_case no-property
run_case tla_rejects_an_unreadable_configuration_line tla_case unreadable
run_case tla_rejects_words_after_specification tla_case extra-config-word SPECIFICATION
run_case tla_rejects_words_after_constant tla_case extra-config-word CONSTANT
run_case tla_rejects_words_after_invariant tla_case extra-config-word INVARIANT
run_case tla_rejects_words_after_property tla_case extra-property-word
run_case tla_rejects_a_keyword_as_a_name tla_case config-keyword-name
run_case tla_requires_a_specification_directive tla_case missing-specification
run_case tla_refuses_two_specification_directives tla_case double-specification
run_case tla_refuses_a_repeated_property_in_configuration tla_case double-property
run_case tla_accepts_a_whole_number_value tla_case config-value '42'
run_case tla_accepts_a_name_value tla_case config-value 'Fixture_1'
run_case tla_accepts_a_boolean_value tla_case config-value 'FALSE'
run_case tla_accepts_a_quoted_text_value tla_case config-value '"Fixture 1_test-name"'
run_case tla_accepts_a_set_value tla_case config-value '{Fixture_1, 42, TRUE, "fixture-name"}'
run_case tla_rejects_constant_substitution tla_case bad-config-value 'CONSTANT Fixture <- Alias'
run_case tla_rejects_an_unclosed_set_value tla_case bad-config-value 'CONSTANT Fixture = {Fixture_1, 42'
run_case tla_rejects_an_unclosed_text_value tla_case bad-config-value 'CONSTANT Fixture = "fixture'
run_case tla_rejects_a_comment_after_a_constant_value tla_case bad-config-value 'CONSTANT Fixture = 42 \* comment'
run_case tla_accepts_extra_spaces_in_a_planted_config tla_case config-spaces
run_case tla_accepts_tabs_in_a_planted_config tla_case config-tabs
run_case tla_accepts_crlf_in_a_planted_config tla_case config-crlf
run_case tla_requires_a_map tla_case no-map
run_case tla_requires_stated_limits tla_case no-limits
run_case tla_rejects_repeated_map_names tla_case duplicate-name
run_case tla_rejects_a_mapped_property_absent_from_configuration tla_case extra-property
run_case tla_requires_a_rule_per_property tla_case missing-rule
run_case tla_checks_the_quoted_rule tla_case different-rule
run_case tla_restricts_action_source_paths tla_case forbidden-action-path
run_case tla_rejects_a_pattern_as_an_outside_name tla_case unreadable-map-name 'outside .* A physical switch moves.'
run_case tla_rejects_a_pattern_as_an_action_name tla_case unreadable-map-name "action .* $code visible"
run_case tla_rejects_a_pattern_as_a_property_name tla_case unreadable-map-name "property .* $source_file $rule"
run_case tla_requires_the_named_function tla_case missing-function
run_case tla_requires_a_mapping_for_every_covered_action tla_case unmapped-action
run_case tla_rejects_an_action_that_never_happens tla_case untaken-action
run_case tla_requires_at_least_one_action tla_case no-action
run_case tla_rejects_a_map_with_an_unknown_action tla_case extra-action
run_case tla_requires_an_empty_queue_and_state_count tla_case bad-state-count
run_case tla_rejects_a_deadlock_in_the_model tla_case real-deadlock
run_case tla_requires_a_planted_configuration tla_case missing-plant
run_case tla_rejects_an_orphan_configuration tla_case orphan-config
run_case tla_rejects_an_orphan_map tla_case orphan-map
run_case tla_rejects_the_wrong_planted_property tla_case wrong-planted-property
run_case tla_requires_one_changed_constant tla_case no-constant-change
run_case tla_rejects_a_renamed_planted_constant tla_case plant-constant-name
run_case tla_rejects_reordered_planted_lines tla_case plant-line-order
run_case tla_rejects_two_changed_planted_values tla_case plant-two-values
run_case tla_rejects_a_planted_run_that_passes tla_case plant-passes
run_case tla_rejects_violation_of_a_different_invariant tla_case wrong-invariant
run_case tla_rejects_a_planted_deadlock tla_case planted-deadlock
run_case tla_rejects_a_planted_parse_error tla_case planted-parse-error
run_case tla_reads_only_the_last_coverage_report tla_case several-reports
run_case tla_reads_crlf_logs tla_case crlf
run_case tla_limit_kills_a_term_ignoring_process_and_child tla_case timeout

printf '%s cases: %s passed, %s failed, 0 skipped\n' "$((passed + failed))" "$passed" "$failed"
[ "$failed" -eq 0 ]
