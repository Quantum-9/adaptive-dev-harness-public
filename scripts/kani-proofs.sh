set -eu
LC_ALL=C
export LC_ALL

if [ $# -ne 2 ]; then
	printf 'kani-proofs: expected the run folder and the tool folder\n' >&2
	exit 2
fi
kani_run=$1
kani_tools=$2
kani_log=
trap 'cd / && rm -rf "$kani_run/target" "$kani_run/build" "$kani_run/cargo"' EXIT

kani_fail() {
	printf 'FAIL kani: %s\n' "$1" >&2
	if [ -n "$kani_log" ]; then
		printf 'last 40 lines of %s:\n' "$kani_log" >&2
		tail -n 40 "$kani_log" >&2
	fi
	exit 1
}

sh scripts/proof-tools.sh kani "$kani_tools"
. scripts/pins.sh
. scripts/proof-lib.sh
pins_load .config/pins.txt
proof_os=$(uname -s)
proof_arch=$(uname -m)
proof_triple=$(proof_platform "$proof_os-$proof_arch")
kani_version=$(pins_version kani "$proof_triple")
kani_home=$kani_tools/kani-$kani_version
read -r kani_channel <"$kani_home/rust-toolchain-version" || [ -n "$kani_channel" ]

kani_ready() {
	kani_lines=$(grep -c '^rust-version = "[0-9]*\.[0-9]*\.[0-9]*"$' "$kani_dir/Cargo.toml") || :
	[ "$kani_lines" = 1 ] || kani_fail 'cannot find rust-version'
	# EXTERNAL: https://github.com/model-checking/kani/blob/kani-0.68.0/rust-toolchain.toml Kani is built with a nightly compiler whose patch number is always 0, and it has no option to ignore rust-version.
	sed 's/^\(rust-version = "[0-9]*\.[0-9]*\)\.[0-9]*"$/\1"/' "$kani_dir/Cargo.toml" >"$kani_run/Cargo.toml"
	mv "$kani_run/Cargo.toml" "$kani_dir/Cargo.toml"
}

kani_copy() {
	kani_dir=$kani_run/$1
	mkdir "$kani_dir"
	tar -xf "$kani_run/head.tar" -C "$kani_dir"
	kani_ready
}

kani_listed() {
	kani_bad=$(awk -v names="$kani_run/listed" '
		function bad() { print NR; failed = 1; exit }
		{ sub(/^[ \t]+/, ""); sub(/[ \t\r]+$/, "") }
		NR == 1 {
			if ($0 != "#![cfg(kani)]") { print "start"; failed = 1; exit }
			next
		}
		$0 == "#[kani::proof]" { if (open) bad(); open = 1; next }
		{ text = $0; gsub(/"proof: /, "", text) }
		text ~ /proof/ { bad() }
		!open || /^#\[.*\]$/ { next }
		!/^fn [A-Za-z0-9_]+\(\) \{$/ { bad() }
		{ open = 0; sub(/^fn /, ""); sub(/\(.*$/, ""); print >>names }
		END { if (!failed && (NR == 0 || open)) print (NR ? NR : "start") }
	' "$1")
	case $kani_bad in
	'') ;;
	start) kani_fail "$kani_path does not start with #![cfg(kani)]" ;;
	*) kani_fail "$kani_path:$kani_bad is not a readable proof" ;;
	esac
}

kani_sources() {
	: >"$kani_run/listed"
	find "$kani_dir/crates" -type f \( -name '*.rs' -o -name Cargo.toml \) >"$kani_run/sources"
	while IFS= read -r kani_file; do
		kani_path=${kani_file#"$kani_dir"/}
		case $kani_path in
		*/proofs.rs)
			! grep -q 'stub' "$kani_file" || kani_fail "$kani_path replaces code"
			kani_listed "$kani_file"
			continue
			;;
		*) ;;
		esac
		kani_line=$(kani_path=$kani_path awk '
			{ sub(/^[ \t]+/, ""); sub(/[ \t\r]+$/, "") }
			ENVIRON["kani_path"] == "crates/judge/src/mutants.rs" && $0 == "const PROOFS_ONLY: &[u8] = b\"#![cfg(kani)]\";" { next }
			open && $0 != "mod proofs;" { print NR; exit }
			open { open = 0; next }
			$0 == "#[cfg(kani)]" { open = 1; next }
			/(^|[^A-Za-z0-9_])(kani([^A-Za-z0-9_]|$)|mod proofs([^A-Za-z0-9_]|$)|proofs\.rs([^A-Za-z0-9_]|$))/ { print NR; exit }
		' "$kani_file")
		[ -z "$kani_line" ] || kani_fail "$kani_path:$kani_line uses kani outside a proofs module"
	done <"$kani_run/sources"
}

kani_field() {
	kani_value=$(sed -n "/^diff --git /q
s/^$1: //p" "$2")
	case $kani_value in
	'' | *"
"*) kani_fail "${2#"$kani_dir"/} needs one $1 line" ;;
	*) ;;
	esac
}

kani_call() {
	kani_status=0
	(
		cd "$kani_dir" || exit 125
		unset LD_LIBRARY_PATH
		PATH=$kani_home/bin:$PATH
		RUSTUP_TOOLCHAIN=$kani_channel
		CARGO_TARGET_DIR=$kani_run/target
		export PATH RUSTUP_TOOLCHAIN CARGO_TARGET_DIR
		exec sh "$kani_run/all/scripts/proof-limit.sh" "$kani_home/bin/cargo-kani" kani --output-format terse "$@"
	) >"$kani_log" 2>&1 || kani_status=$?
	kani_last=$(awk '/^Complete - / { last = $0 } END { print last }' "$kani_log")
}

kani_dir=$kani_run/all
kani_ready
kani_sources
kani_log=$kani_run/fetch.log
(cd "$kani_dir" && exec cargo fetch --locked) >"$kani_log" 2>&1 || kani_fail 'could not fetch dependencies'
CARGO_NET_OFFLINE=true
export CARGO_NET_OFFLINE

kani_log=$kani_run/metadata.log
(cd "$kani_dir" && exec cargo metadata --locked --no-deps --format-version 1) >"$kani_run/packages" 2>"$kani_log" || kani_fail 'could not read the packages'
kani_log=
! grep -Eq '"kind":\["(custom-build|proc-macro)"\]' "$kani_run/packages" || kani_fail 'a package of ours runs code during the build'

kani_log=$kani_run/build.log
(
	cd "$kani_dir" || exit 125
	CARGO_TARGET_DIR=$kani_run/build
	CARGO_BUILD_BUILD_DIR=$kani_run/build
	export CARGO_TARGET_DIR CARGO_BUILD_BUILD_DIR
	exec cargo check --locked --workspace
) >"$kani_log" 2>&1 || kani_fail 'could not build the shipped code'
kani_log=
find "$kani_run/build" -type f -name '*.d' -exec cat '{}' + >"$kani_run/dep-info"
kani_dir=$kani_dir awk '
	{ sub(/\r$/, "") }
	!/:$/ { next }
	{ sub(/:$/, ""); gsub(/\\ /, " ") }
	index($0, ENVIRON["kani_dir"] "/") == 1 { $0 = substr($0, length(ENVIRON["kani_dir"]) + 2) }
	/^crates\/.*\.rs$/
' "$kani_run/dep-info" >"$kani_run/shipped"
[ -s "$kani_run/shipped" ] || kani_fail 'cannot read what the build compiled'

kani_log=$kani_run/all.log
cp "$kani_run/listed" "$kani_run/wanted"
kani_call --workspace
[ "$kani_status" -eq 0 ] || kani_fail "the proofs did not pass (exit $kani_status)"
awk '
	/^Checking harness / { name = $3; sub(/\.\.\.$/, "", name); reached = "no" }
	$1 == "**" && /cover properties satisfied/ { reached = ($2 > 0 && $2 == $4) ? "yes" : "no" }
	/^VERIFICATION:- SUCCESSFUL$/ { print name, reached }
' "$kani_log" >"$kani_run/proofs"
kani_count=$(awk 'END { print NR }' "$kani_run/proofs")
[ "$kani_count" -gt 0 ] || kani_fail 'no proofs'
[ "$kani_last" = "Complete - $kani_count successfully verified harnesses, 0 failures, $kani_count total." ] ||
	kani_fail "cannot read Kani's report"

kani_seen=' '
while read -r kani_name kani_reached; do
	kani_short=${kani_name##*::}
	[ "$kani_reached" = yes ] || kani_fail "$kani_short proves nothing: no cover property, or one that cannot happen"
	case $kani_seen in
	*" $kani_short "*) kani_fail "two proofs are named $kani_short" ;;
	*) kani_seen="$kani_seen$kani_short " ;;
	esac
done <"$kani_run/proofs"

while read -r kani_name; do
	case $kani_seen in
	*" $kani_name "*) ;;
	*) kani_fail "$kani_name did not run" ;;
	esac
done <"$kani_run/wanted"
kani_twice=$(awk 'seen[$0]++ { print; exit }' "$kani_run/wanted")
[ -z "$kani_twice" ] || kani_fail "two proofs are named $kani_twice"
kani_wanted=$(awk 'END { print NR }' "$kani_run/wanted")
[ "$kani_wanted" -eq "$kani_count" ] || kani_fail "cannot read Kani's report"

kani_log=
kani_planted=' '
for kani_patch in "$kani_dir"/tests/kani/*/*.patch; do
	[ -f "$kani_patch" ] || continue
	kani_short=${kani_patch##*/}
	kani_short=${kani_short%.patch}
	case $kani_seen in
	*" $kani_short "*) ;;
	*) kani_fail "${kani_patch#"$kani_dir"/} has no proof" ;;
	esac
	case $kani_planted in
	*" $kani_short "*) kani_fail "two planted bugs for $kani_short" ;;
	*) kani_planted="$kani_planted$kani_short " ;;
	esac
	kani_field Rule "$kani_patch"
	kani_rule=$kani_value
	kani_field Limits "$kani_patch"
	kani_limits=$kani_value
	kani_field Source "$kani_patch"
	kani_found=$(cd "$kani_dir" && proof_quoted "$kani_value" "$kani_rule")
	[ "$kani_found" = yes ] || kani_fail "the rule of $kani_short is not in $kani_value"
	printf '%s: %s [%s] Limits: %s\n' "$kani_short" "$kani_rule" "$kani_value" "$kani_limits" >>"$kani_run/rules"
done

while read -r kani_name _; do
	kani_short=${kani_name##*::}
	case $kani_planted in
	*" $kani_short "*) ;;
	*) kani_fail "$kani_short has no planted bug" ;;
	esac
done <"$kani_run/proofs"

while read -r kani_name _; do
	kani_short=${kani_name##*::}
	kani_log=
	kani_copy "$kani_short"
	for kani_patch in "$kani_dir"/tests/kani/*/"$kani_short.patch"; do
		kani_package=${kani_patch%/*}
		kani_package=${kani_package##*/}
		! grep -Eq '^(rename|copy) (from|to) ' "$kani_patch" || kani_fail "$kani_short.patch renames or copies a file"
		(cd "$kani_dir" && exec env GIT_CEILING_DIRECTORIES="$kani_run" git apply --numstat -- "$kani_patch") >"$kani_run/changes" 2>"$kani_run/apply.log" ||
			kani_fail "cannot plant tests/kani/$kani_package/$kani_short.patch"
		while read -r _ _ kani_path; do
			case $kani_path in
			*/proofs.rs) kani_fail "$kani_short.patch changes $kani_path, not the code" ;;
			"crates/$kani_package/src/"*.rs) grep -Fxq -- "$kani_path" "$kani_run/shipped" || kani_fail "$kani_short.patch changes $kani_path, not the code" ;;
			*) kani_fail "$kani_short.patch changes $kani_path, not the code" ;;
			esac
		done <"$kani_run/changes"
		(cd "$kani_dir" && exec env GIT_CEILING_DIRECTORIES="$kani_run" git apply -- "$kani_patch") >"$kani_run/apply.log" 2>&1 ||
			kani_fail "cannot plant tests/kani/$kani_package/$kani_short.patch"
	done
	kani_sources
	kani_log=$kani_run/$kani_short.log
	kani_call -p "$kani_package" --harness "$kani_name" --exact
	if [ "$kani_status" -ne 1 ] ||
		! grep -qx "Verification failed for - $kani_name" "$kani_log" ||
		[ "$kani_last" != 'Complete - 0 successfully verified harnesses, 1 failures, 1 total.' ] ||
		! grep -q '^Failed Checks: "\{0,1\}proof: ' "$kani_log"; then
		kani_fail "$kani_short did not catch its planted bug"
	fi
done <"$kani_run/proofs"

cat "$kani_run/rules"
printf 'pass kani: %s proofs, %s planted bugs caught\n' "$kani_count" "$kani_count"
cd /
rm -rf "$kani_run"
