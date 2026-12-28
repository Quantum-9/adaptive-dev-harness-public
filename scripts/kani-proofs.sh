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
	kani_rust=$(sed -n 's/^rust-version = "\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)"$/\1/p' "$kani_dir/Cargo.toml")
	case $kani_rust in
	'' | *"
"*) kani_fail 'cannot find rust-version' ;;
	*) ;;
	esac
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

kani_check_proofs() {
	kani_bad=$(kani_names=$kani_run/listed awk '
		function refuse(reason) { print reason; refused = 1; exit }
		NR == 1 && $0 != "#![cfg(kani)]" { refuse(" does not start with #![cfg(kani)]") }
		NR == 1 { next }
		word == "" && match(" " $0 " ", /[^A-Za-z0-9_](mod|include|impl|macro_rules)[^A-Za-z0-9_]/) {
			word = ":" NR ": " substr(" " $0, RSTART + 1, RLENGTH - 2) " is not allowed here"
		}
		{ sub(/^[ \t]+/, ""); sub(/[ \t]+$/, "") }
		$0 == "#[kani::proof]" && !open { open = 1; next }
		/^#\[kani::unwind\([0-9]+\)\]$/ { next }
		open && /^fn [A-Za-z0-9_]+\(\) \{$/ {
			open = 0
			sub(/^fn /, "")
			sub(/\(.*$/, "")
			print >>ENVIRON["kani_names"]
			next
		}
		open || /#/ { refuse(":" NR " is not a readable proof") }
		END {
			if (refused) exit
			if (NR == 0) print " does not start with #![cfg(kani)]"
			else if (open) print ":" NR " is not a readable proof"
			else if (word != "") print word
		}
	' "$kani_dir/$kani_path")
	[ -z "$kani_bad" ] || kani_fail "$kani_path$kani_bad"
}

kani_check_code() {
	kani_bad=$(kani_code=$kani_path kani_listed=$kani_run/proof-files awk '
		function outside(line) { print ":" line " uses kani outside a proofs module"; refused = 1; exit }
		function after_condition(text) {
			if (sub(/^(windows|unix|test|target_os[ \t]*=[ \t]*"[A-Za-z0-9_]+")[ \t]*/, "", text)) return text
			if (!sub(/^(not|any|all)\([ \t]*/, "", text)) return ""
			do text = after_condition(text)
			while (sub(/^,[ \t]*/, "", text) && text !~ /^\)/)
			return sub(/^\)[ \t]*/, "", text) ? text : ""
		}
		function without_conditions(text, done, start, rest) {
			text = " " text
			while (match(text, /[^A-Za-z0-9_]cfg!?\(/)) {
				start = RSTART
				rest = after_condition(substr(text, RSTART + RLENGTH))
				if (rest !~ /^\)/) break
				done = done substr(text, 1, start)
				text = rest
			}
			return done text
		}
		function without_names(text) {
			if (path ~ /\.rs$/) gsub(/"[A-Za-z_-]+"/, "\"\"", text)
			return " " text " "
		}
		BEGIN {
			path = ENVIRON["kani_code"]
			manifest = tolower(path) ~ /(^|\/)cargo\.toml$/
			words = manifest ? "cfg" : "cfg|cfg_attr|cfg_select|macro_rules|include|debug_assert|debug_assert_eq|debug_assert_ne"
		}
		NR == 1 && $0 == "#[cfg(kani)]" {
			if ((getline second) <= 0 || second != "mod proofs;") outside(1)
			wanted = path
			if (!sub(/\/(lib|main|mod)\.rs$/, "", wanted)) sub(/\.rs$/, "", wanted)
			wanted = wanted "/proofs.rs"
			while (wanted ~ /^crates\/[^\/]+\/src\// && (getline listed <ENVIRON["kani_listed"]) > 0)
				if (listed == wanted) next
			print " declares proofs without a proofs.rs in the right place"
			refused = 1
			exit
		}
		{ line = $0; sub(/^[ \t]+/, "", line) }
		path == "crates/judge/src/mutants.rs" && line == "const PROOFS_ONLY: &[u8] = b\"#![cfg(kani)]\";" { next }
		path == "Cargo.toml" && line == "unexpected_cfgs = { level = \"warn\", check-cfg = [\"cfg(kani)\"] }" { next }
		without_names($0) ~ /[^A-Za-z0-9_](kani|proofs)[^A-Za-z0-9_]/ { outside(NR) }
		form != "" { next }
		manifest && index($0, "\\") { form = "\\"; place = NR; next }
		{ line = without_names(without_conditions($0)) }
		match(line, "[^A-Za-z0-9_](" words ")[^A-Za-z0-9_]") { form = substr(line, RSTART + 1, RLENGTH - 2); place = NR }
		END { if (!refused && form != "") print ":" place ": " form " is not allowed here" }
	' "$kani_dir/$kani_path")
	[ -z "$kani_bad" ] || kani_fail "$kani_path$kani_bad"
}

kani_rules() {
	: >"$kani_run/listed"
	while IFS= read -r kani_path; do
		kani_check_proofs
	done <"$kani_run/proof-files"
	while IFS= read -r kani_path; do
		kani_check_code
	done <"$kani_run/code-files"
}

kani_read() {
	: >"$kani_run/read-files"
	find "$kani_run/$1" -type f -name '*.d' >"$kani_run/dep-files"
	while IFS= read -r kani_file; do
		kani_bad=$(kani_root=$kani_run kani_from=$kani_dir kani_built=$1 kani_reader=$2 awk '
			function left(path, part, count, kept, i) {
				count = split(path, part, "/")
				for (i = 1; i <= count; i++) {
					if (part[i] == ".." && kept && part[kept] != "" && part[kept] != "..") kept--
					else part[++kept] = part[i]
				}
				path = kept ? part[1] : ""
				for (i = 2; i <= kept; i++) path = path "/" part[i]
				return path
			}
			BEGIN { run = ENVIRON["kani_root"]; copy = ENVIRON["kani_from"] "/"; built = ENVIRON["kani_built"] }
			NR == FNR { head[$0]; next }
			/^# env-dep:CARGO_PKG_VERSION=/ { next }
			sub(/^# env-dep:/, "") {
				sub(/=.*$/, "")
				if (!reads++) variable = $0
				next
			}
			!sub(/:$/, "") { next }
			{ written = $0; gsub(/\\ /, " ") }
			index($0, copy) == 1 { $0 = substr($0, length(copy) + 1) }
			built == "build" && !/^\// && !/(^|\/)\.?\// { $0 = written = left($0) }
			!/(^|\/)proofs\/mod\.rs$/ && (run "/all/" $0) in head { ours = 1; print >>(run "/read-files"); next }
			/\/\.?\// { bad = written; exit }
			{ $0 = left($0) }
			index($0, run "/cargo/") != 1 && index($0, run "/" built "/") != 1 { bad = written; exit }
			END {
				if (bad != "") print ENVIRON["kani_reader"] " " bad ", which is not allowed"
				else if (ours && reads && built == "target") print "the code reads " variable " during a build"
			}
		' "$kani_run/files" "$kani_file")
		[ -z "$kani_bad" ] || kani_fail "$kani_bad"
	done <"$kani_run/dep-files"
	grep -q '^crates/.*\.rs$' "$kani_run/read-files" || kani_fail "cannot read what $2"
	sort -u "$kani_run/read-files" >"$kani_run/read-once"
	while IFS= read -r kani_path; do
		case $kani_path in
		crates/proofs.rs | crates/*/proofs.rs) ;;
		*) kani_check_code ;;
		esac
	done <"$kani_run/read-once"
}

kani_cargo() {
	kani_log=$kani_run/$1.log
	shift
	kani_status=0
	(
		cd "$kani_run/all" || exit 125
		RUSTUP_TOOLCHAIN=$kani_rust
		CARGO_TARGET_DIR=$kani_run/build
		CARGO_BUILD_BUILD_DIR=$kani_run/build
		export RUSTUP_TOOLCHAIN CARGO_TARGET_DIR CARGO_BUILD_BUILD_DIR
		exec cargo "$@"
	) </dev/null >"$kani_log" 2>&1 || kani_status=$?
}

kani_packages() {
	kani_ids=$kani_run/$1
	kani_cargo "$@"
	[ "$kani_status" -eq 0 ] || kani_fail 'could not read the packages'
	awk '
		/^\{/ {
			gsub(/\\./, "?")
			count = split($0, part, "\"")
			for (i = 1; i < count; i += 2) {
				depth += gsub(/[[{]/, "", part[i]) - gsub(/[]}]/, "", part[i])
				if (part[i + 2] !~ /^:/) continue
				if (depth == 1) section = part[i + 1]
				if (depth == 3 && section == "packages" && part[i + 1] == "id") print part[i + 3]
			}
		}
	' "$kani_log" >"$kani_ids"
	[ -s "$kani_ids" ] || kani_fail 'could not read the packages'
}

kani_shipped() {
	kani_marker=$(od -An -N 16 -t x1 /dev/urandom)
	kani_marker=$(printf '%s' "$kani_marker" | tr -d ' \n')
	cp "$kani_run/all/$1" "$kani_run/unmarked.rs"
	printf '\ncompile_error!("%s");\n' "$kani_marker" >>"$kani_run/all/$1"
	kani_cargo shipped check --locked --workspace --message-format json
	if [ "$kani_status" -eq 0 ] || ! grep -Fq "\"level\":\"error\",\"message\":\"$kani_marker\"" "$kani_log"; then
		kani_fail "$kani_short.patch changes $1, not the code"
	fi
	kani_log=
	cp "$kani_run/unmarked.rs" "$kani_run/all/$1"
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

kani_apply() {
	(cd "$kani_dir" && exec env GIT_CEILING_DIRECTORIES="$kani_run" git apply "$@" -- "$kani_patch") >"$kani_run/changes" 2>"$kani_run/apply.log" ||
		kani_fail "cannot plant tests/kani/$kani_package/$kani_short.patch"
}

kani_paths() {
	kani_file=$1
	shift
	kani_apply --numstat "$@"
	cut -f 3- "$kani_run/changes" >"$kani_run/unsorted"
	sort "$kani_run/unsorted" >"$kani_run/$kani_file"
}

kani_call() {
	rm -rf "$kani_run/target"
	mkdir "$kani_run/target"
	kani_status=0
	(
		cd "$kani_dir" || exit 125
		unset LD_LIBRARY_PATH
		PATH=$kani_home/bin:$PATH
		RUSTUP_TOOLCHAIN=$kani_channel
		CARGO_TARGET_DIR=$kani_run/target
		export PATH RUSTUP_TOOLCHAIN CARGO_TARGET_DIR
		exec sh "$kani_run/all/scripts/proof-limit.sh" "$kani_home/bin/cargo-kani" kani --output-format terse "$@"
	) </dev/null >"$kani_log" 2>&1 || kani_status=$?
	kani_last=$(awk '/^Complete - / { last = $0 } END { print last }' "$kani_log")
}

awk '{ sub(/^[^\t]*\t/, "") } /(^|\/)proofs\.rs$/' "$kani_run/tree" >"$kani_run/proof-files"
awk '
	{ sub(/^[^\t]*\t/, "") }
	/(^|\/)proofs\.rs$/ { next }
	/^crates\/[^\/]*\/src\/.*\.rs$/ || tolower($0) ~ /(^|\/)cargo\.toml$/
' "$kani_run/tree" >"$kani_run/code-files"
kani_dir=$kani_run/all
kani_ready
kani_rules
kani_cargo fetch fetch --locked
[ "$kani_status" -eq 0 ] || kani_fail 'could not fetch dependencies'
CARGO_NET_OFFLINE=true
export CARGO_NET_OFFLINE

kani_packages our-packages metadata --locked --no-deps --format-version 1
if grep -Eq '"kind":\["(custom-build|proc-macro)"\]' "$kani_log"; then
	kani_log=
	kani_fail 'a package of ours runs code during the build'
fi
kani_packages all-packages metadata --locked --format-version 1
kani_log=
kani_other=$(awk '
	NR == FNR { ours[$0]; next }
	!($0 in ours) && index($0, "registry+https://github.com/rust-lang/crates.io-index#") != 1 { print; exit }
' "$kani_run/our-packages" "$kani_run/all-packages")
[ -z "$kani_other" ] || kani_fail "$kani_other is neither ours nor from crates.io"

kani_cargo check check --locked --workspace --message-format json
[ "$kani_status" -eq 0 ] || kani_fail 'could not build the shipped code'

kani_log=
kani_read build 'the normal build read'
awk '
	{ sub(/^[^\t]*\t/, "") }
	/\.rs$/ && !/(^|\/)proofs\.rs$/ && !/^crates\/[^\/]*\/src\//
' "$kani_run/tree" >"$kani_run/other-files"
while IFS= read -r kani_path; do
	kani_bad=$(awk '/^[ \t\r\f\v]*(mod proofs;|#\[kani::)/ { print NR; exit }' "$kani_dir/$kani_path")
	[ -z "$kani_bad" ] || kani_fail "$kani_path:$kani_bad uses kani outside a proofs module"
done <"$kani_run/other-files"
awk -F / '$1 == "crates" && $3 == "src" && NF > 3 && !seen[$2]++ { print $2 }' "$kani_run/proof-files" >"$kani_run/proof-packages"
set --
while IFS= read -r kani_package; do
	set -- "$@" --package "$kani_package"
done <"$kani_run/proof-packages"
[ "$#" -gt 0 ] || kani_fail 'no proofs'
kani_log=$kani_run/all.log
cp "$kani_run/listed" "$kani_run/wanted"
kani_call "$@"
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
kani_read target 'Kani compiled'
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
		kani_apply --summary
		! grep -Eq '^ (rename|copy) ' "$kani_run/changes" || kani_fail "$kani_short.patch renames or copies a file"
		kani_path=$(awk '{ sub(/^ (rewrite|create|delete|mode change [0-7]+ => [0-7]+) (mode [0-7]+ )?/, ""); print; exit }' "$kani_run/changes")
		[ -z "$kani_path" ] || kani_fail "$kani_short.patch changes $kani_path, not the code"
		kani_paths old-paths -R
		kani_paths new-paths
		cmp -s "$kani_run/old-paths" "$kani_run/new-paths" || kani_fail "$kani_short.patch renames or copies a file"
		while IFS= read -r kani_path; do
			case $kani_path in
			"crates/$kani_package/src/"*.rs) ;;
			*) kani_fail "$kani_short.patch changes $kani_path, not the code" ;;
			esac
			grep -Fxq -- "$kani_run/all/$kani_path" "$kani_run/files" || kani_fail "$kani_short.patch changes $kani_path, not the code"
			kani_shipped "$kani_path"
		done <"$kani_run/new-paths"
		kani_apply
	done
	kani_rules
	kani_log=$kani_run/$kani_short.log
	kani_call -p "$kani_package" --harness "$kani_name" --exact
	if [ "$kani_status" -ne 1 ] ||
		! grep -qx "Verification failed for - $kani_name" "$kani_log" ||
		[ "$kani_last" != 'Complete - 0 successfully verified harnesses, 1 failures, 1 total.' ] ||
		! grep -q '^Failed Checks: "\{0,1\}proof: ' "$kani_log"; then
		kani_fail "$kani_short did not catch its planted bug"
	fi
	kani_log=
	kani_read target 'Kani compiled'
done <"$kani_run/proofs"

cat "$kani_run/rules"
printf 'pass kani: %s proofs, %s planted bugs caught\n' "$kani_count" "$kani_count"
cd /
rm -rf "$kani_run"
