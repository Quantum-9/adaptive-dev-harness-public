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
declaration='#[cfg(kani)]
mod proofs;
'
code=crates/identity/src/lib.rs
patch=tests/kani/identity/$proof.patch
proof_file=crates/identity/src/proofs.rs
used_outside=' uses kani outside a proofs module'
unreadable=' is not a readable proof'
misplaced=' declares proofs without a proofs.rs in the right place'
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
if [ "${1-}" = kani ]; then
	shift
	exec cargo-kani "$@"
fi
case $PWD in
"$TMPDIR"/kani.*/*) run_dir=${PWD%/*} ;;
*) exit 96 ;;
esac
[ "${CARGO_HOME-}" = "$run_dir/cargo" ]
printf '%s\n' "$run_dir" >"$FX/run-dir"
printf '%s %s\n' "${1-}" "${RUSTUP_TOOLCHAIN-unset}" >>"$FX/toolchains"
case ${1-} in
fetch)
	[ "$*" = 'fetch --locked' ]
	grep -qx 'rust-version = "1.100"' Cargo.toml
	[ -f Cargo.lock ]
	env >"$FX/env-fetch"
	printf 'fetch\n' >>"$FX/kani-calls"
	if [ -f "$FX/fetch-fails" ]; then
		cat "$FX/fetch.log" >&2
		exit 19
	fi
	[ -f "$FX/real-fetch" ] || exit 0
	;;
metadata)
	[ "${CARGO_NET_OFFLINE-}" = true ]
	case "$*" in
	'metadata --locked --no-deps --format-version 1') packages=own ;;
	'metadata --locked --format-version 1') packages=all ;;
	*) exit 99 ;;
	esac
	env >"$FX/env-metadata-$packages"
	printf 'metadata\n' >>"$FX/kani-calls"
	if [ -f "$FX/metadata-$packages-fails" ]; then
		cat "$FX/metadata.log" >&2
		exit 21
	fi
	if [ "$packages" = all ]; then
		RUSTC=$FIXTURE_RUSTC "$FIXTURE_CARGO" "$@" >"$FX/packages.json"
		if [ -f "$FX/extra-package" ]; then
			IFS= read -r extra_package <"$FX/extra-package"
			sed "s|\"packages\":\[|&$extra_package,|" "$FX/packages.json" >"$FX/more-packages.json"
			cp "$FX/more-packages.json" "$FX/packages.json"
		fi
		cat "$FX/packages.json"
		exit 0
	fi
	;;
check)
	: >"$FX/check-started"
	[ "$*" = 'check --locked --workspace --message-format json' ]
	[ "${CARGO_NET_OFFLINE-}" = true ]
	[ "${CARGO_TARGET_DIR-}" = "$run_dir/build" ]
	[ "${CARGO_BUILD_BUILD_DIR-}" = "$run_dir/build" ]
	grep -qx 'rust-version = "1.100"' Cargo.toml
	[ -f Cargo.lock ]
	if grep -rFxq '    false' crates; then
		printf 'fake cargo: check ran in a copy with a planted bug\n' >&2
		exit 94
	fi
	if [ -f "$FX/named-by-check" ]; then
		mkdir -p "$CARGO_TARGET_DIR/debug/deps"
		cp "$FX/named-by-check" "$CARGO_TARGET_DIR/debug/deps/named.d"
	fi
	if grep -rlx 'compile_error!("[0-9a-f]\{32\}");' crates >"$FX/marked-now"; then
		env >"$FX/env-marked"
		printf 'marked\n' >>"$FX/kani-calls"
		cat "$FX/marked-now" >>"$FX/marked"
		IFS= read -r marked_file <"$FX/marked-now"
		sed -n 's/^compile_error!("\([0-9a-f]*\)");$/\1/p' "$marked_file" >"$FX/marker"
		cat "$FX/marker" >>"$FX/markers"
		if [ -f "$FX/marker-output" ]; then
			IFS= read -r marker <"$FX/marker"
			sed "s|@MARKER@|$marker|g" "$FX/marker-output" >"$FX/marked.log"
			cat "$FX/marked.log"
			exit 101
		fi
	else
		env >"$FX/env-check"
		printf 'check\n' >>"$FX/kani-calls"
		if [ -f "$FX/check-fails" ]; then
			cat "$FX/check.log" >&2
			exit 23
		fi
	fi
	;;
*) exit 99 ;;
esac
if [ "$1" = check ] && [ -f "$FX/only-named-by-check" ]; then
	RUSTC=$FIXTURE_RUSTC "$FIXTURE_CARGO" "$@"
	find "$CARGO_TARGET_DIR" -name '*.d' -type f -exec rm -- {} +
	if [ -s "$FX/only-named-by-check" ]; then
		mkdir -p "$CARGO_TARGET_DIR/debug/deps"
		cp "$FX/only-named-by-check" "$CARGO_TARGET_DIR/debug/deps/named.d"
	fi
	exit 0
fi
RUSTC=$FIXTURE_RUSTC exec "$FIXTURE_CARGO" "$@"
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
[ "${CARGO_TARGET_DIR-}" = "$run_dir/target" ]
printf '%s\n' "$run_dir" >"$FX/run-dir"
printf '%s\n' "$PWD" >"$FX/copy-dir"
grep -qx 'rust-version = "1.100"' Cargo.toml
: >"$FX/asked-now"
: >"$FX/needed"
harness=
previous=
for arg in "$@"; do
	case $previous in
	--package | -p) arg=--package=$arg ;;
	--harness) arg=--harness=$arg ;;
	esac
	previous=$arg
	case $arg in
	--package=*) printf '%s\n' "${arg#--package=}" >>"$FX/asked-now" ;;
	--workspace | --all) printf '%s\n' --workspace >>"$FX/asked-now" ;;
	--harness=*) harness=${arg#--harness=} ;;
	esac
done
log=baseline.log
if grep -rlFx '    false' crates >"$FX/planted-files"; then
	IFS= read -r planted_file <"$FX/planted-files"
	planted_package=${planted_file#crates/}
	planted_package=${planted_package%%/*}
	[ "$(cat "$FX/asked-now")" = "$planted_package" ] || exit 95
	run=planted
	log=planted.log
	harness_file=harness-$planted_package
	if [ -f "$FX/proven/$planted_file.log" ]; then
		log=proven/$planted_file.log
		harness_file=proven/$planted_file.harness
	fi
	[ "$harness" = "$(cat "$FX/$harness_file")" ] || exit 95
else
	run=baseline
fi
printf '%s\n' "$run" >>"$FX/kani-calls"
sort "$FX/asked-now" | sed "s/^/$run /" >>"$FX/asked"
need() {
	if grep -Fxq -e "$1" "$FX/needed"; then return 0; fi
	[ -f "crates/$1/Cargo.toml" ] || exit 93
	printf '%s\n' "$1" >>"$FX/needed"
	for needed in $(sed -n 's|^.*path = "\.\./\([a-z]*\)".*$|\1|p' "crates/$1/Cargo.toml"); do
		need "$needed"
	done
}
if [ ! -s "$FX/asked-now" ] || grep -Fxq -e --workspace "$FX/asked-now"; then
	for manifest in crates/*/Cargo.toml; do
		package=${manifest#crates/}
		need "${package%/Cargo.toml}"
	done
else
	while IFS= read -r package; do need "$package"; done <"$FX/asked-now"
fi
env >"$FX/env-$run"
if [ -x "$FX/hang" ]; then
	exec "$FX/hang"
fi
deps=$CARGO_TARGET_DIR/kani/fixture/debug/deps
mkdir -p "$deps"
printf 'other\n' >>"$FX/needed"
while IFS= read -r crate; do
	if [ -f "$FX/dep-$run-$crate" ]; then
		sed "s|@COPY@|$PWD|g; s|@RUN@|$run_dir|g; s|@NAME@|${PWD##*/}|g" "$FX/dep-$run-$crate" >"$deps/$crate.d"
	fi
done <"$FX/needed"
cat "$FX/$log"
IFS= read -r status <"$FX/$run.status"
if [ "$status" = TERM ]; then kill -s TERM "$$"; fi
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
if [ "$status" = TERM ]; then kill -s TERM "$$"; fi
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
		elif [ "${3-}" = contains ]; then
			if ! grep -Fq -f "$log" "$log_path"; then
				cat "$log"
				complain "the text above is not in the reported log $log_path"
			fi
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
	real_perl=$(command -v perl)
	export real_perl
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
	cat >"$FX/bin/perl" <<'FAKE'
#!/bin/sh
set -eu
{
	if "$real_perl" -I "$FX" -MFixtureAlarm "$@" 2>&3; then
		result=0
	else
		result=$?
	fi
} 3>&2 2>/dev/null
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
	chmod +x "$FX/bin/perl" "$FX/hang"
	printf 'fixture parent and child survived TERM\n' >"$FX/hang.log"
}

timeout_failure() {
	expect_status 1
	lines "$FX/limit-used" perl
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
	failure "$1 (exit 137)" "$FX/hang.log" marker
}

write_patch() {
	destination=$1
	shift
	mkdir -p "$(dirname "$destination")"
	printf 'Rule: %s\nSource: %s\nLimits: %s\n\n' "$rule" "$source_file" "$limits" >"$destination"
	git diff -- "$@" >>"$destination"
	git checkout -- "$@"
}

break_rule() {
	sed 's/^    true$/    false/' "$1" >"$FX/changed"
	cp "$FX/changed" "$1"
}

plant() {
	git add -- "$1"
	break_rule "$1"
	write_patch "$patch" "$1"
}

put_above() {
	printf '%s\n' "$2" >"$FX/changed"
	cat "$1" >>"$FX/changed"
	cp "$FX/changed" "$1"
}

write_workspace() {
	printf '[workspace]\n%s\nresolver = "2"\n\n[workspace.package]\nrust-version = "1.100.1"\n' "$1" >Cargo.toml
}

write_package() {
	mkdir -p "$1/src"
	printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2021"\n' "$2" >"$1/Cargo.toml"
}

write_lock() {
	printf 'version = 4\n\n[[package]]\nname = "identity"\nversion = "0.1.0"\n%s' "$1" >Cargo.lock
}

compiled_by_kani() {
	for compiled_run in baseline planted; do
		printf '%s\n' "$1" >>"$FX/dep-$compiled_run-${2-identity}"
	done
}

write_baseline_log() {
	proof_count=$(grep -c . "$FX/proofs")
	{
		while read -r _ listed_full_proof; do
			write_kani_log "$listed_full_proof" SUCCESSFUL 1
		done <"$FX/proofs"
		printf 'Manual Harness Summary:\nComplete - %s successfully verified harnesses, 0 failures, %s total.\n' "$proof_count" "$proof_count"
	} >"$FX/baseline.log"
}

add_proof() {
	proven_package=${1#crates/}
	proven_package=${proven_package%%/*}
	mkdir -p "$(dirname "$2")" "$(dirname "$FX/proven/$1")"
	sed "s/$proof/$3/" "$proof_file" >"$2"
	patch=tests/kani/$proven_package/$3.patch
	plant "$1"
	compiled_by_kani "$1:" "$proven_package"
	compiled_by_kani "$2:" "$proven_package"
	printf '%s\n' "$4" >"$FX/proven/$1.harness"
	{
		write_kani_log "$4" FAILED 0 "proof: $rule"
		write_kani_failed_summary "$4"
	} >"$FX/proven/$1.log"
	printf '%s %s\n' "$3" "$4" >>"$FX/proofs"
	write_baseline_log
}

kani_fixture() {
	kani_archive
	write_package crates/identity identity
	mkdir -p tests/kani/identity docs
	write_workspace 'members = ["crates/identity"]'
	write_lock ''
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
	compiled_by_kani "@RUN@/target/kani/fixture/debug/deps/identity.d: $code crates/identity/src/proofs.rs"
	compiled_by_kani ''
	compiled_by_kani "$code:"
	compiled_by_kani 'crates/identity/src/proofs.rs:'
	git add Cargo.toml Cargo.lock crates docs
	plant "$code"
	printf '%s %s\n' "$proof" "$full_proof" >"$FX/proofs"
	write_baseline_log
	write_kani_log "$full_proof" FAILED 0 "proof: $rule" >"$FX/planted.log"
	write_kani_failed_summary "$full_proof" >>"$FX/planted.log"
	printf '%s\n' "$full_proof" >"$FX/harness-identity"
	printf '0\n' >"$FX/baseline.status"
	printf '1\n' >"$FX/planted.status"
}

kani_passed() {
	expect_status 0
	equal_file "$FX/stderr" /dev/null
	while read -r listed_proof _; do
		printf '%s: %s [%s] Limits: %s\n' "$listed_proof" "$rule" "$source_file" "$limits"
	done <"$FX/proofs" >"$FX/proof-lines"
	proof_count=$(grep -c . "$FX/proofs")
	{
		sort "$FX/proof-lines"
		printf 'pass kani: %s proofs, %s planted bugs caught\n' "$proof_count" "$proof_count"
	} >"$FX/expected-output"
	sed '$d' "$FX/stdout" >"$FX/proof-lines"
	{
		sort "$FX/proof-lines"
		tail -n 1 "$FX/stdout"
	} >"$FX/sorted-output"
	equal_file "$FX/sorted-output" "$FX/expected-output"
}

package_id() {
	[ -f "$FX/packages.json" ] || complain 'cargo metadata never listed all packages'
	tr '{,' '[\n*]' <"$FX/packages.json" >"$FX/package-lines"
	while IFS= read -r line; do
		case $line in
		'"id":"'*outside[#@]0.1.0\")
			id=${line#'"id":"'}
			id=${id%\"}
			return
			;;
		esac
	done <"$FX/package-lines"
	complain 'Cargo lists no package outside'
}

unshipped_case() {
	kani_fixture
	subject=crates/identity/src/helper.rs
	log_mode=contains
	log=$FX/unshipped.log
	printf '"reason":"build-finished"\n' >"$log"
	printf 'pub fn helper() -> bool {\n    true\n}\n' >"$subject"
	case $1 in
	read-as-text)
		printf '\npub const TEXT: &str = include_str!("helper.rs");\n' >>"$code"
		compiled_by_kani "$subject:"
		;;
	test-module) printf '\n#[cfg(test)]\nmod helper;\n' >>"$code" ;;
	other-package)
		rm "$subject"
		subject=crates/outside/src/lib.rs
		write_workspace 'members = ["crates/identity"]
exclude = ["crates/outside"]'
		write_package crates/outside outside
		printf 'pub fn helper() -> bool {\n    true\n}\n' >"$subject"
		;;
	adds-file) rm "$subject" ;;
	esac
	plant "$code"
	git add -A
	git commit -qm fixture
	run kani
	kani_passed
	rm "$patch"
	case $1 in
	other-package) patch=tests/kani/outside/$proof.patch ;;
	named-in-a-dependency-file) printf '%s:\n' "$subject" >"$FX/named-by-check" ;;
	other-error)
		printf '%s\n' "$2" >"$FX/marker-output"
		log_mode=
		log=$FX/marked.log
		;;
	esac
	case $1 in
	adds-mod-line)
		break_rule "$subject"
		printf '\nmod helper;\n' >>"$code"
		write_patch "$patch" "$subject" "$code"
		;;
	adds-file)
		printf 'pub fn helper() -> bool {\n    false\n}\n' >"$subject"
		printf '\nmod helper;\n' >>"$code"
		git add -N -- "$subject"
		write_patch "$patch" "$subject" "$code"
		git reset -q -- "$subject"
		rm "$subject"
		log=
		;;
	*) plant "$subject" ;;
	esac
	git add -- crates tests
	git commit -qm 'other planted bug'
	run kani
	failure "FAIL kani: $proof.patch changes $subject, not the code" "$log" "$log_mode"
}

two_different_markers() {
	[ -f "$FX/markers" ] || complain 'cargo check never ran with a marker'
	{
		IFS= read -r first_marker
		IFS= read -r second_marker
	} <"$FX/markers" || complain 'cargo check did not run with a marker twice'
	[ "$first_marker" != "$second_marker" ] || complain "the marker $first_marker was used twice"
}

add_reader_of_a_variable() {
	write_package "crates/$1" "$1"
	printf 'pub const PIN: Option<&str> = option_env!("SHOWN");\n' >"crates/$1/src/lib.rs"
	compiled_by_kani "crates/$1/src/lib.rs:" "$1"
}

package_without_proofs_case() {
	kani_fixture
	write_workspace 'members = ["crates/identity", "crates/pins"]'
	add_reader_of_a_variable pins
	printf '\n[dependencies]\nidentity = { path = "../identity" }\n' >>crates/pins/Cargo.toml
	printf 'pub const TEXT: &str = include_str!("../../../x.txt");\n' >>crates/pins/src/lib.rs
	printf 'shown\n' >x.txt
	write_lock '
[[package]]
name = "pins"
version = "0.1.0"
dependencies = [
 "identity",
]
'
	compiled_by_kani 'crates/pins/src/../../../x.txt:' pins
	compiled_by_kani '
# env-dep:SHOWN' pins
	git add -A
	git commit -qm fixture
	run kani
	kani_passed
	lines "$FX/asked" 'baseline identity' 'planted identity'
}

normal_build_fixture() {
	kani_fixture
	write_workspace 'members = ["crates/identity", "crates/plain"]'
	write_package crates/plain plain
	printf 'pub fn plain() {}\n' >crates/plain/src/lib.rs
	write_lock '
[[package]]
name = "plain"
version = "0.1.0"
'
}

normal_build_passes_then_refuses() {
	run kani
	kani_passed
	: >"$FX/kani-calls"
	"$@"
	git add -- crates docs
	git commit -qm 'other files for the normal build'
	run kani
	failure "FAIL kani: $refusal"
	if grep -Fxq baseline "$FX/kani-calls"; then
		complain 'Kani was started before the refusal'
	fi
}

hide_a_proof() {
	printf '%s\n' '#![cfg(kani)]' '#[kani::proof]' 'fn hidden_case() {' '    kani::cover!(true);' '    assert!(false, "proof: shown");' '}' >"$hidden_file"
}

declare_proofs() {
	put_above "$declaring_file" "$declaration"
	if [ -n "$hidden_file" ]; then hide_a_proof; fi
}

load_a_module() {
	printf '\n#[path = "%s"]\nmod shown;\n' "$loaded_path" >>crates/plain/src/lib.rs
}

proof_in_the_normal_build_case() {
	normal_build_fixture
	hidden_file=$1
	loaded_path=$2
	mkdir -p "$(dirname "$hidden_file")"
	printf 'pub fn shown() {}\n' >"$hidden_file"
	load_a_module
	git add -A
	git commit -qm fixture
	refusal="$hidden_file:1$used_outside"
	normal_build_passes_then_refuses hide_a_proof
}

write_unread_file() {
	mkdir -p "$(dirname "$1")"
	printf '%s\n' "$2" >"$1"
}

proof_that_no_build_reads_case() {
	normal_build_fixture
	git add -A
	git commit -qm fixture
	refusal="$1:$2$used_outside"
	normal_build_passes_then_refuses write_unread_file "$1" "$3"
}

path_of_the_normal_build_case() {
	normal_build_fixture
	git add -A
	git commit -qm fixture
	printf 'pub fn shown() {}\n' >"$FX/shown.rs"
	case $1 in
	absolute)
		loaded_path=$FX/shown.rs
		refused_path=$loaded_path
		;;
	two-dots)
		loaded_path=../../../../../../shown.rs
		refused_path=../../../shown.rs
		;;
	esac
	refusal="the normal build read $refused_path, which is not allowed"
	normal_build_passes_then_refuses load_a_module
}

name_only_these_files() {
	cp "$FX/named" "$FX/only-named-by-check"
	printf 'pub fn other() {}\n' >crates/plain/src/lib.rs
}

no_files_of_the_normal_build_case() {
	normal_build_fixture
	git add -A
	git commit -qm fixture
	: >"$FX/named"
	if [ "$#" -gt 0 ]; then printf '%s:\n' "$@" >"$FX/named"; fi
	refusal='cannot read what the normal build read'
	normal_build_passes_then_refuses name_only_these_files
}

add_second_package() {
	write_workspace 'members = ["crates/identity", "crates/second"]'
	write_package crates/second second
	write_lock '
[[package]]
name = "second"
version = "0.1.0"
'
}

add_second_package_with_proofs() {
	add_second_package
	printf 'pub mod limit;\n' >crates/second/src/lib.rs
	cp "$code" crates/second/src/limit.rs
	add_proof crates/second/src/limit.rs crates/second/src/limit/proofs.rs limit_is_kept limit::proofs::limit_is_kept
	compiled_by_kani 'crates/second/src/lib.rs:' second
}

proofs_next_to_their_declarations_case() {
	kani_fixture
	add_second_package
	mkdir crates/identity/src/b
	cp "$code" crates/identity/src/a.rs
	cp "$code" crates/identity/src/b/mod.rs
	cp "$code" crates/second/src/main.rs
	printf '\nfn main() {}\n' >>crates/second/src/main.rs
	printf '\npub mod a;\npub mod b;\n' >>"$code"
	plant "$code"
	add_proof crates/identity/src/a.rs crates/identity/src/a/proofs.rs a_is_kept a::proofs::a_is_kept
	add_proof crates/identity/src/b/mod.rs crates/identity/src/b/proofs.rs b_is_kept b::proofs::b_is_kept
	add_proof crates/second/src/main.rs crates/second/src/proofs.rs main_is_kept proofs::main_is_kept
	git add -A
	git commit -qm fixture
	run kani
	kani_passed
}

misplaced_proofs_case() {
	normal_build_fixture
	declaring_file=crates/plain/src/lib.rs
	hidden_file=
	case $1 in
	outside-src)
		declaring_file=crates/plain/extra/lib.rs
		hidden_file=$2
		mkdir -p "$(dirname "$hidden_file")"
		mv crates/plain/src/lib.rs "$declaring_file"
		printf '\n[lib]\npath = "extra/lib.rs"\n' >>crates/plain/Cargo.toml
		;;
	folder-in-src)
		hidden_file=crates/plain/extra/x.rs
		mkdir crates/plain/extra crates/plain/src/proofs
		printf '#[path = "../../extra/x.rs"]\nmod x;\n' >crates/plain/src/proofs/mod.rs
		;;
	another-module)
		cp "$code" crates/plain/src/lib.rs
		printf '\npub mod a;\n' >>crates/plain/src/lib.rs
		declaring_file=crates/plain/src/a.rs
		printf 'pub fn shown() {}\n' >"$declaring_file"
		add_proof crates/plain/src/lib.rs crates/plain/src/proofs.rs limit_is_kept proofs::limit_is_kept
		;;
	bin-folder)
		declaring_file=crates/plain/src/bin/x.rs
		hidden_file=crates/plain/src/bin/proofs.rs
		mkdir crates/plain/src/bin
		printf 'autobins = false\n\n[[bin]]\nname = "x"\npath = "src/bin/x.rs"\n' >>crates/plain/Cargo.toml
		printf 'fn main() {}\n' >"$declaring_file"
		;;
	path-attribute)
		declaring_file=crates/plain/src/a/x.rs
		hidden_file=crates/plain/src/a/proofs.rs
		mkdir crates/plain/src/a
		printf 'pub fn shown() {}\n' >"$declaring_file"
		printf '\n#[path = "a/x.rs"]\npub mod x;\n' >>crates/plain/src/lib.rs
		;;
	another-letter-case) printf 'pub fn shown() {}\n' >crates/plain/src/Proofs.rs ;;
	esac
	git add -A
	git commit -qm fixture
	refusal="$declaring_file$misplaced"
	normal_build_passes_then_refuses declare_proofs
}

two_packages_case() {
	kani_fixture
	add_second_package_with_proofs
	git add -A
	git commit -qm fixture
	run kani
	kani_passed
	sort "$FX/asked" >"$FX/sorted-asked"
	lines "$FX/sorted-asked" 'baseline identity' 'baseline second' 'planted identity' 'planted second'
	sort "$FX/kani-calls" >"$FX/sorted-calls"
	lines "$FX/sorted-calls" baseline check fetch marked marked metadata metadata planted planted
}

variable_in_another_package_case() {
	kani_fixture
	case $1 in
	with-proofs)
		reader=second
		add_second_package_with_proofs
		;;
	needed-by-proven-code)
		reader=base
		write_workspace 'members = ["crates/identity", "crates/base"]'
		write_package crates/base base
		printf 'pub fn shown() {}\n' >crates/base/src/lib.rs
		compiled_by_kani 'crates/base/src/lib.rs:' base
		printf '\n[dependencies]\nbase = { path = "../base" }\n' >>crates/identity/Cargo.toml
		write_lock 'dependencies = [
 "base",
]

[[package]]
name = "base"
version = "0.1.0"
'
		;;
	esac
	git add -A
	git commit -qm fixture
	run kani
	kani_passed
	printf 'pub const PIN: Option<&str> = option_env!("SHOWN");\n' >>"crates/$reader/src/lib.rs"
	printf '\n# env-dep:SHOWN\n' >>"$FX/dep-baseline-$reader"
	git add -- crates
	git commit -qm 'read a variable'
	run kani
	failure 'FAIL kani: the code reads SHOWN during a build'
}

no_package_with_proofs_case() {
	kani_fixture
	git rm -qf --cached -- "$proof_file"
	rm "$proof_file" "$patch"
	sed '1,3d' "$code" >"$FX/changed"
	cp "$FX/changed" "$code"
	printf '%s:\n' "$code" >"$FX/dep-baseline-identity"
	printf 'Complete - 0 successfully verified harnesses, 0 failures, 0 total.\n' >"$FX/baseline.log"
	if [ "$#" -eq 1 ]; then
		mkdir -p "$1"
		printf '%s\n' '#![cfg(kani)]' '#[kani::proof]' 'fn hidden_case() {' '    kani::cover!(true);' '}' >"$1/proofs.rs"
	fi
	git add -A
	git commit -qm fixture
	run kani
	if grep -Fxq baseline "$FX/kani-calls"; then
		complain 'Kani was started without a package that holds proofs'
	fi
	failure 'FAIL kani: no proofs'
}

new_marker_case() {
	kani_fixture
	git add -A
	git commit -qm fixture
	run kani
	kani_passed
	run kani
	kani_passed
	two_different_markers
	if grep -Fq "$second_marker" "$FX/env-marked"; then
		complain 'the marker is in a variable'
	fi
}

kani_case() {
	kani_fixture
	diagnostic=
	log=
	log_mode=
	head_path=
	head_mode=120000
	marked_file=$code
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
	hidden-proof)
		mkdir -p "$2"
		printf '%s\n' '#![cfg(kani)]' '#[kani::proof]' 'fn hidden_case() {' '    kani::cover!(true);' '}' >"$2/proofs.rs"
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
		head_path=crates/identity/src/unused/proofs.rs
		head_text=../proofs.rs
		mkdir -p "${head_path%/*}"
		printf '%s\n' '#[cfg(kani)]' 'mod proofs;' >crates/identity/src/unused/mod.rs
		printf '\n#[cfg(test)]\nmod unused;\n' >>"$code"
		plant "$code"
		diagnostic="$head_path is not an ordinary file"
		;;
	link-elsewhere)
		head_path=docs/link.md
		head_text=rules.md
		diagnostic="$head_path is not an ordinary file"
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
		printf '%s\n' '#[kani::proof_for_contract(super::visible)]' 'fn hidden_case() {' '    kani::cover!(true);' '}' >>"$proof_file"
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
			printf '%s\n' '#[kani::unwind(3)]'
			sed '1,2d' "$proof_file"
		} >"$FX/changed"
		cp "$FX/changed" "$proof_file"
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
	refused-text)
		mkdir -p "$(dirname "$2")"
		printf 'pub fn x() {}\n' >crates/identity/src/x.rs
		printf '%s\n' "$5" >>"$2"
		plant "$code"
		diagnostic="$2:$3$4"
		;;
	planted-text)
		break_rule "$code"
		printf '%s\n' "$4" >>"$code"
		write_patch "$patch" "$code"
		diagnostic="$code:$2$3"
		;;
	text-above-head | text-above-planted)
		printf 'pub fn x() {}\n' >crates/identity/src/x.rs
		printf 'pub fn shown() {}\n' >crates/identity/src/shown.rs
		printf '\nmod shown;\n' >>"$code"
		plant "$code"
		if [ "$1" = text-above-head ]; then
			put_above "$code" "$3"
		else
			break_rule "$code"
			put_above "$code" "$3"
			write_patch "$patch" "$code"
		fi
		diagnostic="$code:$2$used_outside"
		;;
	allowed-words)
		cat >crates/identity/src/extra.rs <<'FIXTURE'
#[cfg(windows)]
pub const SYSTEM: &str = "windows";
#[cfg(unix)]
pub const SYSTEM: &str = "unix";
#[cfg(test)]
pub fn only_in_tests() {}
#[cfg(target_os = "linux")]
pub fn linux() {}
#[cfg(not(windows))]
pub fn not_windows() {}
#[cfg(any(windows, unix))]
pub fn any_system() {}
#[cfg(all(unix, not(target_os = "macos")))]
pub fn nested() {}
pub fn cfg_value() -> bool {
    cfg!(target_os = "macos") || cfg!(not(any(windows, test)))
}
pub const WORDS: [&str; 5] = ["kani", "proofs", "cfg-clippy", "cfg_attr", "include"];
FIXTURE
		printf '\nmod extra;\n' >>"$code"
		printf '\n[workspace.lints.rust]\nunexpected_cfgs = { level = "warn", check-cfg = ["cfg(kani)"] }\n' >>Cargo.toml
		printf 'include = ["src/**/*.rs"]\n\n[target.%s.dependencies]\n' "'cfg(windows)'" >>crates/identity/Cargo.toml
		mkdir -p crates/judge/src crates/identity/tests
		printf '    const PROOFS_ONLY: &[u8] = b"#![cfg(kani)]";\n' >crates/judge/src/mutants.rs
		printf '// kani\n' >crates/identity/tests/words.rs
		plant "$code"
		;;
	allowed-proof-text)
		sed 's/the signal visible\./the signal \\x23 visible./' "$proof_file" >"$FX/changed"
		printf '%s\n' '// proof' >>"$FX/changed"
		cp "$FX/changed" "$proof_file"
		;;
	shipped)
		mkdir -p "$(dirname "$2")"
		printf '%b' "$4" >"$2"
		if [ -n "$3" ]; then printf '\n%s\n' "$3" >>"$code"; fi
		plant "$code"
		plant "$2"
		compiled_by_kani "$5"
		marked_file=$2
		;;
	two-shipped-files | two-markers)
		helper=crates/identity/src/helper.rs
		printf 'pub fn helper() -> bool {\n    true\n}\n' >"$helper"
		printf '\nmod helper;\n' >>"$code"
		git add -- "$helper" "$code"
		break_rule "$helper"
		break_rule "$code"
		write_patch "$patch" "$helper" "$code"
		compiled_by_kani "$helper:"
		;;
	planted-declaration)
		helper=crates/identity/src/helper.rs
		printf 'pub fn helper() {}\n' >"$helper"
		printf '\nmod helper;\n' >>"$code"
		git add -- "$helper" "$code"
		break_rule "$code"
		put_above "$helper" "$declaration"
		write_patch "$patch" "$helper" "$code"
		diagnostic="$helper$misplaced"
		;;
	declaration-and-other-faults)
		printf '%s\n// include\n// kani\n' "$declaration" >"$other"
		diagnostic="$other$misplaced"
		;;
	read-by-kani)
		mkdir -p "$(dirname "$3")"
		printf 'first line\n%s\n' "$5" >"$3"
		if [ "$2" != none ]; then
			printf '%s:\n' "$3" >>"$FX/dep-$2-identity"
			diagnostic="$3:2$4"
		fi
		;;
	other-manifest)
		manifest=cargo.toml
		if [ -e "$manifest" ]; then manifest=docs/cargo.toml; fi
		printf '[workspace.metadata.kani]\nflags = { default-unwind = 1 }\n' >"$manifest"
		diagnostic="$manifest:1$used_outside"
		;;
	unlisted-proofs-file)
		printf '%s\n' '#![cfg(kani)]' >docs/proofs.rs
		compiled_by_kani 'docs/proofs.rs:'
		diagnostic="docs/proofs.rs:1$used_outside"
		;;
	refused-path)
		if [ "$#" -eq 4 ]; then
			mkdir -p "$(dirname "$4")"
			printf 'pub fn shown() {}\n' >"$4"
		fi
		printf '%s:\n' "$3" >>"$FX/dep-$2-identity"
		diagnostic="Kani compiled $3, which is not allowed"
		;;
	build-variable)
		printf '\n%s\n' "$3" >>"$FX/dep-$2-identity"
		variable=${3##*env-dep:}
		diagnostic="the code reads ${variable%%=*} during a build"
		;;
	package-version)
		compiled_by_kani ''
		compiled_by_kani '# env-dep:CARGO_PKG_VERSION=1.0.0'
		;;
	other-packages-dependency-file)
		for compiled_run in baseline planted; do
			cat >"$FX/dep-$compiled_run-other" <<'FIXTURE'
@RUN@/target/kani/fixture/debug/deps/other.d: @RUN@/cargo/registry/src/fixture/other-1.0.0/src/lib.rs @RUN@/target/kani/fixture/debug/build/other/out/made\ file.rs

@RUN@/cargo/registry/src/fixture/other-1.0.0/src/lib.rs:
@RUN@/target/kani/fixture/debug/build/other/out/made\ file.rs:

# env-dep:CARGO_PKG_VERSION=1.0.0
# env-dep:SHOWN
FIXTURE
		done
		;;
	other-package-with-two-dots)
		for compiled_run in baseline planted; do
			printf '%s:\n' '@RUN@/cargo/registry/src/fixture/other-1.0.0/src/../examples/x.rs' '@RUN@/cargo/registry/src/fixture/other-1.0.0/src/a/../../examples/y.rs' >"$FX/dep-$compiled_run-other"
		done
		;;
	unlisted-proof)
		{
			write_kani_log "$full_proof" SUCCESSFUL 1
			write_kani_log identity::proofs::hidden_case SUCCESSFUL 1
			printf 'Manual Harness Summary:\nComplete - 2 successfully verified harnesses, 0 failures, 2 total.\n'
		} >"$FX/baseline.log"
		printf '%s\n' 'hidden_case has no planted bug' >"$FX/fitting-reasons"
		diagnostic="cannot read Kani's report"
		log=$FX/baseline.log
		;;
	no-dependency-file)
		rm "$FX/dep-$2-identity"
		diagnostic='cannot read what Kani compiled'
		;;
	no-rust-file-of-ours)
		printf '%s\n' '@RUN@/cargo/registry/src/fixture/other-1.0.0/src/lib.rs:' "$source_file:" >"$FX/dep-baseline-identity"
		diagnostic='cannot read what Kani compiled'
		;;
	other-package)
		printf '\n[dependencies]\n' >>crates/identity/Cargo.toml
		package_source=
		case $2 in
		excluded)
			write_workspace "members = [\"crates/identity\"]
exclude = [\"$3\"]"
			write_package "$3" outside
			printf 'pub fn shown() {}\n' >"$3/src/lib.rs"
			printf 'outside = { path = "../../%s" }\n' "$3" >>crates/identity/Cargo.toml
			;;
		outside-repository)
			write_package "$FX/outside" outside
			printf 'pub fn shown() {}\n' >"$FX/outside/src/lib.rs"
			printf 'outside = { path = "%s" }\n' "$FX/outside" >>crates/identity/Cargo.toml
			;;
		patch)
			write_workspace 'members = ["crates/identity"]
exclude = ["tools/outside"]'
			printf '\n[patch.crates-io]\noutside = { path = "tools/outside" }\n' >>Cargo.toml
			write_package tools/outside outside
			printf 'pub fn shown() {}\n' >tools/outside/src/lib.rs
			printf 'outside = "0.1.0"\n' >>crates/identity/Cargo.toml
			;;
		git)
			write_package "$FX/outside" outside
			printf 'pub fn shown() {}\n' >"$FX/outside/src/lib.rs"
			git -C "$FX/outside" init -q
			git -C "$FX/outside" add -A
			git -C "$FX/outside" commit -qm fixture
			outside_commit=$(git -C "$FX/outside" rev-parse HEAD)
			printf 'outside = { git = "file://%s" }\n' "$FX/outside" >>crates/identity/Cargo.toml
			package_source="source = \"git+file://$FX/outside#$outside_commit\"
"
			: >"$FX/real-fetch"
			;;
		esac
		write_lock "dependencies = [
 \"outside\",
]

[[package]]
name = \"outside\"
version = \"0.1.0\"
$package_source"
		diagnostic='ID is neither ours nor from crates.io'
		;;
	registry-package)
		printf '{"name":"outside","version":"0.1.0","id":"%s#outside@0.1.0","source":"%s","dependencies":[],"targets":[{"kind":["lib"],"crate_types":["lib"],"name":"outside","src_path":"/outside/src/lib.rs"},{"kind":["custom-build"],"crate_types":["bin"],"name":"build-script-build","src_path":"/outside/build.rs"}],"features":{},"manifest_path":"/outside/Cargo.toml"}\n' "$2" "$2" >"$FX/extra-package"
		if [ "$3" = refused ]; then diagnostic='ID is neither ours nor from crates.io'; fi
		;;
	code-in-the-build)
		diagnostic='a package of ours runs code during the build'
		case $2 in
		build-script) printf 'fn main() {}\n' >crates/identity/build.rs ;;
		procedural-macro)
			write_workspace 'members = ["crates/identity", "crates/made"]'
			write_package crates/made made
			printf '\n[lib]\nproc-macro = true\n' >>crates/made/Cargo.toml
			printf 'pub fn shown() {}\n' >crates/made/src/lib.rs
			write_lock '
[[package]]
name = "made"
version = "0.1.0"
'
			;;
		esac
		;;
	needs-kani)
		printf '\npub fn other() {\n    only_in_a_proof();\n}\n' >>"$code"
		plant "$code"
		diagnostic='could not build the shipped code'
		log_mode=contains
		log=$FX/build-error.log
		printf 'only_in_a_proof\n' >"$log"
		;;
	committed-toolchain) printf '[toolchain]\nchannel = "nightly-fixture"\n' >rust-toolchain.toml ;;
	metadata-fails)
		: >"$FX/metadata-$2-fails"
		diagnostic='could not read the packages'
		log=$FX/metadata.log
		n=1
		while [ "$n" -le 43 ]; do
			printf 'metadata error line %s\n' "$n"
			n=$((n + 1))
		done >"$log"
		;;
	metadata-ordinary)
		mkdir -p crates/identity/tests crates/identity/examples crates/identity/benches
		printf 'fn main() {}\n' >crates/identity/src/main.rs
		cp crates/identity/src/main.rs crates/identity/examples/shown.rs
		cp crates/identity/src/main.rs crates/identity/benches/shown.rs
		printf '#[test]\nfn shown() {}\n' >crates/identity/tests/shown.rs
		;;
	check-fails)
		: >"$FX/check-fails"
		diagnostic='could not build the shipped code'
		log=$FX/check.log
		printf '%s\n' 'fake Cargo could not check the shipped code' >"$log"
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
	ended-by-a-signal)
		printf 'TERM\n' >"$FX/baseline.status"
		diagnostic='the proofs did not pass (exit 143)'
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
		printf '\nfn unrelated() {}\n' >>"$proof_file"
		write_patch "$patch" "$proof_file"
		diagnostic="$proof.patch changes $proof_file, not the code"
		log_mode=contains
		log=$FX/unshipped.log
		printf '"reason":"build-finished"\n' >"$log"
		;;
	patch-moves-another-file | patch-reads-another-file)
		printf '%s\n' "$proof.patch renames or copies a file" "$proof.patch changes docs/hidden.txt, not the code" >"$FX/fitting-reasons"
		if [ "$1" = patch-moves-another-file ]; then
			sed 's/^    true$/    false/' "$code" >docs/hidden.txt
			rm "$code"
			write_patch "$patch" "$code"
			printf '%s\n' "diff --git a/docs/hidden.txt b/$code" 'similarity index 100%' 'rename old docs/hidden.txt' "rename new $code" >>"$patch"
			printf '%s\n' "$proof.patch changes $code, not the code" >>"$FX/fitting-reasons"
		else
			cp "$code" docs/hidden.txt
			sed "s|a/$code|a/docs/hidden.txt|; /^index /d" "$patch" >"$FX/changed"
			cp "$FX/changed" "$patch"
		fi
		diagnostic="$proof.patch renames or copies a file"
		;;
	patch-deletes-a-file | patch-puts-a-link | patch-changes-a-mode)
		helper=crates/identity/src/helper.rs
		printf 'pub fn helper() {}\n' >"$helper"
		printf '\nmod helper;\n' >>"$code"
		git add -- "$helper"
		plant "$code"
		tree_before=$(git write-tree)
		case $1 in
		patch-deletes-a-file) git update-index --force-remove -- "$helper" ;;
		patch-puts-a-link)
			printf '../../../docs/rules.md' >"$FX/head-text"
			head_blob=$(git hash-object -w "$FX/head-text")
			git update-index --cacheinfo "120000,$head_blob,$helper"
			;;
		patch-changes-a-mode) git update-index --chmod=+x -- "$helper" ;;
		esac
		tree_after=$(git write-tree)
		git diff "$tree_before" "$tree_after" >>"$patch"
		git read-tree "$tree_before"
		diagnostic="$proof.patch changes $helper, not the code"
		;;
	patch-changes-a-name-with-a-blank)
		helper=crates/identity/src/helper.rs
		head_path="$helper "
		head_mode=100644
		head_text='pub fn helper() -> bool {
    true
}
'
		printf '%s' "$head_text" >"$helper"
		printf '\nmod helper;\n' >>"$code"
		git add -- "$helper"
		plant "$code"
		plant "$helper"
		sed "s|$helper|$head_path|g; s|^\([-+][-+][-+] .*\)\$|\1	|" "$patch" >"$FX/changed"
		cp "$FX/changed" "$patch"
		diagnostic="$proof.patch changes $head_path, not the code"
		;;
	patch-edits-another-path)
		other_file=crates/identity/tests/shown.rs
		mkdir -p "${other_file%/*}"
		printf 'fn shown() -> bool {\n    true\n}\n' >"$other_file"
		plant "$other_file"
		diagnostic="$proof.patch changes $other_file, not the code"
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
		if [ -n "$head_path" ]; then
			printf '%s' "$head_text" >"$FX/head-text"
			head_blob=$(git hash-object -w "$FX/head-text")
			git update-index --add --cacheinfo "$head_mode,$head_blob,$head_path"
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
		RUSTUP_TOOLCHAIN=wrong-toolchain
		CARGO_NET_OFFLINE=true
		CARGO_HOME=$FX/wrong-cargo
		CARGO_TARGET_DIR=$FX/wrong-target
		CARGO_BUILD_BUILD_DIR=$FX/wrong-build
		export GIT_SENTINEL CARGO_SENTINEL RUST_SENTINEL KANI_SENTINEL RUSTUP_SENTINEL \
			git_sentinel cargo_sentinel rust_sentinel kani_sentinel rustup_home \
			RUSTUP_HOME RUSTUP_TOOLCHAIN CARGO_NET_OFFLINE CARGO_HOME CARGO_TARGET_DIR CARGO_BUILD_BUILD_DIR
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
	code-in-the-build | other-package | registry-package | metadata-fails)
		if [ -n "$diagnostic" ] && [ -e "$FX/check-started" ]; then
			complain "cargo check ran despite expected refusal: $diagnostic ($2)"
		fi
		;;
	esac
	case $diagnostic in
	"ID is "*)
		package_id
		diagnostic="$id${diagnostic#ID}"
		;;
	*@RUN@* | *@COPY@* | *@NAME@*)
		[ -f "$FX/copy-dir" ] || complain 'Kani never ran'
		IFS= read -r run_dir <"$FX/run-dir"
		IFS= read -r copy_dir <"$FX/copy-dir"
		printf '%s\n' "$diagnostic" >"$FX/diagnostic"
		sed "s|@RUN@|$run_dir|g; s|@COPY@|$copy_dir|g; s|@NAME@|${copy_dir##*/}|g" "$FX/diagnostic" >"$FX/changed"
		IFS= read -r diagnostic <"$FX/changed"
		;;
	esac
	if [ "$1" = timeout ]; then
		timeout_failure 'FAIL kani: the proofs did not pass'
	elif [ -n "$diagnostic" ]; then
		if [ -f "$FX/fitting-reasons" ]; then
			expect_status 1
			IFS= read -r actual_reason <"$FX/stderr" || complain 'missing diagnostic'
			if grep -Fxq -e "${actual_reason#FAIL kani: }" "$FX/fitting-reasons"; then
				diagnostic=${actual_reason#FAIL kani: }
				log=
			fi
		fi
		failure "FAIL kani: $diagnostic" "$log" "$log_mode"
		case $1 in
		head-target-dir)
			[ ! -e "$FX/archived-kani-proofs-ran" ] || complain "archived script ran with $2 in HEAD"
			equal_file "$FX/kani-calls" /dev/null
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
		kani_passed
		if [ "$1" = two-markers ]; then
			two_different_markers
			return
		fi
		if [ "$1" = two-shipped-files ]; then
			lines "$FX/kani-calls" fetch metadata metadata check baseline marked marked planted
			sort "$FX/marked" >"$FX/marked-files"
			lines "$FX/marked-files" "$helper" "$code"
		else
			lines "$FX/kani-calls" fetch metadata metadata check baseline marked planted
			lines "$FX/marked" "$marked_file"
		fi
		if [ "$1" = committed-toolchain ]; then
			lines "$FX/toolchains" 'fetch 1.100.1' 'metadata 1.100.1' 'metadata 1.100.1' 'check 1.100.1' 'check 1.100.1'
		fi
		[ ! -e "$FX/working-tree-marker" ] || complain 'working-tree script ran instead of HEAD'
		IFS= read -r run_dir <"$FX/run-dir" || complain 'missing recorded RUN directory'
		case $run_dir in
		"$FX/project"/*) complain "RUN is inside the checkout: $run_dir" ;;
		esac
		[ ! -e "$run_dir" ] || complain "RUN remains after success: $run_dir"
		if [ "$1" = env-isolation ]; then
			for env_file in "$FX/env-fetch" "$FX/env-metadata-own" "$FX/env-metadata-all" "$FX/env-check" "$FX/env-marked" "$FX/env-baseline" "$FX/env-planted" "$FX/env-rustup"; do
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
				if grep -Fxq 'RUSTUP_TOOLCHAIN=wrong-toolchain' "$env_file"; then
					complain "RUSTUP_TOOLCHAIN leaked into ${env_file##*/}"
				fi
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
	ended-by-a-signal)
		printf 'TERM\n' >"$FX/T.cfg.status"
		diagnostic='T did not pass (exit 143)'
		log=$FX/T.cfg.log
		;;
	other-timeout)
		printf '#!/bin/sh\nexit 99\n' >"$FX/bin/timeout"
		chmod +x "$FX/bin/timeout"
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
	FIXTURE_CARGO=$(CDPATH='' cd "$repo" && RUSTUP_AUTO_INSTALL=0 rustup which cargo)
	FIXTURE_RUSTC=$(CDPATH='' cd "$repo" && RUSTUP_AUTO_INSTALL=0 rustup which rustc)
	export FIXTURE_CARGO FIXTURE_RUSTC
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
	shipped_text='pub fn shipped() -> bool {\n    true\n}\n'
	sub=crates/identity/src/sub
	run_case kani_accepts_a_shipped_file_in_a_subfolder_relative kani_case shipped $sub/shipped.rs '#[path = "sub/shipped.rs"]
mod shipped;' "$shipped_text" "$sub/shipped.rs:"
	run_case kani_accepts_a_shipped_file_in_a_subfolder_absolute kani_case shipped $sub/shipped.rs '#[path = "sub/shipped.rs"]
mod shipped;' "$shipped_text" "@COPY@/$sub/shipped.rs:"
	run_case kani_accepts_a_shipped_file_with_a_space_in_path kani_case shipped "$sub/shipped file.rs" '#[path = "sub/shipped file.rs"]
mod shipped;' "$shipped_text" "$sub/shipped\ file.rs:"
	run_case kani_strips_inherited_env_and_isolates_cargo kani_case env-isolation
	run_case kani_refuses_a_planted_file_rename kani_case rename
	run_case kani_refuses_a_planted_file_copy kani_case copy
	run_case kani_accepts_a_wrapped_source_rule kani_case wrapped
	run_case kani_requires_one_rust_version kani_case rust-version
	run_case kani_refuses_conditional_code_outside_proofs kani_case kani-outside
	run_case kani_refuses_a_feature_gated_proof kani_case refused-text "$proof_file" 8 "$unreadable" '#[kani::proof]
#[cfg(feature = "optional")]
fn hidden_case() {
    kani::cover!(true);
}'
	run_case kani_refuses_a_cfg_gated_proof kani_case refused-text "$proof_file" 8 "$unreadable" '#[kani::proof]
#[cfg(windows)]
fn hidden_case() {
    kani::cover!(true);
}'
	run_case kani_requires_an_undeclared_proof_to_run kani_case hidden-proof crates/identity/src/unused
	run_case kani_requires_a_proof_outside_crates_to_run kani_case hidden-proof docs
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
	run_case kani_allows_proof_and_an_escape_in_a_proofs_file kani_case allowed-proof-text
	run_case kani_refuses_a_proof_with_parameters kani_case proof-parameters
	run_case kani_accepts_an_unwind_limit_on_a_proof kani_case proof-attributes
	run_case kani_refuses_an_unguarded_proofs_declaration kani_case ordinary-reference 'mod proofs;'
	run_case kani_refuses_a_proofs_path_attribute kani_case ordinary-reference '#[path = "proofs.rs"] mod hidden;'
	run_case kani_refuses_a_proofs_include kani_case ordinary-reference 'include!("proofs.rs");'
	run_case kani_refuses_a_planted_unguarded_proofs_declaration kani_case planted-reference 'mod proofs;'
	run_case kani_refuses_a_planted_proofs_path_attribute kani_case planted-reference '#[path = "proofs.rs"] mod hidden;'
	run_case kani_refuses_a_planted_proofs_include kani_case planted-reference 'include!("proofs.rs");'
	run_case kani_refuses_failed_dependency_fetch kani_case fetch
	run_case kani_allows_ordinary_workspace_targets kani_case metadata-ordinary
	run_case kani_refuses_failed_metadata_and_reports_exact_log_tail kani_case metadata-fails own
	run_case kani_refuses_failed_metadata_of_all_packages_and_reports_exact_log_tail kani_case metadata-fails all
	run_case kani_refuses_failed_shipped_code_check kani_case check-fails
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
	run_case patch_that_changes_another_path_fails kani_case patch-edits-another-path
	run_case patch_that_renames_a_file_to_a_shipped_one_fails kani_case patch-moves-another-file
	run_case patch_that_reads_another_file_for_a_shipped_one_fails kani_case patch-reads-another-file
	run_case patch_that_deletes_a_shipped_file_fails kani_case patch-deletes-a-file
	run_case patch_that_puts_a_link_in_place_of_a_shipped_file_fails kani_case patch-puts-a-link
	run_case patch_that_changes_the_mode_of_a_shipped_file_fails kani_case patch-changes-a-mode
	run_case patch_that_changes_a_file_name_with_a_blank_at_the_end_fails kani_case patch-changes-a-name-with-a-blank
	run_case kani_refuses_a_reported_proof_that_is_not_in_the_list kani_case unlisted-proof
	run_case kani_rejects_a_patch_that_does_not_apply kani_case patch-does-not-apply
	run_case kani_does_not_count_a_compile_error kani_case compile-error
	run_case kani_does_not_count_an_unrelated_check kani_case other-check
	run_case kani_does_not_count_a_different_failed_proof kani_case wrong-proof
	run_case file_that_no_mod_line_loads_is_not_shipped unshipped_case no-mod-line
	run_case file_that_is_only_read_as_text_is_not_shipped unshipped_case read-as-text
	run_case file_behind_a_test_module_is_not_shipped unshipped_case test-module
	run_case file_of_a_package_outside_the_build_is_not_shipped unshipped_case other-package
	run_case file_named_only_in_a_dependency_file_is_not_shipped unshipped_case named-in-a-dependency-file
	run_case patch_that_adds_the_mod_line_for_a_helper_fails unshipped_case adds-mod-line
	run_case patch_that_adds_a_file_fails unshipped_case adds-file
	message='{"reason":"compiler-message","message":{"rendered":"'
	run_case other_error_does_not_make_a_file_shipped_as_a_warning unshipped_case other-error \
		"${message}warning: @MARKER@\",\"\$message_type\":\"diagnostic\",\"children\":[],\"level\":\"warning\",\"message\":\"@MARKER@\",\"spans\":[],\"code\":null}}"
	run_case other_error_does_not_make_a_file_shipped_in_a_longer_message unshipped_case other-error \
		"${message}error: @MARKER@ is not all\",\"\$message_type\":\"diagnostic\",\"children\":[],\"level\":\"error\",\"message\":\"@MARKER@ is not all\",\"spans\":[],\"code\":null}}"
	run_case other_error_does_not_make_a_file_shipped_only_in_rendered unshipped_case other-error \
		"${message}error: @MARKER@\",\"\$message_type\":\"diagnostic\",\"children\":[],\"level\":\"error\",\"message\":\"another error\",\"spans\":[],\"code\":null}}"
	run_case marker_is_new_in_every_run_and_in_no_variable new_marker_case

	other=crates/identity/src/extra.rs
	while IFS='|' read -r suffix word text; do
		run_case "forbidden_word_in_the_code_fails_$suffix" kani_case refused-text "$code" 7 ": $word is not allowed here" "$text" </dev/null
	done <<'CASES'
cfg_attr|cfg_attr|#[cfg_attr(windows, allow(dead_code))] pub fn shown() {}
cfg_select|cfg_select|cfg_select! { windows => { pub fn shown() {} } _ => { pub fn shown() {} } }
macro_rules|macro_rules|macro_rules! shown { () => {}; }
include|include|include!("x.rs");
include_import|include|use std::include as load;
debug_assert|debug_assert|pub fn shown() { debug_assert!(true); }
debug_assert_eq|debug_assert_eq|pub fn shown() { debug_assert_eq!(1, 1); }
debug_assert_ne|debug_assert_ne|pub fn shown() { debug_assert_ne!(1, 2); }
in_a_comment|include|// include
in_a_longer_text|cfg_attr|pub const SHOWN: &str = "cfg_attr here";
bare_cfg|cfg|// cfg
raw_cfg|cfg|#[r#cfg(panic = "abort")] pub fn shown() {}
cfg_with_a_space|cfg|#[cfg (windows)] pub fn shown() {}
cfg_panic|cfg|#[cfg(panic = "abort")] pub fn shown() {}
cfg_feature|cfg|#[cfg(feature = "x")] pub fn shown() {}
cfg_debug_assertions|cfg|#[cfg(debug_assertions)] pub fn shown() {}
cfg_target_arch|cfg|#[cfg(target_arch = "x86_64")] pub fn shown() {}
cfg_nested|cfg|#[cfg(any(unix, not(panic = "abort")))] pub fn shown() {}
cfg_empty_any|cfg|#[cfg(any())] pub fn shown() {}
cfg_empty_all|cfg|#[cfg(all())] pub fn shown() {}
cfg_macro|cfg|pub fn shown() -> bool { cfg!(debug_assertions) }
CASES
	run_case forbidden_word_in_the_code_fails_cfg_over_two_lines kani_case refused-text "$code" 7 ': cfg is not allowed here' '#[cfg(any(windows,
    unix))]
pub fn shown() {}'
	run_case forbidden_word_in_the_code_fails_in_an_unloaded_file kani_case refused-text "$other" 1 ': include is not allowed here' '// include'
	run_case forbidden_word_in_the_code_fails_in_a_planted_copy kani_case planted-text 7 ': include is not allowed here' '// include'
	run_case forbidden_word_in_the_code_fails_as_a_planted_condition kani_case planted-text 7 ': cfg is not allowed here' '#[cfg(panic = "abort")] pub fn shown() {}'
	while IFS='|' read -r suffix word text; do
		run_case "forbidden_word_in_a_proofs_file_fails_$suffix" kani_case refused-text "$proof_file" 7 ": $word is not allowed here" "$text" </dev/null
	done <<'CASES'
mod|mod|mod shown {}
include|include|use std::include as load;
impl|impl|struct Shown; impl Shown { fn shown() {} }
macro_rules|macro_rules|macro_rules! shown { () => {}; }
in_a_comment|impl|// impl
in_a_quoted_text|include|const SHOWN: &str = "include";
CASES
	while IFS='|' read -r suffix text; do
		run_case "other_attribute_in_a_proofs_file_fails_$suffix" kani_case refused-text "$proof_file" 8 "$unreadable" "#[kani::proof]
$text
fn other_case() {
    kani::cover!(true);
}" </dev/null
	done <<'CASES'
path|#[path = "x.rs"]
stub|#[kani::stub(a, b)]
stub_verified|#[kani::stub_verified(a)]
solver|#[kani::solver(bin = "x")]
should_panic|#[kani::should_panic]
no_mangle|#[unsafe(no_mangle)]
unwind_without_a_number|#[kani::unwind(LIMIT)]
CASES
	run_case other_attribute_in_a_proofs_file_fails_as_a_character_in_a_text kani_case refused-text "$proof_file" 7 "$unreadable" 'const SHOWN: &str = "#";'
	run_case escape_in_a_manifest_fails kani_case refused-text crates/identity/Cargo.toml 5 ': \ is not allowed here' 'description = "\u0061"'
	run_case escape_in_a_manifest_fails_in_another_letter_case kani_case refused-text docs/cArGo.ToMl 1 ': \ is not allowed here' 'description = "\u0061"'
	run_case condition_in_a_manifest_fails kani_case refused-text crates/identity/Cargo.toml 5 ': cfg is not allowed here' "[target.'cfg(panic = \"abort\")'.dependencies]"
	run_case kani_settings_in_the_root_manifest_fail kani_case refused-text Cargo.toml 7 "$used_outside" '[workspace.metadata.kani]
flags = { default-unwind = 1 }'
	run_case kani_settings_in_the_root_manifest_fail_in_quotes kani_case refused-text Cargo.toml 7 "$used_outside" '[workspace.metadata."kani"]
flags = { default-unwind = 1 }'
	run_case kani_settings_in_the_root_manifest_fail_in_another_letter_case kani_case other-manifest
	run_case kani_settings_in_the_root_manifest_fail_after_the_allowed_text kani_case refused-text Cargo.toml 8 "$used_outside" '[workspace.lints.rust]
unexpected_cfgs = { level = "warn", check-cfg = ["cfg(kani)"] } # shown'
	run_case kani_lint_line_in_the_manifest_of_a_package_fails kani_case refused-text crates/identity/Cargo.toml 6 "$used_outside" '[lints.rust]
unexpected_cfgs = { level = "warn", check-cfg = ["cfg(kani)"] }'
	run_case other_module_named_proofs_fails kani_case refused-text "$code" 7 "$used_outside" 'mod proofs { pub fn shown() {} }'
	run_case other_module_named_proofs_fails_in_another_file kani_case refused-text "$other" 1 "$used_outside" 'mod proofs { pub fn shown() {} }'
	run_case kani_inside_a_cfg_attr_fails kani_case refused-text "$code" 7 "$used_outside" '#[cfg_attr(kani, path = "x.rs")] mod shown;'
	run_case file_that_only_kani_reads_is_checked_as_a_text_file kani_case read-by-kani baseline crates/identity/src/shown.txt "$used_outside" '// kani'
	run_case file_that_only_kani_reads_is_checked_outside_crates kani_case read-by-kani baseline docs/shown.rs "$used_outside" '// kani'
	run_case file_that_only_kani_reads_is_checked_for_other_words kani_case read-by-kani baseline docs/shown.txt ': macro_rules is not allowed here' '// macro_rules'
	run_case file_that_only_kani_reads_is_checked_after_a_planted_bug kani_case read-by-kani planted docs/shown.txt "$used_outside" '// kani'
	run_case file_that_only_kani_reads_is_checked_as_a_proofs_file_outside_crates kani_case unlisted-proofs-file
	run_case file_that_only_the_normal_build_reads_is_checked_in_another_folder proof_in_the_normal_build_case crates/plain/extra/x.rs ../extra/x.rs
	run_case file_that_only_the_normal_build_reads_is_checked_as_a_text_file proof_in_the_normal_build_case crates/plain/extra/x.txt ../extra/x.txt
	run_case file_that_only_the_normal_build_reads_is_checked_in_a_tests_folder proof_in_the_normal_build_case crates/plain/tests/x.rs ../tests/x.rs
	run_case file_that_only_the_normal_build_reads_is_checked_outside_crates proof_in_the_normal_build_case docs/x.rs ../../../docs/x.rs
	run_case proof_that_no_build_reads_fails_in_a_test proof_that_no_build_reads_case crates/plain/tests/x.rs 2 "$declaration"
	run_case proof_that_no_build_reads_fails_in_an_example proof_that_no_build_reads_case crates/plain/examples/x.rs 3 'fn main() {}
#[cfg(kani)]
#[kani::proof]
fn hidden_case() {
    kani::cover!(true);
    assert!(false, "proof: shown");
}'
	run_case proof_that_no_build_reads_fails_after_a_space proof_that_no_build_reads_case crates/plain/examples/x.rs 4 'fn main() {}
#[cfg(kani)]
mod shown {
    #[kani::proof]
    fn hidden_case() {
        kani::cover!(true);
        assert!(false, "proof: shown");
    }
}'
	run_case file_that_kani_does_not_read_may_name_it kani_case read-by-kani none docs/shown.txt '' '// kani'
	for place in head planted; do
		run_case "text_above_a_declaration_fails_directly_in_$place" kani_case "text-above-$place" 2 '#[path = "x.rs"]'
		run_case "text_above_a_declaration_fails_before_a_blank_line_in_$place" kani_case "text-above-$place" 3 '#[path = "x.rs"]
'
		run_case "text_above_a_declaration_fails_to_a_shipped_file_in_$place" kani_case "text-above-$place" 2 '#[path = "shown.rs"]'
		run_case "text_above_a_declaration_fails_before_a_long_comment_in_$place" kani_case "text-above-$place" 4 '#[path = "x.rs"]
/* a comment
over two lines */'
		run_case "text_above_a_declaration_fails_as_an_inner_attribute_in_$place" kani_case "text-above-$place" 2 '#![allow(dead_code)]'
	done

	run_case proofs_folder_outside_src_fails misplaced_proofs_case outside-src crates/plain/extra/proofs/mod.rs
	run_case proofs_file_outside_src_fails misplaced_proofs_case outside-src crates/plain/extra/proofs.rs
	run_case proofs_folder_in_src_fails misplaced_proofs_case folder-in-src
	run_case proofs_file_of_another_module_fails misplaced_proofs_case another-module
	run_case proofs_file_of_another_module_fails_in_a_bin_folder misplaced_proofs_case bin-folder
	run_case proofs_file_of_another_module_fails_after_a_path_attribute misplaced_proofs_case path-attribute
	run_case proofs_file_of_another_module_fails_in_another_letter_case misplaced_proofs_case another-letter-case
	run_case declaration_that_a_planted_bug_adds_fails kani_case planted-declaration
	run_case missing_proofs_file_is_reported_before_other_faults kani_case declaration-and-other-faults

	run_case kani_is_reported_before_an_earlier_forbidden_word kani_case refused-text "$code" 8 "$used_outside" '// include
// kani'
	run_case unreadable_proof_is_reported_before_an_earlier_forbidden_word kani_case refused-text "$proof_file" 8 "$unreadable" 'mod shown {}
#[inline]'
	run_case code_that_only_builds_under_kani_fails kani_case needs-kani
	run_case path_that_is_not_allowed_fails_through_proc kani_case refused-path baseline "/proc/self/cwd/$code"
	run_case path_that_is_not_allowed_fails_with_two_dots kani_case refused-path baseline crates/identity/src/../src/lib.rs
	run_case path_that_is_not_allowed_fails_with_two_dots_below_the_copy kani_case refused-path baseline @COPY@/crates/identity/src/../src/lib.rs
	run_case path_that_is_not_allowed_fails_in_a_proofs_folder kani_case refused-path baseline crates/identity/src/limit/proofs/mod.rs crates/identity/src/limit/proofs/mod.rs
	run_case path_that_is_not_allowed_fails_in_a_proofs_folder_at_the_root kani_case refused-path baseline proofs/mod.rs proofs/mod.rs
	run_case path_that_is_not_allowed_fails_with_a_dot_folder kani_case refused-path baseline @RUN@/cargo/registry/./src/x.rs
	run_case path_that_is_not_allowed_fails_with_two_slashes kani_case refused-path baseline @RUN@/cargo/registry//src/x.rs
	run_case path_that_is_not_allowed_fails_to_our_code_through_the_cargo_folder kani_case refused-path baseline "@RUN@/cargo/../@NAME@/$code"
	run_case paths_of_other_packages_with_two_dots_pass kani_case other-package-with-two-dots
	run_case path_that_is_not_allowed_fails_in_another_letter_case kani_case refused-path baseline crates/identity/src/limit/proofs.rs crates/identity/src/limit/Proofs.rs
	run_case path_that_is_not_allowed_fails_outside_the_copy kani_case refused-path baseline /outside/shown.rs
	run_case path_that_is_not_allowed_fails_beside_the_cargo_folder kani_case refused-path baseline @RUN@/cargo-other/shown.rs
	run_case path_that_is_not_allowed_fails_above_the_cargo_folder kani_case refused-path baseline @RUN@/cargo/../shown.rs
	run_case path_that_is_not_allowed_fails_after_a_planted_bug kani_case refused-path planted "/proc/self/cwd/$code"
	run_case variable_read_during_a_build_fails_with_a_value kani_case build-variable baseline '# env-dep:SHOWN=1'
	run_case variable_read_during_a_build_fails_without_a_value kani_case build-variable baseline '# env-dep:SHOWN'
	run_case variable_read_during_a_build_fails_after_a_planted_bug kani_case build-variable planted '# env-dep:SHOWN=1'
	run_case variable_read_during_a_build_fails_as_a_version_without_a_value kani_case build-variable baseline '# env-dep:CARGO_PKG_VERSION'
	run_case variable_read_during_a_build_fails_as_a_rust_version kani_case build-variable baseline '# env-dep:CARGO_PKG_RUST_VERSION=1.100'
	run_case variable_read_during_a_build_fails_as_a_part_of_the_version kani_case build-variable baseline '# env-dep:CARGO_PKG_VERSION_MAJOR=1'
	run_case variable_read_during_a_build_fails_in_another_letter_case kani_case build-variable baseline '# env-dep:cargo_pkg_version=1.0.0'
	run_case variable_read_during_a_build_fails_after_the_allowed_line kani_case build-variable baseline '# env-dep:CARGO_PKG_VERSION=1.0.0
# env-dep:SHOWN=1'
	run_case variable_read_during_a_build_fails_in_a_second_package_with_proofs variable_in_another_package_case with-proofs
	run_case variable_read_during_a_build_fails_in_a_package_that_proven_code_needs variable_in_another_package_case needed-by-proven-code
	run_case package_without_proofs_may_read_a_variable package_without_proofs_case
	run_case packages_with_proofs_are_built_in_one_call two_packages_case
	run_case head_without_a_package_with_proofs_fails no_package_with_proofs_case
	run_case head_without_a_package_with_proofs_fails_outside_crates no_package_with_proofs_case docs
	run_case head_without_a_package_with_proofs_fails_in_a_tests_folder no_package_with_proofs_case crates/identity/tests
	run_case package_version_read_during_a_build_passes kani_case package-version
	run_case package_that_is_not_ours_fails_when_excluded_in_crates kani_case other-package excluded crates/outside
	run_case package_that_is_not_ours_fails_when_excluded_outside_crates kani_case other-package excluded tools/outside
	run_case package_that_is_not_ours_fails_outside_the_repository kani_case other-package outside-repository
	run_case package_that_is_not_ours_fails_through_patch kani_case other-package patch
	run_case package_that_is_not_ours_fails_from_git kani_case other-package git
	run_case package_that_is_not_ours_fails_from_another_registry kani_case registry-package registry+https://example.invalid/index refused
	run_case package_that_is_not_ours_fails_from_a_similar_registry kani_case registry-package registry+https://github.com/rust-lang/crates.io-index-copy refused
	run_case package_from_crates_io_with_a_build_script_passes kani_case registry-package registry+https://github.com/rust-lang/crates.io-index allowed
	run_case build_script_and_procedural_macro_of_ours_fail_build_script kani_case code-in-the-build build-script
	run_case build_script_and_procedural_macro_of_ours_fail_procedural_macro kani_case code-in-the-build procedural-macro
	run_case missing_dependency_files_of_kani_fail kani_case no-dependency-file baseline
	run_case missing_dependency_files_of_kani_fail_after_a_planted_bug kani_case no-dependency-file planted
	run_case missing_dependency_files_of_kani_fail_without_a_rust_file_of_ours kani_case no-rust-file-of-ours
	run_case missing_dependency_files_of_the_normal_build_fail no_files_of_the_normal_build_case
	run_case missing_dependency_files_of_the_normal_build_fail_without_a_rust_file_of_ours no_files_of_the_normal_build_case "$source_file"
	run_case path_that_the_normal_build_may_not_read_fails_when_absolute path_of_the_normal_build_case absolute
	run_case path_that_the_normal_build_may_not_read_fails_with_two_dots path_of_the_normal_build_case two-dots
	run_case committed_toolchain_file_does_not_choose_cargo kani_case committed-toolchain

	run_case proofs_next_to_their_declarations_pass proofs_next_to_their_declarations_case
	run_case allowed_conditions_and_quoted_words_pass kani_case allowed-words
	main_text='fn shipped() -> bool {\n    true\n}\n\nfn main() {\n    shipped();\n}\n'
	run_case shipped_files_in_every_place_pass_main kani_case shipped crates/identity/src/main.rs '' "$main_text" crates/identity/src/main.rs:
	run_case shipped_files_in_every_place_pass_bin kani_case shipped crates/identity/src/bin/x.rs '' "$main_text" crates/identity/src/bin/x.rs:
	run_case shipped_files_in_every_place_pass_nested_module kani_case shipped $sub/shipped.rs 'mod sub {
    pub mod shipped;
}' "$shipped_text" $sub/shipped.rs:
	run_case shipped_files_in_every_place_pass_path kani_case shipped crates/identity/src/named.rs '#[path = "named.rs"]
mod shipped;' "$shipped_text" crates/identity/src/named.rs:
	run_case shipped_files_in_every_place_pass_without_a_last_line_break kani_case shipped crates/identity/src/shipped.rs 'mod shipped;' "$shipped_text// end" crates/identity/src/shipped.rs:
	run_case variables_and_paths_of_other_packages_pass kani_case other-packages-dependency-file
	run_case patch_that_changes_two_shipped_files_passes kani_case two-shipped-files
	run_case marker_is_new_for_each_file_in_one_run kani_case two-markers
	run_case kani_limit_kills_a_term_ignoring_process_and_child kani_case timeout
	run_case kani_refuses_a_passing_log_of_a_call_ended_by_a_signal kani_case ended-by-a-signal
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
run_case tla_refuses_a_passing_log_of_a_call_ended_by_a_signal tla_case ended-by-a-signal
run_case tla_does_not_use_a_timeout_command tla_case other-timeout

printf '%s cases: %s passed, %s failed, 0 skipped\n' "$((passed + failed))" "$passed" "$failed"
[ "$failed" -eq 0 ]
