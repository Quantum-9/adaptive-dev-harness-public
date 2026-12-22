set -eu
LC_ALL=C
export LC_ALL

repo=$(CDPATH='' cd "$(dirname "$0")/../.." && pwd -P)
script=$repo/scripts/mutants.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM
tab=$(printf '\t')
esc=$(printf '\033')
passed=0
failed=0
skipped=0
variant=
baseline=Success
script_env=
user_config=

env >"$work/inherited-env"
while IFS='=' read -r name _; do
	case $name in
	*[!A-Za-z0-9_]*) ;;
	[Gg][Ii][Tt]_*) unset "$name" ;;
	esac
done <"$work/inherited-env"
unset RUSTUP_TOOLCHAIN
GIT_CONFIG_GLOBAL=$work/gitconfig
GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM
printf '[user]\n\tname = Mutants Tester\n\temail = tester@example.invalid\n[core]\n\tautocrlf = false\n[init]\n\tdefaultBranch = main\n[commit]\n\tgpgsign = false\n' >"$GIT_CONFIG_GLOBAL"

linux_pin=
windows_pin=
if [ -f "$repo/.config/pins.txt" ]; then
	while IFS=' ' read -r pin_tool pin_version pin_triple _ _ || [ -n "$pin_tool" ]; do
		if [ "$pin_tool" = cargo-mutants ]; then
			case $pin_triple in
			x86_64-unknown-linux-gnu) linux_pin=$pin_version ;;
			x86_64-pc-windows-msvc) windows_pin=$pin_version ;;
			esac
		fi
	done <"$repo/.config/pins.txt"
fi
tool_version=${linux_pin:-${windows_pin:-27.1.0}}

m_true='src/lib.rs:6:5: replace is_big -> bool with true'
m_false='src/lib.rs:6:5: replace is_big -> bool with false'
m_gt='src/lib.rs:6:7: replace > with >= in is_big'
m_gt_moved='src/lib.rs:40:11: replace > with >= in is_big'
m_gt_twin='src/lib.rs:9:7: replace > with >= in is_big'
k_gt='src/lib.rs: replace > with >= in is_big'
m_parse='src/parse.rs:12:9: replace Parser::parse -> Option<u8> with None'
k_parse='src/parse.rs: replace Parser::parse -> Option<u8> with None'
m_hang='src/lib.rs:2:7: replace * with + in double'
m_unviable='src/lib.rs:2:5: replace double -> u32 with Default::default()'
m_unviable_two='src/nested.rs:2:5: replace nested -> u8 with Default::default()'

complain() {
	printf '%s%s\n' "${variant:+$variant: }" "$1"
	exit 1
}

write_fakes() {
	cat >"$fx/fakes/cargo" <<'FAKE'
#!/bin/sh
set -eu
printf 'ran\n' >>"$FX/cargo-runs"
: >"$FX/cargo-args"
for arg in "$@"; do
	printf '%s\n' "$arg" >>"$FX/cargo-args"
done
diff_file=
out=
prev=
for arg in "$@"; do
	case $prev in
	--in-diff) diff_file=$arg ;;
	--output) out=$arg ;;
	esac
	prev=$arg
done
if [ -n "$diff_file" ] && [ -f "$diff_file" ]; then
	cp "$diff_file" "$FX/seen.diff"
fi
if [ -n "$out" ] && [ -d "$out" ]; then
	(CDPATH='' cd "$out" && pwd -P) >"$FX/run-abs"
	ls -A "$out" >"$FX/run-start"
	if [ -d "$FX/scenario" ]; then
		mkdir -p "$out/mutants.out"
		cp -R "$FX/scenario/." "$out/mutants.out/"
	fi
	if [ -d "$FX/rotated" ]; then
		mkdir -p "$out/mutants.out.old"
		cp -R "$FX/rotated/." "$out/mutants.out.old/"
	fi
fi
if [ -f "$FX/cargo-stdout" ] || [ -f "$FX/cargo-stderr" ]; then
	if [ -f "$FX/cargo-stdout" ]; then
		cat "$FX/cargo-stdout"
	fi
	if [ -f "$FX/cargo-stderr" ]; then
		cat "$FX/cargo-stderr" >&2
	fi
else
	printf 'Found 99 mutants to test\n99 mutants tested in 1s: 0 missed, 99 caught\n'
	printf 'fixture stderr line\n' >&2
	n=1
	while [ "$n" -le 45 ]; do
		printf 'fixture log line %s\n' "$n"
		n=$((n + 1))
	done
fi
IFS= read -r code <"$FX/exit"
if [ "$code" = signal ]; then
	kill -s TERM "$$"
	exit 99
fi
exit "$code"
FAKE
	cat >"$fx/fakes/external-diff" <<'FAKE'
#!/bin/sh
printf 'EXTERNAL DIFF USED\n'
FAKE
	cat >"$fx/fakes/textconv" <<'FAKE'
#!/bin/sh
printf 'TEXTCONV USED\n'
FAKE
	chmod +x "$fx/fakes/cargo" "$fx/fakes/external-diff" "$fx/fakes/textconv"
}

fixture() {
	fx=$work/$case_name
	mkdir -p "$fx/fakes" "$fx/repo/src" "$fx/repo/.config"
	write_fakes
	git -C "$fx/repo" init -q
	git -C "$fx/repo" config diff.external "$fx/fakes/external-diff"
	git -C "$fx/repo" config diff.fixture.textconv "$fx/fakes/textconv"
	git -C "$fx/repo" config color.ui always
	printf '*.rs diff=fixture\n' >"$fx/repo/.gitattributes"
	printf '/target\n/mutants.out\n' >"$fx/repo/.gitignore"
	printf '[package]\nname = "fixture"\nversion = "0.1.0"\nedition = "2021"\n' >"$fx/repo/Cargo.toml"
	printf 'pub fn double(x: u32) -> u32 {\n    x * 2\n}\n' >"$fx/repo/src/lib.rs"
	printf 'notes\n' >"$fx/repo/notes.txt"
	git -C "$fx/repo" add -A
	git -C "$fx/repo" commit -q -m base
	git -C "$fx/repo" branch base
	git -C "$fx/repo" checkout -q -b pr
	if [ "$1" = rust ]; then
		printf '\npub fn is_big(x: u32) -> bool {\n    x > 10\n}\n' >>"$fx/repo/src/lib.rs"
		printf 'pub fn nested() -> u8 {\n    1\n}\n' >"$fx/repo/src/nested.rs"
	fi
	printf 'more notes\n' >>"$fx/repo/notes.txt"
	printf 'not rust\n' >"$fx/repo/src/readme.rs.txt"
	printf '[package]\nname = "fixture"\nversion = "0.1.1"\nedition = "2021"\n' >"$fx/repo/Cargo.toml"
	git -C "$fx/repo" add -A
	git -C "$fx/repo" commit -q -m pr
	git -C "$fx/repo" checkout -q base
	printf 'pub fn base_only() -> u8 {\n    2\n}\n' >"$fx/repo/src/base_only.rs"
	git -C "$fx/repo" add -A
	git -C "$fx/repo" commit -q -m 'base moves on'
	git -C "$fx/repo" checkout -q pr
}

plan() {
	rm -f "$fx/cargo-stdout" "$fx/cargo-stderr"
	: >"$fx/plan"
	while [ "$#" -gt 0 ]; do
		printf '%s\t%s\n' "$1" "$2" >>"$fx/plan"
		shift 2
	done
	make_scenario
}

phases_for() {
	phase_status='"Success"'
	case $1 in
	caught) phase_status='{"Failure":100}' ;;
	timeout) phase_status='"Timeout"' ;;
	esac
	case $2 in
	success) phase_status='"Success"' ;;
	[0-9]*) phase_status="{\"Failure\":$2}" ;;
	esac
	phase_test=$(printf '{"phase":"Test","duration":2.5,"process_status":%s,"argv":["cargo"]}' "$phase_status")
	phase_list=$phase_build_ok,$phase_test
	if [ "$1" = unviable ]; then
		phase_list=$phase_build_failed
	fi
	case $2 in
	build) phase_list=$phase_build_ok ;;
	buildfail) phase_list=$phase_build_failed ;;
	empty) phase_list= ;;
	esac
	phase_field=$(printf ',\n      "phase_results": [%s]' "$phase_list")
	if [ "$2" = none ]; then
		phase_field=
	fi
}

make_scenario() {
	sc=$fx/scenario
	phase_build_ok='{"phase":"Build","duration":1.5,"process_status":"Success","argv":["cargo"]}'
	phase_build_failed='{"phase":"Build","duration":1.5,"process_status":{"Failure":101},"argv":["cargo"]}'
	rm -rf "$sc"
	mkdir -p "$sc"
	for list in caught missed timeout unviable; do
		: >"$sc/$list.txt"
	done
	n_total=0
	n_caught=0
	n_missed=0
	n_timeout=0
	n_unviable=0
	inventory_sep=
	printf '[' >"$sc/mutants.json"
	: >"$fx/outcome-items"
	while IFS="$tab" read -r kind mutant; do
		mode=
		case $kind in
		*:*) mode=${kind#*:} ;;
		esac
		kind=${kind%%:*}
		n_total=$((n_total + 1))
		printf '%s\n  {\n    "name": "%s",\n    "package": "fixture",\n    "file": "%s",\n    "replacement": "fixture",\n    "genre": "FnValue"\n  }' \
			"$inventory_sep" "$mutant" "${mutant%%:*}" >>"$sc/mutants.json"
		inventory_sep=,
		case $kind in
		caught)
			summary=CaughtMutant
			n_caught=$((n_caught + 1))
			;;
		missed)
			summary=MissedMutant
			n_missed=$((n_missed + 1))
			;;
		timeout)
			summary=Timeout
			n_timeout=$((n_timeout + 1))
			;;
		unviable)
			summary=Unviable
			n_unviable=$((n_unviable + 1))
			;;
		absent) continue ;;
		*) complain "unknown plan kind $kind" ;;
		esac
		printf '%s\n' "$mutant" >>"$sc/$kind.txt"
		phases_for "$kind" "$mode"
		printf ',\n    {\n      "scenario": {\n        "Mutant": {\n          "name": "%s",\n          "package": "fixture",\n          "file": "%s",\n          "replacement": "fixture",\n          "genre": "FnValue"\n        }\n      },\n      "summary": "%s",\n      "log_path": "log/mutant_%s.log",\n      "diff_path": "diff/mutant_%s.diff"%s\n    }' \
			"$mutant" "${mutant%%:*}" "$summary" "$n_total" "$n_total" "$phase_field" >>"$fx/outcome-items"
	done <"$fx/plan"
	if [ "$n_total" -eq 0 ]; then
		printf '[]\n' >"$sc/mutants.json"
	else
		printf '\n]\n' >>"$sc/mutants.json"
	fi
	if [ "$baseline" = Success ]; then
		phases_for missed ''
	else
		phases_for caught ''
	fi
	{
		printf '{\n  "outcomes": [\n    {\n      "scenario": "Baseline",\n      "summary": "%s",\n      "log_path": "log/baseline.log",\n      "diff_path": null%s\n    }' "$baseline" "$phase_field"
		cat "$fx/outcome-items"
		printf '\n  ],\n  "total_mutants": %s,\n  "missed": %s,\n  "caught": %s,\n  "timeout": %s,\n  "unviable": %s,\n  "success": 0,\n' \
			"$n_total" "$n_missed" "$n_caught" "$n_timeout" "$n_unviable"
		printf '  "start_time": "2026-12-14T10:00:00.0000000Z",\n  "end_time": "2026-12-14T10:00:05.0000000Z",\n  "cargo_mutants_version": "%s"\n}\n' \
			"$tool_version"
	} >"$sc/outcomes.json"
}

rewrite() {
	sed "$2" "$1" >"$1.new"
	mv "$1.new" "$1"
}

triage() {
	: >"$fx/repo/.config/mutants-triage.txt"
	for triage_line in "$@"; do
		printf '%s\n' "$triage_line" >>"$fx/repo/.config/mutants-triage.txt"
	done
}

run_script() {
	printf '%s\n' "$1" >"$fx/exit"
	shift
	rm -f "$fx/cargo-runs" "$fx/cargo-args" "$fx/seen.diff" "$fx/run-abs" "$fx/run-start"
	status=0
	(
		cd "$fx/repo" || exit 93
		PATH=$fx/fakes:$PATH
		FX=$fx
		export PATH FX
		if [ -n "$user_config" ]; then
			HOME=$fx/home
			XDG_CONFIG_HOME=$fx/home/.config
			GIT_CONFIG_GLOBAL=$user_config
			export HOME XDG_CONFIG_HOME GIT_CONFIG_GLOBAL
		fi
		if [ -n "$script_env" ]; then
			export "${script_env?}"
		fi
		resolved=$(command -v cargo) || exit 93
		[ "$resolved" = "$fx/fakes/cargo" ] || exit 93
		exec sh "$script" "$@" </dev/null
	) >"$fx/stdout" 2>"$fx/stderr" || status=$?
	[ "$status" -ne 93 ] || complain 'fake cargo was not first on PATH'
	cat "$fx/stdout" "$fx/stderr" >"$fx/all"
	err1=
	IFS= read -r err1 <"$fx/stderr" || :
}

grep_check() {
	found=yes
	grep_status=0
	grep -q "$@" || grep_status=$?
	case $grep_status in
	0) ;;
	1) found=no ;;
	*) complain "grep failed with status $grep_status" ;;
	esac
}

want_status() {
	[ "$status" -eq "$1" ] || complain "exit status $status, expected $1 (stderr: ${err1:-empty})"
}

want_lines() {
	want_file=$1
	shift
	printf '%s\n' "$@" >"$fx/want"
	if ! cmp -s "$fx/want" "$want_file"; then
		got=
		IFS= read -r got <"$want_file" || :
		complain "${want_file##*/} differs, first line '$got', expected '$1'"
	fi
}

want_empty() {
	if [ -s "$1" ]; then
		got=
		IFS= read -r got <"$1" || :
		complain "${1##*/} should be empty, starts '$got'"
	fi
}

want_line() {
	grep_check -F -x -e "$2" -- "$1"
	[ "$found" = yes ] || complain "${1##*/} lacks line '$2'"
}

want_no_line() {
	grep_check -F -x -e "$2" -- "$1"
	[ "$found" = no ] || complain "${1##*/} has line '$2'"
}

want_text() {
	grep_check -F -e "$2" -- "$1"
	[ "$found" = yes ] || complain "${1##*/} lacks '$2'"
}

want_no_text() {
	grep_check -F -e "$2" -- "$1"
	[ "$found" = no ] || complain "${1##*/} has '$2'"
}

want_cargo_runs() {
	runs=0
	if [ -f "$fx/cargo-runs" ]; then
		while IFS= read -r _; do
			runs=$((runs + 1))
		done <"$fx/cargo-runs"
	fi
	[ "$runs" -eq "$1" ] || complain "fake cargo ran $runs times, expected $1"
}

expect_pass() {
	want_status 0
	want_lines "$fx/stdout" "pass mutants: $1 caught, $2 timeouts, $3 unviable, $4 triaged"
	want_empty "$fx/stderr"
	want_cargo_runs 1
}

expect_untriaged() {
	untriaged_count=$1
	shift
	want_status 1
	: >"$fx/want-untriaged"
	for key in "$@"; do
		printf 'mutants: untriaged: %s\n' "$key" >>"$fx/want-untriaged"
	done
	if ! cmp -s "$fx/want-untriaged" "$fx/stdout"; then
		got=
		IFS= read -r got <"$fx/stdout" || :
		complain "stdout differs from the untriaged lines, starts '$got'"
	fi
	want_lines "$fx/stderr" "FAIL mutants: $untriaged_count untriaged survivors"
	want_cargo_runs 1
}

expect_reject() {
	want_status 1
	want_no_text "$fx/all" 'pass mutants'
	[ -s "$fx/stderr" ] || complain 'rejection printed nothing on stderr'
}

expect_unproven() {
	unproven_count=$1
	shift
	want_status 1
	: >"$fx/want-unproven"
	for key in "$@"; do
		printf 'mutants: caught without a failed test: %s\n' "$key" >>"$fx/want-unproven"
	done
	if ! cmp -s "$fx/want-unproven" "$fx/stdout"; then
		got=
		IFS= read -r got <"$fx/stdout" || :
		complain "stdout differs from the unproven lines, starts '$got'"
	fi
	[ "$err1" = "FAIL mutants: $unproven_count mutants caught without a failed test" ] || complain "stderr starts '$err1'"
	want_no_text "$fx/all" 'pass mutants'
	want_no_text "$fx/all" 'untriaged'
	want_line "$fx/stderr" 'fixture log line 45'
	want_line "$fx/stderr" 'fixture log line 6'
	want_no_line "$fx/stderr" 'fixture log line 5'
	want_cargo_runs 1
}

expect_tool_failure() {
	expect_reject
	want_no_text "$fx/all" 'mutants: untriaged:'
	want_line "$fx/all" 'fixture log line 45'
	want_line "$fx/all" 'fixture log line 6'
	want_no_line "$fx/all" 'fixture log line 5'
	want_cargo_runs 1
}

check_invocation() {
	[ -s "$fx/cargo-args" ] || complain 'fake cargo recorded no arguments'
	arg_index=0
	run_dir=
	while IFS= read -r arg; do
		arg_index=$((arg_index + 1))
		[ "$arg_index" -ne 8 ] || run_dir=$arg
	done <"$fx/cargo-args"
	[ -n "$run_dir" ] || complain 'cargo mutants got fewer than 8 arguments'
	want_lines "$fx/cargo-args" mutants --in-diff "$run_dir/pr.diff" --test-tool nextest --no-shuffle --output "$run_dir" --cargo-arg=--locked
	[ -s "$fx/run-abs" ] || complain "run directory '$run_dir' did not exist when cargo ran"
	IFS= read -r run_abs <"$fx/run-abs"
	mutants_root=$(CDPATH='' cd "$fx/repo/target/mutants" && pwd -P) || complain 'target/mutants is missing'
	case $run_abs in
	"$mutants_root"/?*) ;;
	*) complain "run directory $run_abs is not under $mutants_root" ;;
	esac
	saw_diff=no
	while IFS= read -r entry; do
		case $entry in
		pr.diff) saw_diff=yes ;;
		mutants.log) ;;
		*) complain "run directory already held '$entry' when cargo ran" ;;
		esac
	done <"$fx/run-start"
	[ "$saw_diff" = yes ] || complain 'run directory lacked pr.diff when cargo ran'
}

case_fixture_version_is_the_cargo_mutants_pin() {
	[ -n "$linux_pin" ] || complain 'no cargo-mutants pin for x86_64-unknown-linux-gnu in .config/pins.txt'
	[ -n "$windows_pin" ] || complain 'no cargo-mutants pin for x86_64-pc-windows-msvc in .config/pins.txt'
	[ "$linux_pin" = 27.1.0 ] || complain "linux pin is $linux_pin; recheck the 27.1.0 JSON contract first"
	[ "$windows_pin" = 27.1.0 ] || complain "windows pin is $windows_pin; recheck the 27.1.0 JSON contract first"
}

case_no_rust_changes_skip_cargo_mutants() {
	fixture other
	plan caught "$m_true"
	run_script 0 base
	want_status 0
	want_lines "$fx/stdout" 'pass mutants: no Rust changes'
	want_empty "$fx/stderr"
	want_cargo_runs 0
	set -- "$fx/repo/target/mutants"/*/pr.diff
	if [ "$#" -ne 1 ] || [ ! -f "$1" ]; then
		complain 'expected one run directory holding pr.diff'
	fi
	want_empty "$1"
}

spec_diff() {
	diff_base=$1
	diff_output=$2
	shift 2
	if [ "$#" -eq 0 ]; then set -- '*.rs'; fi
	git -C "$fx/repo" -c core.attributesFile=/dev/null -c core.quotePath=false -c diff.suppressBlankEmpty=false \
		diff-tree -r -p -U3 --no-renames --ignore-submodules=none --no-ext-diff --no-textconv --text --no-color \
		--full-index --inter-hunk-context=0 --diff-algorithm=myers --indent-heuristic "$diff_base" HEAD -- "$@" >"$diff_output"
}

case_diff_holds_only_rust_files() {
	fixture rust
	merge_base=$(git -C "$fx/repo" merge-base base HEAD)
	spec_diff "$merge_base" "$fx/expected.diff"
	want_text "$fx/expected.diff" '+pub fn is_big(x: u32) -> bool {'
	want_text "$fx/expected.diff" 'src/nested.rs'
	want_no_text "$fx/expected.diff" 'notes'
	want_no_text "$fx/expected.diff" 'readme.rs.txt'
	want_no_text "$fx/expected.diff" 'Cargo.toml'
	want_no_text "$fx/expected.diff" 'base_only'
	plan caught "$m_true"
	run_script 0 base
	expect_pass 1 0 0 0
	check_invocation
	[ -f "$fx/seen.diff" ] || complain 'cargo did not receive a readable diff file'
	want_no_text "$fx/seen.diff" 'EXTERNAL DIFF USED'
	want_no_text "$fx/seen.diff" 'TEXTCONV USED'
	want_no_text "$fx/seen.diff" "$esc"
	cmp -s "$fx/expected.diff" "$fx/seen.diff" || complain 'pr.diff differs from the merge-base Rust diff'
}

case_diff_leaves_out_kani_proof_files() {
	fixture other
	guard='#![cfg(kani)]'
	printf '%s\n' "$guard" 'pub fn before() {}' >"$fx/repo/src/changed_kani.rs"
	printf '%s\r\n' "$guard" 'pub fn before() {}' >"$fx/repo/src/changed_crlf.rs"
	printf 'pub fn converted() {}\n' >"$fx/repo/src/converted.rs"
	printf '%s\n' "$guard" 'pub fn before() {}' >"$fx/repo/src/proof_to_link.rs"
	printf '%s' "$guard" >"$fx/link-target"
	link_blob=$(git -C "$fx/repo" hash-object -w "$fx/link-target")
	git -C "$fx/repo" add -- src
	git -C "$fx/repo" update-index --add --cacheinfo "120000,$link_blob,src/link_to_proof.rs"
	git -C "$fx/repo" commit -qm 'add gated fixture base'
	git -C "$fx/repo" branch proof-base

	printf '%s\n' "$guard" 'pub fn after() {}' >"$fx/repo/src/changed_kani.rs"
	printf '%s\r\n' "$guard" 'pub fn after() {}' >"$fx/repo/src/changed_crlf.rs"
	printf '%s\n' "$guard" 'pub fn added() {}' >"$fx/repo/src/new_kani.rs"
	printf '%s\r\n' "$guard" 'pub fn added() {}' >"$fx/repo/src/new_crlf.rs"
	printf '%s\n' "$guard" 'pub fn converted() {}' >"$fx/repo/src/converted.rs"
	printf '%s\n' "$guard" 'pub fn after() {}' >"$fx/repo/src/link_to_proof.rs"
	printf '%s\n' '//! Fixture docs' "$guard" 'pub fn second() {}' >"$fx/repo/src/second_line.rs"
	printf '\n%s\n' "$guard" 'pub fn blank() {}' >"$fx/repo/src/after_blank.rs"
	printf '%s\n' "$guard // other text" 'pub fn suffix() {}' >"$fx/repo/src/suffix.rs"
	printf '%s\n' '#![cfg(not(kani))]' 'pub fn shipped() {}' >"$fx/repo/src/other_condition.rs"
	printf '\npub fn additional() {}\n' >>"$fx/repo/src/lib.rs"
	git -C "$fx/repo" add -- src
	git -C "$fx/repo" update-index --add --cacheinfo "120000,$link_blob,src/proof_to_link.rs"
	git -C "$fx/repo" commit -qm 'change production and gated fixtures'

	printf '%s\n' 'pub fn worktree_only() {}' >"$fx/repo/src/new_kani.rs"
	printf '%s\n' "$guard" 'pub fn worktree_only() {}' >"$fx/repo/src/lib.rs"
	spec_diff proof-base "$fx/expected.diff" \
		src/after_blank.rs src/converted.rs src/lib.rs src/link_to_proof.rs src/other_condition.rs \
		src/proof_to_link.rs src/second_line.rs src/suffix.rs
	plan caught "$m_true"
	variant=mixed
	run_script 0 proof-base
	expect_pass 1 0 0 0
	check_invocation
	cmp -s "$fx/expected.diff" "$fx/seen.diff" || complain 'pr.diff did not preserve exactly the Rust changes outside Kani-only files'
	first_run_dir=$run_dir

	git -C "$fx/repo" branch proof-only-base
	printf '%s\r\n' "$guard" 'pub fn proof_only() {}' >"$fx/repo/src/new_crlf.rs"
	git -C "$fx/repo" add -- src/new_crlf.rs
	git -C "$fx/repo" commit -qm 'change only a gated fixture'
	variant=proof-only
	run_script 0 proof-only-base
	want_status 0
	want_lines "$fx/stdout" 'pass mutants: no Rust changes'
	want_empty "$fx/stderr"
	want_cargo_runs 0
	set -- "$fx/repo/target/mutants"/*/pr.diff
	[ "$#" -eq 2 ] || complain 'expected one diff per run'
	for recorded_diff; do
		case $recorded_diff in
		*/"${first_run_dir##*/}"/pr.diff) ;;
		*) want_empty "$recorded_diff" ;;
		esac
	done

	git -C "$fx/repo" branch conversion-only-base
	{
		printf '%s\n' "$guard"
		git -C "$fx/repo" show HEAD:src/lib.rs
	} >"$fx/repo/src/lib.rs"
	git -C "$fx/repo" add -- src/lib.rs
	git -C "$fx/repo" commit -qm 'gate only the shipped file'
	spec_diff conversion-only-base "$fx/expected.diff" src/lib.rs
	variant=conversion-only
	run_script 0 conversion-only-base
	expect_pass 1 0 0 0
	check_invocation
	cmp -s "$fx/expected.diff" "$fx/seen.diff" || complain 'pr.diff did not preserve the newly gated shipped file'
}

settings_fixture() {
	fixture rust
	cat >"$fx/repo/src/hunks.rs" <<'RUST'
pub fn near_start() -> u8 {
    10
}

pub fn keep_first() -> u8 {
    20
}

pub fn keep_second() -> u8 {
    30
}

pub fn near_end() -> u8 {
    40
}
RUST
	cat >"$fx/repo/src/é.rs" <<'RUST'
pub fn accented() -> u8 {
    1
}
RUST
	cat >"$fx/repo/src/old_name.rs" <<'RUST'
pub fn moved() -> u8 {
    let first = 1;
    let second = 2;
    let third = 3;
    first + second + third
}
RUST
	cat >"$fx/repo/src/repeat.rs" <<'RUST'
pub fn first() -> u8 {
    let mut total = 0;
    total += 1;
    total
}

pub fn second() -> u8 {
    let mut total = 0;
    total += 2;
    total
}
RUST
	git -C "$fx/repo" add -A
	git -C "$fx/repo" commit -q -m rich
	git -C "$fx/repo" branch rich
	sed -e 's/    10/    11/' -e 's/    40/    41/' "$fx/repo/src/hunks.rs" >"$fx/hunks.rs"
	cp "$fx/hunks.rs" "$fx/repo/src/hunks.rs"
	printf 'pub fn accented() -> u8 {\n    2\n}\n' >"$fx/repo/src/é.rs"
	sed 's/third = 3/third = 4/' "$fx/repo/src/old_name.rs" >"$fx/repo/src/new_name.rs"
	rm "$fx/repo/src/old_name.rs"
	cat >"$fx/repo/src/repeat.rs" <<'RUST'
pub fn second() -> u8 {
    let mut total = 0;
    total += 2;
    total
}

pub fn first() -> u8 {
    let mut total = 0;
    total += 1;
    total
}
RUST
	git -C "$fx/repo" add -A
	git -C "$fx/repo" commit -q -m change
	git init -q "$fx/other"
	git -C "$fx/other" commit -q --allow-empty -m other
	git -C "$fx/other" branch rich
	mkdir -p "$fx/home"
}

plain_diff() {
	(
		if [ -n "$user_config" ]; then
			GIT_CONFIG_GLOBAL=$user_config
			export GIT_CONFIG_GLOBAL
		fi
		if [ -n "$script_env" ]; then
			export "${script_env?}"
		fi
		git -C "$fx/repo" diff --no-ext-diff --no-textconv --text --no-color rich HEAD -- '*.rs' >"$1"
	) || complain 'the plain git diff failed'
}

want_setting_matters() {
	plain_diff "$fx/changed.diff"
	if cmp -s "$fx/unset.diff" "$fx/changed.diff"; then
		complain 'the setting does not change a plain git diff'
	fi
}

want_same_mutation_diff() {
	run_script 0 rich
	expect_pass 1 0 0 0
	cmp -s "$fx/first.diff" "$fx/seen.diff" || complain 'cargo got another diff than without the setting'
}

case_git_settings_do_not_change_the_mutation_diff() {
	settings_fixture
	plan caught "$m_true"
	variant='no setting'
	run_script 0 rich
	expect_pass 1 0 0 0
	cp "$fx/seen.diff" "$fx/first.diff"
	spec_diff rich "$fx/expected.diff"
	cmp -s "$fx/expected.diff" "$fx/first.diff" || complain 'pr.diff differs from the diff-tree command of the spec'
	want_line "$fx/first.diff" ' '
	want_line "$fx/first.diff" 'diff --git a/src/é.rs b/src/é.rs'
	want_line "$fx/first.diff" '--- a/src/old_name.rs'
	want_line "$fx/first.diff" '+++ b/src/new_name.rs'
	hunks=$(grep -c -E '^@@ -(1,5 \+1,5|11,5 \+11,5) @@' "$fx/first.diff") || complain 'the two hunks of hunks.rs are missing'
	[ "$hunks" -eq 2 ] || complain "found $hunks of the two hunks of hunks.rs"
	plain_diff "$fx/unset.diff"
	for setting in 'diff.srcPrefix zz/' 'diff.dstPrefix yy/' 'diff.noprefix true' 'diff.context 0' \
		'diff.renames false' 'diff.algorithm patience' 'diff.suppressBlankEmpty true' \
		'core.quotePath false' 'core.quotePath true'; do
		variant="repository $setting"
		git -C "$fx/repo" config "${setting% *}" "${setting#* }"
		[ "$setting" = 'core.quotePath true' ] || want_setting_matters
		want_same_mutation_diff
		git -C "$fx/repo" config --unset "${setting% *}"
		variant="user $setting"
		user_config=$fx/home/.gitconfig
		: >"$user_config"
		git config --file "$user_config" "${setting% *}" "${setting#* }"
		[ "$setting" = 'core.quotePath true' ] || want_setting_matters
		want_same_mutation_diff
		user_config=
	done
	for setting in GIT_DIFF_OPTS=--unified=0 GIT_LITERAL_PATHSPECS=1 GIT_GLOB_PATHSPECS=1 \
		GIT_NOGLOB_PATHSPECS=1 "GIT_DIR=$fx/other/.git"; do
		variant=${setting%%=*}
		script_env=$setting
		want_setting_matters
		want_same_mutation_diff
		script_env=
	done
	variant='replaced file'
	original=$(git -C "$fx/repo" rev-parse HEAD:src/hunks.rs)
	replacement=$(printf 'pub fn replaced() -> u8 {\n    9\n}\n' | git -C "$fx/repo" hash-object -w --stdin)
	git -C "$fx/repo" replace "$original" "$replacement"
	want_setting_matters
	want_same_mutation_diff
}

case_untriaged_survivor_fails_naming_it() {
	fixture rust
	plan caught "$m_true" missed "$m_parse" caught "$m_false" missed "$m_gt"
	variant='no triage file'
	run_script 2 base
	expect_untriaged 2 "$k_parse" "$k_gt"
	check_invocation
	want_line "$run_abs/mutants.log" 'fixture log line 1'
	want_line "$run_abs/mutants.log" 'fixture log line 45'
	want_line "$run_abs/mutants.log" 'fixture stderr line'
	variant='empty triage file'
	triage
	run_script 2 base
	expect_untriaged 2 "$k_parse" "$k_gt"
	variant='one of two triaged'
	triage "$k_parse${tab}equivalent: the parsed value is never read"
	run_script 2 base
	expect_untriaged 1 "$k_gt"
}

case_triaged_survivor_passes_even_after_its_line_moves() {
	fixture rust
	triage "$k_gt${tab}equivalent: no caller passes exactly ten"
	variant='original line'
	plan caught "$m_true" missed "$m_gt"
	run_script 2 base
	expect_pass 1 0 0 1
	variant='moved line'
	plan caught "$m_true" missed "$m_gt_moved"
	run_script 2 base
	expect_pass 1 0 0 1
	variant='location key does not follow the move'
	triage "$m_gt${tab}equivalent: no caller passes exactly ten"
	run_script 2 base
	expect_untriaged 1 "$k_gt"
}

case_ambiguous_triage_key_fails_until_locations_disambiguate_it() {
	fixture rust
	plan caught "$m_true" missed "$m_gt" missed "$m_gt_twin"
	variant='shared key'
	triage "src/gone.rs: replace gone -> u8 with 0${tab}equivalent: removed code" "$k_gt${tab}equivalent: both comparisons are guarded"
	run_script 2 base
	expect_reject
	want_text "$fx/all" 'line 2'
	want_text "$fx/all" 'src/lib.rs:6:7'
	want_text "$fx/all" 'src/lib.rs:9:7'
	want_no_text "$fx/all" 'mutants: untriaged:'
	variant='both locations'
	triage "$m_gt${tab}equivalent: guarded by the caller" "$m_gt_twin${tab}equivalent: guarded by the parser"
	run_script 2 base
	expect_pass 1 0 0 2
	variant='one location'
	triage "$m_gt_twin${tab}equivalent: guarded by the parser"
	run_script 2 base
	expect_untriaged 1 "$k_gt"
	variant='overlapping key and location'
	plan caught "$m_true" missed "$m_gt"
	triage "$k_gt${tab}equivalent: guarded" "$m_gt${tab}equivalent: guarded again"
	run_script 2 base
	expect_reject
}

case_old_output_cannot_supply_a_missing_current_result() {
	fixture rust
	plan caught "$m_true" caught "$m_false"
	mkdir -p "$fx/repo/target/mutants/older-run/mutants.out" "$fx/repo/mutants.out" "$fx/rotated"
	cp -R "$fx/scenario/." "$fx/repo/target/mutants/older-run/mutants.out/"
	cp -R "$fx/scenario/." "$fx/repo/mutants.out/"
	cp -R "$fx/scenario/." "$fx/rotated/"
	variant='control'
	run_script 0 base
	expect_pass 2 0 0 0
	variant='missing outcomes.json'
	rm "$fx/scenario/outcomes.json"
	run_script 0 base
	expect_reject
	variant='missing caught.txt'
	plan caught "$m_true" caught "$m_false"
	rm "$fx/scenario/caught.txt"
	run_script 0 base
	expect_reject
	variant='missing missed.txt after exit 2'
	plan caught "$m_true" missed "$m_gt"
	rm "$fx/scenario/missed.txt"
	run_script 2 base
	expect_reject
	variant='missing mutants.json'
	plan caught "$m_true" caught "$m_false"
	rm "$fx/scenario/mutants.json"
	run_script 0 base
	expect_reject
	variant='no current mutants.out'
	rm -rf "$fx/scenario"
	run_script 0 base
	expect_reject
}

case_no_mutants_to_filter_with_exit_zero_and_no_output_passes_as_zero() {
	fixture rust
	rm -rf "$fx/scenario" "$fx/rotated"
	variant='stderr line'
	printf ' INFO No mutants to filter\n' >"$fx/cargo-stderr"
	run_script 0 base
	want_status 0
	want_lines "$fx/stdout" 'pass mutants: 0 mutants'
	want_empty "$fx/stderr"
	want_cargo_runs 1
	check_invocation
	variant='crlf stderr line'
	printf ' INFO Finding mutants\r\n INFO No mutants to filter\r\n' >"$fx/cargo-stderr"
	run_script 0 base
	want_status 0
	want_lines "$fx/stdout" 'pass mutants: 0 mutants'
	want_empty "$fx/stderr"
	want_cargo_runs 1
	variant='triage file is not read'
	triage 'malformed line without tab'
	printf ' INFO No mutants to filter\n' >"$fx/cargo-stderr"
	run_script 0 base
	want_status 0
	want_lines "$fx/stdout" 'pass mutants: 0 mutants'
	want_empty "$fx/stderr"
	want_cargo_runs 1
}

case_missing_output_without_the_no_mutants_line_fails() {
	fixture rust
	rm -rf "$fx/scenario" "$fx/rotated"
	reject_variant 'no output and no line' 0
	: >"$fx/cargo-stdout"
	: >"$fx/cargo-stderr"
	reject_variant 'no output and empty log' 0
	printf ' INFO No mutants to filter\n' >"$fx/cargo-stderr"
	mkdir -p "$fx/scenario"
	reject_variant 'line beside empty output directory' 0
	printf '{\n' >"$fx/scenario/mutants.json"
	reject_variant 'line beside invalid inventory' 0
	printf '[]\n' >"$fx/scenario/mutants.json"
	reject_variant 'line beside empty inventory without outcomes' 0
	rm -rf "$fx/scenario"
	reject_variant 'exit 2 with no-mutants line' 2
	reject_variant 'exit 1 with no-mutants line' 1
	printf ' INFO No mutants to filter.\n' >"$fx/cargo-stderr"
	reject_variant 'trailing period near miss' 0
	printf ' 2026-12-14 INFO No mutants to filter\n' >"$fx/cargo-stderr"
	reject_variant 'prefixed line near miss' 0
	printf ' INFO No mutants to filter today\n' >"$fx/cargo-stderr"
	reject_variant 'suffixed line near miss' 0
	printf 'INFO No mutants to filter\n' >"$fx/cargo-stderr"
	reject_variant 'unpadded line near miss' 0
	printf 'INFO No mutants to filter\r\n' >"$fx/cargo-stderr"
	reject_variant 'unpadded crlf line near miss' 0
	printf '  INFO No mutants to filter\n' >"$fx/cargo-stderr"
	reject_variant 'two space padding near miss' 0
	printf '\tINFO No mutants to filter\n' >"$fx/cargo-stderr"
	reject_variant 'tab padding near miss' 0
	printf ' INFO No mutants to filter \n' >"$fx/cargo-stderr"
	reject_variant 'trailing space near miss' 0
	printf ' INFO No mutants to filter\r\r\n' >"$fx/cargo-stderr"
	reject_variant 'double carriage return near miss' 0
}

reject_variant() {
	variant=$1
	run_script "$2" base
	expect_reject
	want_cargo_runs 1
}

case_partial_or_inconsistent_outcomes_fail() {
	fixture rust
	triage "$k_gt${tab}equivalent: no caller passes exactly ten"
	variant='control'
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	run_script 2 base
	expect_pass 2 0 0 1
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	rewrite "$fx/scenario/outcomes.json" 's/"end_time": "[^"]*"/"end_time": null/'
	reject_variant 'null end_time' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	rewrite "$fx/scenario/outcomes.json" "s/\"cargo_mutants_version\": \"[^\"]*\"/\"cargo_mutants_version\": \"0.0.1\"/"
	reject_variant 'another tool version' 2
	baseline=Failure
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	baseline=Success
	reject_variant 'failed baseline in outcomes' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	rewrite "$fx/scenario/outcomes.json" 's/"total_mutants": 3/"total_mutants": 4/'
	reject_variant 'total differs from inventory' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	rewrite "$fx/scenario/outcomes.json" 's/"caught": 2/"caught": 1/'
	reject_variant 'caught count differs' 2
	plan caught "$m_true" absent "$m_false" missed "$m_gt"
	reject_variant 'inventoried mutant without a result' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	: >"$fx/scenario/missed.txt"
	reject_variant 'missed.txt lacks a missed outcome' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	printf '%s\n' "$m_gt_twin" >"$fx/scenario/missed.txt"
	reject_variant 'missed.txt names another location' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	printf '%s\n' "$m_parse" >>"$fx/scenario/caught.txt"
	reject_variant 'caught.txt names a mutant outside the inventory' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	printf '%s\n' "$m_true" >>"$fx/scenario/caught.txt"
	reject_variant 'caught.txt repeats a mutant' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	printf '%s\n' "$m_true" >>"$fx/scenario/unviable.txt"
	reject_variant 'one mutant in two lists' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	reject_variant 'exit 0 with a miss' 0
	plan caught "$m_true" caught "$m_false"
	reject_variant 'exit 2 without a miss' 2
	plan caught "$m_true" missed "$m_gt"
	reject_variant 'exit 3 without a timeout' 3
	plan caught "$m_true" timeout "$m_hang" missed "$m_gt"
	reject_variant 'exit 2 with a timeout' 2
	plan caught "$m_true" timeout "$m_hang"
	reject_variant 'exit 0 with a timeout' 0
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	head -c 200 "$fx/scenario/outcomes.json" >"$fx/truncated"
	mv "$fx/truncated" "$fx/scenario/outcomes.json"
	reject_variant 'truncated outcomes.json' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	head -c 60 "$fx/scenario/mutants.json" >"$fx/truncated"
	mv "$fx/truncated" "$fx/scenario/mutants.json"
	reject_variant 'truncated mutants.json' 2
	plan caught "$m_true" caught "$m_false" missed "$m_gt"
	rm "$fx/scenario/outcomes.json"
	mkdir "$fx/scenario/outcomes.json"
	reject_variant 'unreadable outcomes.json' 2
	plan caught "$m_true" caught "$m_false"
	rm "$fx/scenario/outcomes.json"
	reject_variant 'non-empty inventory without outcomes.json' 0
	plan
	rm -f "$fx/scenario/outcomes.json"
	reject_variant 'empty inventory without outcomes.json' 0
	plan
	rm -f "$fx/scenario/outcomes.json"
	reject_variant 'empty inventory with exit 2' 2
	plan
	rm -f "$fx/scenario/outcomes.json"
	printf '%s\n' "$m_gt" >"$fx/scenario/missed.txt"
	reject_variant 'empty inventory with a listed miss' 0
}

case_tool_errors_fail_even_with_clean_files() {
	fixture rust
	for code in 1 5 6 70 7 255 signal; do
		variant="exit $code"
		plan caught "$m_true" caught "$m_false"
		run_script "$code" base
		expect_tool_failure
		grep_check -F -e 'could not run' -- "$fx/all"
		[ "$found" = yes ] || complain 'no could not run message'
		if [ "$code" != signal ]; then
			grep_check -E -e "could not run.*(^|[^0-9])$code([^0-9]|$)" -- "$fx/all"
			[ "$found" = yes ] || complain "could not run message does not name status $code"
		fi
	done
	variant='exit 70 with a listed miss'
	plan caught "$m_true" missed "$m_gt"
	run_script 70 base
	expect_tool_failure
	want_text "$fx/all" 'could not run'
}

case_caught_without_a_failed_test_fails_naming_it() {
	fixture rust
	variant='control with code 100'
	plan caught "$m_true" caught "$m_false" caught "$m_gt"
	run_script 0 base
	expect_pass 3 0 0 0
	for code in 4 101 1 255; do
		variant="test exit code $code"
		plan caught "$m_true" "caught:$code" "$m_false" caught "$m_gt"
		run_script 0 base
		expect_unproven 1 "$m_false"
	done
	for mode in success build buildfail empty none; do
		variant="phase results $mode"
		plan caught "$m_true" "caught:$mode" "$m_false" caught "$m_gt"
		run_script 0 base
		expect_unproven 1 "$m_false"
	done
	variant='first of three'
	plan caught:4 "$m_true" caught "$m_false" caught "$m_gt"
	run_script 0 base
	expect_unproven 1 "$m_true"
	variant='last of three'
	plan caught "$m_true" caught "$m_false" caught:4 "$m_gt"
	run_script 0 base
	expect_unproven 1 "$m_gt"
	variant='several at once in outcomes order'
	plan caught:4 "$m_parse" caught "$m_true" caught:101 "$m_gt" unviable "$m_unviable" caught:none "$m_false"
	run_script 0 base
	expect_unproven 3 "$m_parse" "$m_gt" "$m_false"
	variant='several at once with a timeout'
	plan caught:empty "$m_parse" timeout "$m_hang" caught "$m_true" caught:build "$m_gt" caught:1 "$m_false"
	run_script 3 base
	expect_unproven 3 "$m_parse" "$m_gt" "$m_false"
	variant='control with a triaged survivor'
	triage "$k_gt${tab}equivalent: no caller passes exactly ten"
	plan caught "$m_true" missed "$m_gt"
	run_script 2 base
	expect_pass 1 0 0 1
	variant='survivor in the same run'
	plan caught:4 "$m_true" missed "$m_gt"
	run_script 2 base
	expect_unproven 1 "$m_true"
	variant='untriaged survivor in the same run'
	triage
	plan caught "$m_true" caught:4 "$m_false" missed "$m_gt" missed "$m_parse"
	run_script 2 base
	expect_unproven 1 "$m_false"
	variant='survivor and timeout in the same run'
	plan caught:101 "$m_true" timeout "$m_hang" missed "$m_gt"
	run_script 3 base
	expect_unproven 1 "$m_true"
}

case_timeout_exit_does_not_hide_a_miss() {
	fixture rust
	plan caught "$m_true" timeout "$m_hang" missed "$m_gt"
	variant='untriaged'
	run_script 3 base
	expect_untriaged 1 "$k_gt"
	variant='triaged'
	triage "$k_gt${tab}equivalent: no caller passes exactly ten"
	run_script 3 base
	expect_pass 1 1 0 1
}

case_timeouts_and_unviable_mutants_pass() {
	fixture rust
	variant='timeout exit'
	plan caught "$m_true" caught "$m_false" timeout "$m_hang" unviable "$m_unviable"
	run_script 3 base
	expect_pass 2 1 1 0
	variant='unviable only'
	plan caught "$m_true" unviable "$m_unviable" unviable "$m_unviable_two"
	run_script 0 base
	expect_pass 1 0 2 0
}

case_baseline_failure_fails_even_with_no_survivors() {
	fixture rust
	variant='clean files'
	plan caught "$m_true" caught "$m_false"
	run_script 4 base
	expect_tool_failure
	want_text "$fx/all" 'baseline failed'
	variant='listed miss'
	plan caught "$m_true" missed "$m_gt"
	run_script 4 base
	expect_tool_failure
	want_text "$fx/all" 'baseline failed'
	variant='no output'
	rm -rf "$fx/scenario"
	run_script 4 base
	expect_tool_failure
	want_text "$fx/all" 'baseline failed'
}

case_malformed_triage_lines_fail() {
	fixture rust
	plan caught "$m_true" missed "$m_gt"
	good="$k_gt${tab}equivalent: no caller passes exactly ten"
	other='src/lib.rs: replace double -> u32 with 0'
	for bad in 'no tab' 'two tabs' 'blank reason' 'empty reason' 'empty key' 'duplicate key' 'empty line'; do
		variant=$bad
		case $bad in
		'no tab') triage "$good" "$other equivalent" ;;
		'two tabs') triage "$good" "$other${tab}equivalent${tab}twice" ;;
		'blank reason') triage "$good" "$other${tab}   " ;;
		'empty reason') triage "$good" "$other${tab}" ;;
		'empty key') triage "$good" "${tab}equivalent" ;;
		'duplicate key') triage "$good" "$k_gt${tab}another reason" ;;
		'empty line') triage "$good" '' ;;
		esac
		run_script 2 base
		expect_reject
		want_line "$fx/stderr" 'mutants: triage line 2 malformed'
	done
	variant='malformed with no survivors'
	plan caught "$m_true" caught "$m_false"
	triage "$other equivalent"
	run_script 0 base
	expect_reject
	want_line "$fx/stderr" 'mutants: triage line 1 malformed'
}

case_unreadable_triage_file_fails_even_without_survivors() {
	fixture rust
	plan caught "$m_true" caught "$m_false"
	variant='control without a triage file'
	run_script 0 base
	expect_pass 2 0 0 0
	variant='not UTF-8'
	printf 'src/lib.rs: \377\376\treason\n' >"$fx/repo/.config/mutants-triage.txt"
	expect_unreadable_triage
	variant='folder in its place'
	rm "$fx/repo/.config/mutants-triage.txt"
	mkdir "$fx/repo/.config/mutants-triage.txt"
	expect_unreadable_triage
}

expect_unreadable_triage() {
	run_script 0 base
	want_status 1
	case $err1 in
	'mutants: cannot read .config/mutants-triage.txt: '?*) ;;
	*) complain "stderr starts '$err1'" ;;
	esac
	want_no_text "$fx/all" 'pass mutants'
}

case_stale_triage_line_is_not_an_error() {
	fixture rust
	triage "src/gone.rs: replace gone -> u8 with 0${tab}equivalent: removed code" \
		"src/gone.rs:3:5: replace gone -> u8 with 1${tab}equivalent: removed code"
	variant='no survivors'
	plan caught "$m_true" caught "$m_false"
	run_script 0 base
	expect_pass 2 0 0 0
	variant='one triaged survivor'
	triage "src/gone.rs: replace gone -> u8 with 0${tab}equivalent: removed code" \
		"$k_gt${tab}equivalent: no caller passes exactly ten"
	plan caught "$m_true" missed "$m_gt"
	run_script 2 base
	expect_pass 1 0 0 1
}

case_usage_needs_exactly_one_base_revision() {
	fixture rust
	plan caught "$m_true"
	variant='no argument'
	run_script 0
	want_status 2
	want_empty "$fx/stdout"
	want_lines "$fx/stderr" 'mutants: expected one base revision'
	want_cargo_runs 0
	variant='two arguments'
	run_script 0 base HEAD
	want_status 2
	want_empty "$fx/stdout"
	want_lines "$fx/stderr" 'mutants: expected one base revision'
	want_cargo_runs 0
}

case_git_failure_names_the_command() {
	fixture rust
	plan caught "$m_true"
	run_script 0 no-such-revision
	want_status 2
	want_empty "$fx/stdout"
	want_line "$fx/stderr" 'mutants: git failed: merge-base'
	want_cargo_runs 0
}

case_real_cargo_mutants_finds_the_one_surviving_mutant() {
	fx=$work/$case_name
	mkdir -p "$fx/repo/src" "$fx/tmp"
	command -v cargo-mutants >/dev/null || complain 'cargo-mutants is not on PATH'
	CARGO_NET_OFFLINE=true
	TMPDIR=$fx/tmp
	TMP=$fx/tmp
	TEMP=$fx/tmp
	export CARGO_NET_OFFLINE TMPDIR TMP TEMP
	unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR
	printf '[package]\nname = "fixture"\nversion = "0.1.0"\nedition = "2021"\n' >"$fx/repo/Cargo.toml"
	printf '/target\n' >"$fx/repo/.gitignore"
	cp "$repo/rust-toolchain.toml" "$fx/repo/rust-toolchain.toml"
	printf 'pub fn double(x: u32) -> u32 {\n    x * 2\n}\n' >"$fx/repo/src/lib.rs"
	(cd "$fx/repo" && cargo generate-lockfile --offline --quiet)
	git -C "$fx/repo" init -q
	git -C "$fx/repo" add -A
	git -C "$fx/repo" commit -q -m base
	git -C "$fx/repo" branch base
	git -C "$fx/repo" checkout -q -b pr
	cat >>"$fx/repo/src/lib.rs" <<'RUST'

pub fn is_big(x: u32) -> bool {
    x > 10
}

#[cfg(test)]
mod tests {
    #[test]
    fn big_and_small() {
        assert!(super::is_big(20));
        assert!(!super::is_big(1));
    }
}
RUST
	git -C "$fx/repo" commit -q -a -m pr
	variant='untriaged'
	status=0
	(cd "$fx/repo" && exec sh "$script" base </dev/null) >"$fx/stdout" 2>"$fx/stderr" || status=$?
	err1=
	IFS= read -r err1 <"$fx/stderr" || :
	want_status 1
	want_lines "$fx/stdout" "mutants: untriaged: $k_gt"
	want_lines "$fx/stderr" 'FAIL mutants: 1 untriaged survivors'
	variant='triaged'
	mkdir -p "$fx/repo/.config"
	printf '%s\t%s\n' "$k_gt" 'equivalent: the fixture never passes exactly ten' >"$fx/repo/.config/mutants-triage.txt"
	status=0
	(cd "$fx/repo" && exec sh "$script" base </dev/null) >"$fx/stdout" 2>"$fx/stderr" || status=$?
	err1=
	IFS= read -r err1 <"$fx/stderr" || :
	want_status 0
	want_lines "$fx/stdout" 'pass mutants: 4 caught, 0 timeouts, 0 unviable, 1 triaged'
	want_empty "$fx/stderr"
}

run_case() {
	case_name=$1
	set +e
	(
		set -e
		"case_$case_name"
	) >"$work/result" 2>"$work/harness-stderr"
	case_status=$?
	set -e
	if [ "$case_status" -eq 0 ]; then
		passed=$((passed + 1))
		printf 'ok %s\n' "$case_name"
	else
		failed=$((failed + 1))
		if [ -s "$work/result" ]; then
			IFS= read -r detail <"$work/result"
		elif [ -s "$work/harness-stderr" ]; then
			IFS= read -r detail <"$work/harness-stderr"
		else
			detail="test exited with status $case_status"
		fi
		printf 'FAIL %s: %s\n' "$case_name" "$detail"
	fi
}

run_case fixture_version_is_the_cargo_mutants_pin
run_case no_rust_changes_skip_cargo_mutants
run_case diff_holds_only_rust_files
run_case diff_leaves_out_kani_proof_files
run_case git_settings_do_not_change_the_mutation_diff
run_case untriaged_survivor_fails_naming_it
run_case triaged_survivor_passes_even_after_its_line_moves
run_case ambiguous_triage_key_fails_until_locations_disambiguate_it
run_case old_output_cannot_supply_a_missing_current_result
run_case no_mutants_to_filter_with_exit_zero_and_no_output_passes_as_zero
run_case missing_output_without_the_no_mutants_line_fails
run_case partial_or_inconsistent_outcomes_fail
run_case tool_errors_fail_even_with_clean_files
run_case caught_without_a_failed_test_fails_naming_it
run_case timeout_exit_does_not_hide_a_miss
run_case timeouts_and_unviable_mutants_pass
run_case baseline_failure_fails_even_with_no_survivors
run_case malformed_triage_lines_fail
run_case unreadable_triage_file_fails_even_without_survivors
run_case stale_triage_line_is_not_an_error
run_case usage_needs_exactly_one_base_revision
run_case git_failure_names_the_command
system=$(uname -s)
if [ "$system" != Darwin ]; then
	run_case real_cargo_mutants_finds_the_one_surviving_mutant
fi

printf '%s passed, %s failed, %s skipped\n' "$passed" "$failed" "$skipped"
[ "$failed" -eq 0 ]
