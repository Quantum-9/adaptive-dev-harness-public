set -eu
LC_ALL=C
export LC_ALL

unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_CONFIG GIT_CONFIG_COUNT GIT_CONFIG_PARAMETERS GIT_DIR GIT_GRAFT_FILE GIT_IMPLICIT_WORK_TREE GIT_INDEX_FILE GIT_NO_REPLACE_OBJECTS GIT_OBJECT_DIRECTORY GIT_PREFIX GIT_REPLACE_REF_BASE GIT_SHALLOW_FILE GIT_WORK_TREE
unset GITHUB_OUTPUT RED_LINUX RED_WINDOWS RED_MACOS CARGO_TARGET_DIR NEXTEST_EXPERIMENTAL_LIBTEST_JSON

rf_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
rf_script=$rf_root/scripts/red-first.sh
rf_audit=$rf_root/scripts/audit.sh

rf_toolchain=
if command -v rustup >/dev/null 2>&1; then
	if rf_active=$(cd "$rf_root" && rustup show active-toolchain 2>/dev/null); then
		rf_toolchain=${rf_active%% *}
	fi
fi

rf_failed=0
rf_skipped=0
rf_tmp=
rf_cleanup() {
	rm -rf -- ${rf_tmp:+"$rf_tmp"}
}
trap rf_cleanup EXIT
rf_tmp=$(mktemp -d)

: >"$rf_tmp/gitconfig"
GIT_CONFIG_GLOBAL=$rf_tmp/gitconfig
GIT_CONFIG_NOSYSTEM=1
GIT_AUTHOR_NAME=fixture
GIT_AUTHOR_EMAIL=fixture@example.invalid
GIT_COMMITTER_NAME=fixture
GIT_COMMITTER_EMAIL=fixture@example.invalid
RUNNER_OS=Linux
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL RUNNER_OS

rf_fake=$rf_tmp/fakebin
mkdir "$rf_fake"
cat >"$rf_fake/cargo" <<'EOF'
#!/bin/sh
set -u
fake_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
fake_head=$(git rev-parse HEAD 2>/dev/null) || fake_head=none
{
	printf 'call\n'
	printf 'cwd %s\n' "$(pwd)"
	printf 'head %s\n' "$fake_head"
	printf 'target %s\n' "${CARGO_TARGET_DIR:-}"
	printf 'json %s\n' "${NEXTEST_EXPERIMENTAL_LIBTEST_JSON:-}"
	for fake_arg in "$@"; do
		printf 'arg %s\n' "$fake_arg"
	done
} >>"$fake_dir/calls.log"
fake_top=$(git rev-parse --show-toplevel 2>/dev/null) || fake_top=.
fake_cfg=$fake_top/fake.cfg
if [ ! -f "$fake_cfg" ]; then
	fake_cfg=/dev/null
fi
fake_os=${RUNNER_OS:-Linux}
if awk -v os="$fake_os" '$1 == "B" && ($2 == "all" || $2 == os) { found = 1 } END { exit !found }' "$fake_cfg"; then
	printf 'error[E0308]: mismatched types\nerror: could not compile `pkg` (test "suite") due to 1 previous error\n' >&2
	exit 101
fi
if [ "${1:-}" != nextest ]; then
	exit 0
fi
fake_inventory=0
for fake_arg in "$@"; do
	if [ "$fake_arg" = --run-ignored ]; then
		fake_inventory=1
	fi
done
if [ "${2:-}" = list ]; then
	awk -v os="$fake_os" -v inv="$fake_inventory" '
function entry(name, state,   ignored, fm) {
	ignored = (state == "ignored") ? "true" : "false"
	if (inv == "1" || state == "run") fm = "{\"status\":\"matches\"}"
	else if (state == "ignored") fm = "{\"status\":\"mismatch\",\"reason\":\"ignored\"}"
	else fm = "{\"status\":\"mismatch\",\"reason\":\"default-filter\"}"
	return "\"" name "\":{\"kind\":\"test\",\"ignored\":" ignored ",\"filter-match\":" fm "}"
}
$1 == "T" && ($2 == "all" || $2 == os) {
	if (!($3 in seen)) { seen[$3] = 1; order[++n] = $3 }
	cases[$3] = cases[$3] (cases[$3] == "" ? "" : ",") entry($4, $5)
	count++
}
END {
	printf "{\"rust-build-meta\":{\"target-directory\":\"/fixture/target\",\"build-directory\":\"/fixture/target\",\"base-output-directories\":[\"debug\"],\"non-test-binaries\":{},\"build-script-out-dirs\":{},\"build-script-info\":{},\"linked-paths\":[],\"platforms\":{\"host\":{\"platform\":{\"triple\":\"x86_64-unknown-linux-gnu\",\"target-features\":\"unknown\"},\"libdir\":{\"status\":\"unavailable\"}},\"targets\":[]},\"target-platforms\":[{\"triple\":\"x86_64-unknown-linux-gnu\",\"target-features\":\"unknown\"}],\"target-platform\":null},\"test-count\":%d,\"rust-suites\":{", count
	for (i = 1; i <= n; i++) {
		b = order[i]
		split(b, part, "::")
		kind = "test"
		if (split(part[2], place, "/") == 2) { kind = place[1]; part[2] = place[2] }
		printf "%s\"%s\":{\"package-name\":\"%s\",\"binary-id\":\"%s\",\"binary-name\":\"%s\",\"package-id\":\"path+file:///fixture#%s@0.1.0\",\"kind\":\"%s\",\"binary-path\":\"/fixture/target/debug/deps/%s\",\"build-platform\":\"target\",\"cwd\":\"/fixture\",\"status\":\"listed\",\"testcases\":{%s}}", (i > 1 ? "," : ""), b, part[1], b, part[2], part[1], kind, part[2], cases[b]
	}
	printf "}}\n"
}' "$fake_cfg"
	exit 0
fi
if [ "${2:-}" != run ]; then
	exit 0
fi
fake_expr=
fake_config=
fake_prev=
for fake_arg in "$@"; do
	if [ "$fake_prev" = -E ]; then
		fake_expr=$fake_arg
	elif [ "$fake_prev" = --tool-config-file ]; then
		fake_config=$fake_arg
	fi
	fake_prev=$fake_arg
done
fake_bin=$(printf '%s\n' "$fake_expr" | sed -n 's/^binary_id(=\([^)]*\)) & test(=\([^)]*\))$/\1/p')
fake_test=$(printf '%s\n' "$fake_expr" | sed -n 's/^binary_id(=\([^)]*\)) & test(=\([^)]*\))$/\2/p')
if [ -z "$fake_bin" ] || [ -z "$fake_test" ]; then
	printf 'error: unsupported filter expression\n' >&2
	exit 96
fi
fake_mode=$(awk -v os="$fake_os" -v b="$fake_bin" -v t="$fake_test" '
!($2 == "all" || $2 == os) { next }
$1 == "R" { rb = 1 }
$1 == "T" && $3 == b && $4 == t && $5 == "run" { runnable = 1 }
$1 ~ /^[FWMEXNDQGHYVZKLS37JIAC28]$/ && $3 == b && $4 == t && mode == "" { mode = $1 }
END {
	if (rb) print "R"
	else if (!runnable) print "N"
	else if (mode == "") print "P"
	else print mode
}' "$fake_cfg")
fake_crate=${fake_bin%%::*}
fake_target=${fake_bin#*::}
fake_kind=test
case $fake_target in
*/*)
	fake_kind=${fake_target%%/*}
	fake_target=${fake_target#*/}
	;;
esac
fake_nx="{\"crate\":\"$fake_crate\",\"test_binary\":\"$fake_target\",\"kind\":\"$fake_kind\"}"
fake_name="$fake_crate::$fake_target\$$fake_test"
case $fake_mode in
R)
	printf 'error[E0308]: mismatched types\nerror: could not compile `pkg` (test "suite") due to 1 previous error\n' >&2
	exit 101
	;;
N)
	printf 'error: no tests to run\n(hint: use `--no-tests` to customize)\n' >&2
	exit 4
	;;
esac
fake_line() {
	printf '%12s [%9s] (1/1) %s %s\n' "$1" "0.005s" "$fake_bin" "$fake_test" >&2
}
fake_result() {
	printf '{"type":"test","event":"%s","name":"%s","exec_time":0.001%s}\n' "$1" "$2" "${3:-}"
}
fake_started() {
	printf '{"type":"test","event":"started","name":"%s"}\n' "$1"
}
fake_suite() {
	printf '{"type":"suite","event":"%s","passed":%s,"failed":%s,"ignored":0,"measured":0,"filtered_out":3,"exec_time":0.001,"nextest":%s}\n' "$1" "$2" "$3" "$fake_nx"
}
fake_config_args=
fake_junit=
if [ -n "$fake_config" ]; then
	case $fake_config in
	judge:/* | judge:[A-Za-z]:[/\\]*) ;;
	*) printf 'error: expected judge with an absolute tool config path\n' >&2; exit 97 ;;
	esac
	fake_config_args=" --tool-config-file $fake_config"
	fake_junit=$(awk '
		/^\[profile\.default\.junit\][[:space:]]*$/ { junit = 1; next }
		/^\[/ { junit = 0 }
		junit && /^[[:space:]]*path[[:space:]]*=/ {
			sub(/^[^=]*=[[:space:]]*/, "")
			quote = substr($0, 1, 1)
			if (quote != "\"" && quote != sprintf("%c", 39)) next
			value = substr($0, 2)
			end = index(value, quote)
			if (end < 2) next
			value = substr(value, 1, end - 1)
			if (quote == "\"") gsub(/\\\\/, "\\", value)
			print value
		}' "${fake_config#judge:}")
	case $fake_junit in
	/* | [A-Za-z]:[/\\]*) ;;
	?*) fake_junit=${CARGO_TARGET_DIR:?}/nextest/default/$fake_junit ;;
	*) printf 'error: tool config lacks a JUnit path\n' >&2; exit 97 ;;
	esac
fi
fake_want="nextest run --locked --workspace --no-fail-fast --retries 0 -E $fake_expr$fake_config_args --message-format libtest-json-plus --message-format-version 0.1 --color never --status-level pass --success-output never --failure-output never"
if [ "$*" != "$fake_want" ] || [ "${NEXTEST_EXPERIMENTAL_LIBTEST_JSON:-}" != 1 ]; then
	printf 'error: unexpected command line or environment\n' >&2
	exit 97
fi
printf '{"type":"suite","event":"started","test_count":1,"nextest":%s}\n' "$fake_nx"
printf '    Starting 1 test across 1 binary (3 tests and 1 binary skipped)\n' >&2
fake_text='assertion failed'
case $fake_mode in
K) fake_text='timeout: waited\nabort now\ncancel' ;;
L) fake_text='abort\n     TIMEOUT [  60.003s] (1/1) pkg::suite other\n     SIGABRT [   0.003s] (1/1) pkg::suite other' ;;
Q | G | H) fake_text= ;;
esac
fake_stdout=$(printf ',"stdout":"%s"' "$fake_text")
fake_status=FAIL
case $fake_mode in
X) fake_status=TIMEOUT ;;
I) fake_status='FAIL + LEAK' ;;
Q) fake_status=SIGABRT ;;
G) fake_status=SIGSEGV ;;
H) fake_status=ABORT ;;
Y) fake_status=XFAIL ;;
V) fake_status='ABORT SIG 35' ;;
Z) fake_status= ;;
esac
case $fake_mode in
P)
	fake_started "$fake_name"
	fake_result ok "$fake_name"
	fake_suite ok 1 0
	fake_line PASS
	printf '     Summary [   0.003s] 1 test run: 1 passed, 3 skipped\n' >&2
	exit 0
	;;
M) ;;
E)
	fake_started "$fake_bin\$another_test"
	fake_result failed "$fake_bin\$another_test" "$fake_stdout"
	;;
*)
	fake_started "$fake_name"
	case $fake_mode in
	W) fake_result ok "$fake_name" ;;
	X) fake_result failed "$fake_name" ',"reason":"time limit exceeded"' ;;
	D)
		fake_result failed "$fake_name" "$fake_stdout"
		fake_result failed "$fake_name" "$fake_stdout"
		;;
	*) fake_result failed "$fake_name" "$fake_stdout" ;;
	esac
	;;
esac
if [ "$fake_mode" = W ]; then
	fake_suite ok 1 0
else
	fake_suite failed 0 1
fi
fake_testcase() {
	printf '<testcase name="%s" classname="%s" time="0.005">' "$1" "$2"
	if [ -n "$3" ]; then
		printf '<failure type="%s"/>' "$3"
	fi
	printf '</testcase>\n'
}
if [ -n "$fake_junit" ] && [ "$fake_mode" != J ]; then
	fake_reason='test failure with exit code 101'
	fake_count=1
	fake_selected_suite_count=1
	fake_selected_suite_failures=1
	fake_other=
	fake_other_suite=
	case $fake_mode in
	3) fake_reason='test failure with exit code 3' ;;
	7) fake_reason='test failure with exit code 70' ;;
	I) fake_reason='test failure with exit code 101 (leaked handles)' ;;
	A | 8 | 2)
		fake_count=2
		fake_selected_suite_count=2
		fake_other_name=$fake_test
		fake_other_bin=$fake_bin
		fake_other_reason=$fake_reason
		case $fake_mode in
		A) fake_other_name=unselected; fake_reason= ;;
		8) fake_other_bin=pkg::other; fake_reason= ;;
		2) fake_other_reason= ;;
		esac
		fake_other=$(fake_testcase "$fake_other_name" "$fake_other_bin" "$fake_other_reason") || exit 97
		if [ "$fake_mode" = 8 ]; then
			fake_selected_suite_count=1
			fake_selected_suite_failures=0
			fake_other_suite="<testsuite name=\"$fake_other_bin\" tests=\"1\" skipped=\"0\" errors=\"0\" failures=\"1\">$fake_other</testsuite>"
			fake_other=
		fi
		;;
	C) fake_count=2 ;;
	esac
	fake_report_dir=$(dirname "$fake_junit") || exit 97
	mkdir -p "$fake_report_dir" || exit 97
	{
		printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?>' \
			"<testsuites name=\"nextest-run\" tests=\"$fake_count\" skipped=\"0\" failures=\"1\" errors=\"0\" time=\"0.005\">"
		if [ "$fake_mode" = C ]; then
			printf '%s\n' '<testsuite name="@setup-script:prepare" tests="1" skipped="0" errors="0" failures="0">' \
				'<testcase name="prepare" classname="@setup-script:prepare" time="0.005"/></testsuite>'
		fi
		printf '%s\n' "<testsuite name=\"$fake_bin\" tests=\"$fake_selected_suite_count\" skipped=\"0\" errors=\"0\" failures=\"$fake_selected_suite_failures\">"
		fake_testcase "$fake_test" "$fake_bin" "$fake_reason"
		printf '%s\n' "$fake_other" '</testsuite>' "$fake_other_suite" '</testsuites>'
	} >"$fake_junit" || exit 97
fi
if [ -n "$fake_status" ]; then
	fake_line "$fake_status"
fi
printf '     Summary [   0.006s] 1 test run: 0 passed, 1 failed, 3 skipped\n' >&2
if [ -n "$fake_status" ]; then
	fake_line "$fake_status"
fi
printf 'error: test run failed\n' >&2
if [ "$fake_mode" = S ]; then
	exit 105
fi
exit 100
EOF
chmod +x "$rf_fake/cargo"

rf_counter=0
rf_case=
rf_why=
rf_dir=
rf_base=
rf_last=
rf_status=0

rf_start() {
	rf_case=$1
	rf_why=
	: >"$rf_fake/calls.log"
}

rf_note() {
	if [ -z "$rf_why" ]; then
		rf_why=$1
	fi
}

rf_finish() {
	if [ -z "$rf_why" ]; then
		printf 'ok %s\n' "$rf_case"
	else
		printf 'FAIL %s: %s\n' "$rf_case" "$rf_why"
		rf_failed=$((rf_failed + 1))
	fi
}

rf_commit() {
	rf_counter=$((rf_counter + 1))
	printf '%s\n' "$1" >"$rf_dir/fake.cfg"
	printf 'pub const REVISION: u32 = %s;\n' "$rf_counter" >"$rf_dir/tests/suite.rs"
	printf '%s\n' "$2" >"$rf_tmp/message"
	git -C "$rf_dir" add -A
	git -C "$rf_dir" -c commit.gpgsign=false commit -q --allow-empty --cleanup=verbatim -F "$rf_tmp/message"
	rf_last=$(git -C "$rf_dir" rev-parse HEAD)
}

rf_repo() {
	rf_dir=$rf_tmp/$1
	mkdir -p "$rf_dir/tests" "$rf_dir/.github"
	git -C "$rf_dir" init -q --template=
	git -C "$rf_dir" symbolic-ref HEAD refs/heads/main
	git -C "$rf_dir" config --local core.autocrlf false
	printf '/target\n' >"$rf_dir/.gitignore"
	printf '/protected/ @fixture-owner\n' >"$rf_dir/.github/CODEOWNERS"
	rf_commit "$2" 'Start the fixture

Why: every case needs a base.'
	rf_base=$rf_last
}

rf_run() {
	if (cd "$rf_dir" && PATH="$rf_fake:$PATH" sh "$rf_script" "$@") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
		rf_status=0
	else
		rf_status=$?
	fi
}

rf_run_os() {
	rf_run_os_name=$1
	shift
	if (cd "$rf_dir" && RUNNER_OS=$rf_run_os_name PATH="$rf_fake:$PATH" sh "$rf_script" "$@") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
		rf_status=0
	else
		rf_status=$?
	fi
}

rf_combine() {
	if (cd "$rf_dir" && RED_LINUX=$1 RED_WINDOWS=$2 RED_MACOS=$3 PATH="$rf_fake:$PATH" sh "$rf_script" --combine "$rf_base") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
		rf_status=0
	else
		rf_status=$?
	fi
}

rf_expect_pass() {
	if [ "$rf_status" -ne 0 ]; then
		rf_note "$1: exit $rf_status, expected 0"
	elif ! grep -qx 'pass red-first' "$rf_tmp/out"; then
		rf_note "$1: no 'pass red-first' line on stdout"
	fi
}

rf_expect_violation() {
	if [ "$rf_status" -ne 1 ]; then
		rf_note "$1: exit $rf_status, expected 1"
	elif ! cat "$rf_tmp/out" "$rf_tmp/err" >"$rf_tmp/both"; then
		rf_note "$1: cannot read the output"
	elif ! grep -Eq '^FAIL red-first: [1-9][0-9]* problems$' "$rf_tmp/both"; then
		rf_note "$1: no 'FAIL red-first: N problems' line"
	fi
}

rf_expect_stderr() {
	if ! grep -Fq -e "$2" "$rf_tmp/err"; then
		rf_note "$1: stderr does not mention '$2'"
	fi
}

rf_read_report() {
	rf_report=
	if [ -f "$rf_dir/target/red-first/report.json" ]; then
		rf_report=$(cat "$rf_dir/target/red-first/report.json")
	fi
}

rf_expect_report() {
	rf_read_report
	if [ "$rf_report" != "$2" ]; then
		rf_note "$1: report is '$rf_report', expected '$2'"
	fi
}

rf_short() {
	rf_abbrev=$(printf '%.7s' "$1")
}

rf_start test_that_passes_at_its_red_commit_fails_the_check
rf_repo passes_at_red ''
rf_commit 'T all pkg::suite passes_too_early run' 'Add a red test that already passes

Red: pkg::suite passes_too_early
Why: the marker claims a failure that never happens.'
rf_red=$rf_last
rf_run "$rf_base"
rf_expect_violation 'passing red'
rf_short "$rf_red"
rf_expect_stderr 'passing red' "$rf_abbrev"
rf_expect_stderr 'passing red' passes_too_early
rf_repo passes_at_red_control ''
rf_commit 'T all pkg::suite fails_first run
F all pkg::suite fails_first' 'Add a red test

Red: pkg::suite fails_first
Why: the stub must fail it.'
rf_red=$rf_last
rf_commit 'T all pkg::suite fails_first run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_pass 'control red then green'
rf_expect_report 'control red then green' "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_red pkg::suite fails_first\":\"pass\"}}"
rf_finish

rf_start build_failure_is_not_a_red_pass
rf_repo build_failure_both ''
rf_commit 'T all pkg::suite broken run
F all pkg::suite broken
B all' 'Add a red test that does not compile

Red: pkg::suite broken
Why: a build failure must not count as red.'
rf_commit 'T all pkg::suite broken run' 'Fix it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'build and list fail at the red commit'
rf_repo build_failure_run ''
rf_commit 'T all pkg::suite broken run
F all pkg::suite broken
R all' 'Add a red test whose run does not compile

Red: pkg::suite broken
Why: exit 101 must not count as red.'
rf_commit 'T all pkg::suite broken run' 'Fix it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'run exits 101 at the red commit'
rf_finish

rf_start windows_only_marker_requires_windows_red_and_green_and_two_reported_skips
rf_repo windows_only ''
rf_commit 'T Windows pkg::suite windows_case run
F Windows pkg::suite windows_case' 'Add a Windows-only red test

Red: pkg::suite windows_case
Why: only Windows compiles this test.'
rf_red=$rf_last
rf_commit 'T Windows pkg::suite windows_case run' 'Implement it

Why: the test now passes on Windows.'
rf_head=$rf_last
rf_key="$rf_red pkg::suite windows_case"
: >"$rf_tmp/ghout"
for rf_os in Linux Windows macOS; do
	if (cd "$rf_dir" && GITHUB_OUTPUT=$rf_tmp/ghout RUNNER_OS=$rf_os PATH="$rf_fake:$PATH" sh "$rf_script" "$rf_base") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
		rf_status=0
	else
		rf_status=$?
	fi
	rf_expect_pass "$rf_os run"
	if [ "$rf_os" = Windows ]; then
		rf_expected="{\"head\":\"$rf_head\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"pass\"}}"
		rf_windows=$rf_expected
	else
		rf_expected="{\"head\":\"$rf_head\",\"os\":\"$rf_os\",\"results\":{\"$rf_key\":\"not compiled\"}}"
		if ! cat "$rf_tmp/out" "$rf_tmp/err" >"$rf_tmp/both"; then
			rf_note "$rf_os: cannot read the output"
		fi
		rf_short "$rf_red"
		for rf_word in 'not compiled' "$rf_os" "$rf_abbrev" 'pkg::suite windows_case'; do
			if ! grep -Fq -e "$rf_word" "$rf_tmp/both"; then
				rf_note "$rf_os: the skip report does not mention '$rf_word'"
			fi
		done
	fi
	rf_expect_report "$rf_os report" "$rf_expected"
	if ! grep -Fxq -e "$rf_os=$rf_expected" "$rf_tmp/ghout"; then
		rf_note "$rf_os: GITHUB_OUTPUT lacks the $rf_os line"
	fi
	case $rf_os in
	Linux) rf_linux=$rf_expected ;;
	macOS) rf_macos=$rf_expected ;;
	esac
done
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
if [ "$rf_status" -ne 0 ]; then
	rf_note "combine: exit $rf_status, expected 0"
fi
rf_repo windows_only_never_red ''
rf_commit 'T Windows pkg::suite windows_case run' 'Add a Windows-only red test that passes

Red: pkg::suite windows_case
Why: Windows must show the failure.'
rf_run_os Windows "$rf_base"
rf_expect_violation 'Windows run without the red failure'
rf_repo windows_only_still_red ''
rf_commit 'T Windows pkg::suite windows_case run
F Windows pkg::suite windows_case' 'Add a Windows-only red test

Red: pkg::suite windows_case
Why: Windows must show the green head.'
rf_run_os Windows "$rf_base"
rf_expect_violation 'Windows run with a red head'
rf_finish

rf_start one_failed_applicable_runner_fails_the_matrix
rf_repo one_failed_runner ''
rf_commit 'T all pkg::suite everywhere run
F all pkg::suite everywhere' 'Add a red test

Red: pkg::suite everywhere
Why: all three runners compile it.'
rf_red=$rf_last
rf_commit 'T all pkg::suite everywhere run' 'Implement it

Why: the test now passes.'
rf_head=$rf_last
rf_old=$rf_red
rf_key="$rf_red pkg::suite everywhere"
rf_linux="{\"head\":\"$rf_head\",\"os\":\"Linux\",\"results\":{\"$rf_key\":\"pass\"}}"
rf_windows="{\"head\":\"$rf_head\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"pass\"}}"
rf_macos="{\"head\":\"$rf_head\",\"os\":\"macOS\",\"results\":{\"$rf_key\":\"pass\"}}"
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
if [ "$rf_status" -ne 0 ]; then
	rf_note "control: three passing reports exit $rf_status, expected 0"
fi
rf_combine "$rf_linux" '' "$rf_macos"
rf_expect_violation 'failed Windows job without a report'
rf_combine "$rf_linux" "{\"head\":\"$rf_head\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"fail\"}}" "$rf_macos"
rf_expect_violation 'Windows reports a failure'
rf_combine "$rf_linux" "{\"head\":\"$rf_old\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"pass\"}}" "$rf_macos"
rf_expect_violation 'Windows report for another head'
rf_finish

rf_start marker_absent_everywhere_fails_even_if_another_marker_passes
rf_repo absent_everywhere ''
rf_commit 'T all pkg::suite present run
F all pkg::suite present' 'Add a red test and a marker for nothing

Red: pkg::suite present
Red: pkg::suite nowhere
Why: one marker names a test no runner compiles.'
rf_red=$rf_last
rf_commit 'T all pkg::suite present run' 'Implement it

Why: the test now passes.'
rf_head=$rf_last
for rf_os in Linux Windows macOS; do
	rf_run_os "$rf_os" "$rf_base"
	rf_expect_pass "$rf_os run"
	rf_read_report
	case $rf_os in
	Linux) rf_linux=$rf_report ;;
	Windows) rf_windows=$rf_report ;;
	macOS) rf_macos=$rf_report ;;
	esac
	case $rf_report in
	*"\"$rf_red pkg::suite nowhere\":\"not compiled\""*) ;;
	*) rf_note "$rf_os: report lacks the not compiled entry: '$rf_report'" ;;
	esac
done
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
rf_expect_violation 'three skips for one marker'
rf_expect_stderr 'three skips for one marker' 'pkg::suite nowhere'
rf_finish

rf_start missing_runner_report_is_not_a_platform_skip
rf_repo missing_report ''
rf_commit 'T Windows pkg::suite windows_case run
F Windows pkg::suite windows_case' 'Add a Windows-only red test

Red: pkg::suite windows_case
Why: only Windows compiles this test.'
rf_red=$rf_last
rf_commit 'T Windows pkg::suite windows_case run' 'Implement it

Why: the test now passes on Windows.'
rf_head=$rf_last
rf_key="$rf_red pkg::suite windows_case"
rf_linux="{\"head\":\"$rf_head\",\"os\":\"Linux\",\"results\":{\"$rf_key\":\"not compiled\"}}"
rf_windows="{\"head\":\"$rf_head\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"pass\"}}"
rf_macos="{\"head\":\"$rf_head\",\"os\":\"macOS\",\"results\":{\"$rf_key\":\"not compiled\"}}"
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
if [ "$rf_status" -ne 0 ]; then
	rf_note "control: complete reports exit $rf_status, expected 0"
fi
rf_combine "$rf_linux" '' "$rf_macos"
rf_expect_violation 'missing Windows report'
rf_combine "$rf_linux" "$rf_windows" ''
rf_expect_violation 'missing macOS report'
rf_combine "$rf_macos" "$rf_windows" "$rf_linux"
rf_expect_violation 'reports under the wrong OS'
rf_combine "$rf_linux" "{\"head\":\"$rf_head\",\"os\":\"Windows\",\"results\":{}}" "$rf_macos"
rf_expect_violation 'Windows report missing the entry'
rf_combine "$rf_linux" "{\"head\":\"$rf_head\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"pass\",\"$rf_red pkg::suite extra\":\"pass\"}}" "$rf_macos"
rf_expect_violation 'Windows report with an extra entry'
rf_finish

rf_start filtered_ignored_or_missing_at_one_revision_fails
for rf_variant in filtered ignored; do
	rf_repo "one_revision_$rf_variant" ''
	rf_commit "T all pkg::suite hidden $rf_variant
F all pkg::suite hidden" 'Add a red test that does not run

Red: pkg::suite hidden
Why: a hidden test cannot show its failure.'
	rf_commit 'T all pkg::suite hidden run' 'Run it

Why: the test now passes.'
	rf_run "$rf_base"
	rf_expect_violation "$rf_variant at the red commit"
	rf_repo "head_$rf_variant" ''
	rf_commit 'T all pkg::suite hidden run
F all pkg::suite hidden' 'Add a red test

Red: pkg::suite hidden
Why: the head must still run it.'
	rf_commit "T all pkg::suite hidden $rf_variant" 'Hide it

Why: the head no longer runs the test.'
	rf_run "$rf_base"
	rf_expect_violation "$rf_variant at HEAD"
done
rf_repo missing_at_head ''
rf_commit 'T all pkg::suite vanishes run
F all pkg::suite vanishes' 'Add a red test

Red: pkg::suite vanishes
Why: the head must still compile it.'
rf_commit '' 'Delete it

Why: the head no longer has the test.'
rf_run "$rf_base"
rf_expect_violation 'missing at HEAD'
rf_finish

rf_start test_still_failing_at_head_fails
rf_repo still_failing ''
rf_commit 'T all pkg::suite unfixed run
F all pkg::suite unfixed' 'Add a red test

Red: pkg::suite unfixed
Why: nothing fixes it.'
rf_commit 'T all pkg::suite unfixed run
F all pkg::suite unfixed' 'Do something else

Why: the head still fails the test.'
rf_run "$rf_base"
rf_expect_violation 'still failing'
rf_expect_stderr 'still failing' unfixed
rf_finish

rf_start added_tests_without_a_marker_fail
rf_repo unmarked_red ''
rf_commit 'T all pkg::suite added_without_marker run
F all pkg::suite added_without_marker' 'Add a failing test without a marker

Why: the marker is missing.'
rf_unmarked=$rf_last
rf_commit 'T all pkg::suite added_without_marker run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'unmarked failing test'
rf_expect_stderr 'unmarked failing test' added_without_marker
rf_short "$rf_unmarked"
rf_expect_stderr 'unmarked failing test' "$rf_abbrev"
rf_repo unmarked_green ''
rf_commit 'T all pkg::suite added_without_marker run' 'Add a passing test without a marker

Why: the marker is missing.'
rf_run "$rf_base"
rf_expect_violation 'unmarked passing test'
rf_finish

rf_start declared_rename_needs_no_new_red_and_preserves_head_check
rf_repo rename_plain 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite new_name run' 'Rename a test

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name — the name now says what it checks
Why: clearer test names.'
rf_run "$rf_base"
rf_expect_pass 'plain rename'
rf_repo rename_red ''
rf_commit 'T all pkg::suite old_name run
F all pkg::suite old_name' 'Add a red test

Red: pkg::suite old_name
Why: the stub must fail it.'
rf_red=$rf_last
rf_commit 'T all pkg::suite old_name run' 'Implement it

Why: the test now passes.'
rf_commit 'T all pkg::suite new_name run' 'Rename the test

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name — the name now says what it checks
Why: clearer test names.'
rf_run "$rf_base"
rf_expect_pass 'red then rename'
rf_expect_report 'red then rename' "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_red pkg::suite old_name\":\"pass\"}}"
rf_commit 'T all pkg::suite new_name run
F all pkg::suite new_name' 'Break the renamed test

Why: the head check must follow the rename.'
rf_run "$rf_base"
rf_expect_violation 'renamed test failing at HEAD'
rf_finish

rf_start ambiguous_or_unmatched_rename_cannot_cover_a_new_test
rf_repo rename_ambiguous 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite first_new run
T all pkg::suite second_new run' 'Rename one test twice

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite first_new — split
Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite second_new — split
Why: one old test cannot become two.'
rf_run "$rf_base"
rf_expect_violation 'ambiguous rename'
rf_repo rename_unmatched 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite old_name run
T all pkg::suite brand_new run' 'Claim a rename from a missing test

Audit: test-removed tests/suite.rs — pkg::suite never_existed — rename to pkg::suite brand_new — invented
Why: the old identity was never compiled.'
rf_run "$rf_base"
rf_expect_violation 'unmatched old identity'
rf_repo rename_old_kept 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite old_name run
T all pkg::suite brand_new run' 'Claim a rename while the old test stays

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite brand_new — not really a rename
Why: the old identity is still compiled.'
rf_run "$rf_base"
rf_expect_violation 'old identity still present'
rf_repo rename_blank_reason 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite new_name run' 'Rename without a reason

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name —
Why: the rename reason is blank.'
rf_run "$rf_base"
rf_expect_violation 'blank rename reason'
rf_repo rename_wrong_path 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite new_name run' 'Rename naming an unchanged path

Audit: test-removed tests/unchanged.rs — pkg::suite old_name — rename to pkg::suite new_name — clearer name
Why: the declared path did not change.'
rf_run "$rf_base"
rf_expect_violation 'rename naming an unchanged path'
rf_finish

rf_start declared_filter_change_makes_an_existing_test_runnable_without_red
rf_repo availability_ok 'T all pkg::suite returning run'
rf_commit 'T all pkg::suite returning filtered' 'Filter a test on the base branch

Why: the base branch hid it for a while.'
rf_base=$rf_last
rf_commit 'T all pkg::suite returning run' 'Run the filtered test again

Why: availability pkg::suite returning — the default filter no longer excludes it
Why: the test should run in every gate.'
rf_run "$rf_base"
rf_expect_pass 'availability with a base witness'
rf_repo availability_undeclared 'T all pkg::suite returning run'
rf_commit 'T all pkg::suite returning filtered' 'Filter a test on the base branch

Why: the base branch hid it for a while.'
rf_base=$rf_last
rf_commit 'T all pkg::suite returning run' 'Run the filtered test again

Why: the test should run in every gate.'
rf_run "$rf_base"
rf_expect_violation 'undeclared availability'
rf_finish

rf_start availability_cannot_excuse_a_new_identity
rf_repo availability_new ''
rf_commit 'T all pkg::suite brand_new run' 'Add a test declared as available

Why: availability pkg::suite brand_new — the filter no longer excludes it
Why: a new test is not an availability change.'
rf_run "$rf_base"
rf_expect_violation 'availability for a new test'
rf_finish

rf_availability_matrix() {
	for rf_os in Linux Windows macOS; do
		: >"$rf_fake/calls.log"
		rf_run_os "$rf_os" "$rf_base"
		rf_expect_pass "$rf_os availability run"
		rf_value='not compiled'
		if [ "$rf_os" = Windows ] && [ "$1" = pass ]; then
			rf_value=pass
		elif grep -Fxq -e 'arg run' "$rf_fake/calls.log"; then
			rf_note "$rf_os ran a test absent from its compiled inventory"
		fi
		rf_expect_report "$rf_os availability report" "{\"head\":\"$rf_last\",\"os\":\"$rf_os\",\"results\":{\"$rf_availability_intro pkg::suite returning\":\"$rf_value\"}}"
		case $rf_os in
		Linux) rf_linux=$rf_report ;;
		Windows) rf_windows=$rf_report ;;
		macOS) rf_macos=$rf_report ;;
		esac
	done
	rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
}

rf_start availability_for_a_test_that_is_not_compiled_is_rejected
rf_repo availability_absent ''
rf_commit '' 'Declare availability for a test that nobody compiles

Why: availability pkg::suite returning — the test is claimed to return
Why: all three inventories are empty.'
rf_availability_intro=$rf_last
rf_commit '' 'Advance HEAD with the same empty inventories

Why: the report must use the introduction revision as its key.'
rf_availability_matrix 'not compiled'
rf_expect_violation 'availability absent on all runners'
rf_expect_stderr 'availability absent on all runners' 'pkg::suite returning'
rf_finish

rf_windows_availability() {
	rf_repo "$1" 'T Windows pkg::suite returning run'
	rf_commit 'T Windows pkg::suite returning filtered' 'Filter a test on the base branch

Why: the Windows test used to run.'
	rf_base=$rf_last
	rf_commit 'T Windows pkg::suite returning run' 'Restore the test on Windows

Why: availability pkg::suite returning — the default filter no longer excludes it
Why: this test compiles on Windows only.'
}

rf_start availability_for_a_windows_only_test_passes_the_combined_check
rf_windows_availability availability_windows
rf_availability_intro=$rf_last
rf_commit 'T Windows pkg::suite returning run' 'Advance HEAD with the same Windows inventory

Why: the report must preserve the original introduction revision.'
rf_availability_matrix pass
rf_expect_pass 'availability applicable on Windows alone'
rf_finish

rf_start availability_still_requires_a_runnable_test_at_head
for rf_head_state in missing filtered; do
	rf_windows_availability "availability_head_$rf_head_state"
	rf_head_listing=
	if [ "$rf_head_state" = filtered ]; then
		rf_head_listing='T Windows pkg::suite returning filtered'
	fi
	rf_commit "$rf_head_listing" 'Make the test unavailable again

Why: the availability evidence must hold through HEAD.'
	rf_run_os Windows "$rf_base"
	rf_expect_violation "availability test $rf_head_state at HEAD"
	rf_expect_stderr "availability test $rf_head_state at HEAD" 'pkg::suite returning'
done
rf_finish

rf_start availability_for_an_already_runnable_test_fails_on_every_runner
rf_repo availability_already_runnable 'T all pkg::suite returning run'
rf_commit 'T all pkg::suite returning run' 'Declare availability without a transition

Why: availability pkg::suite returning — claim it became runnable
Why: the test was already runnable on all runners.'
for rf_os in Linux Windows macOS; do
	rf_run_os "$rf_os" "$rf_base"
	rf_expect_violation "$rf_os availability without a transition"
	rf_expect_stderr "$rf_os availability without a transition" 'pkg::suite returning'
done
rf_finish

rf_start filtered_rename_becomes_runnable_with_base_witness_and_no_removal_finding
rf_repo filtered_rename 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite old_name filtered' 'Filter a test on the base branch

Why: the base branch hid it for a while.'
rf_base=$rf_last
rf_commit 'T all pkg::suite new_name run' 'Rename the filtered test and run it again

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name — the name now says what it checks
Why: availability pkg::suite new_name — the default filter no longer excludes it
Why: the test should run under its clearer name.'
rf_run "$rf_base"
rf_expect_pass 'filtered rename with a witness'
rf_repo filtered_rename_no_availability 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite old_name filtered' 'Filter a test on the base branch

Why: the base branch hid it for a while.'
rf_base=$rf_last
rf_commit 'T all pkg::suite new_name run' 'Rename the filtered test and run it again

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name — the name now says what it checks
Why: the availability declaration is missing.'
rf_run "$rf_base"
rf_expect_violation 'filtered rename without availability'
rf_finish

rf_start never_runnable_on_base_requires_red_even_after_rename
rf_repo never_runnable 'T all pkg::suite old_name filtered'
rf_commit 'T all pkg::suite new_name run' 'Rename the filtered test and run it

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name — the name now says what it checks
Why: availability pkg::suite new_name — the default filter no longer excludes it
Why: it never ran on the base branch.'
rf_run "$rf_base"
rf_expect_violation 'availability without a witness'
rf_repo never_runnable_red 'T all pkg::suite old_name filtered'
rf_commit 'T all pkg::suite new_name run
F all pkg::suite new_name' 'Rename the filtered test and mark it red

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name — the name now says what it checks
Red: pkg::suite new_name
Why: it never ran on the base branch.'
rf_commit 'T all pkg::suite new_name run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_pass 'renamed test with its own red marker'
rf_finish

rf_start pr_only_evidence_does_not_prove_base_availability
rf_repo pr_only 'T all pkg::suite late filtered'
rf_commit 'T all pkg::suite late run
F all pkg::suite late' 'Run the filtered test as red

Red: pkg::suite late
Why: the stub must fail it.'
rf_commit 'T all pkg::suite late run' 'Implement it

Why: the test now passes.'
rf_commit 'T all pkg::suite late filtered' 'Filter it again

Why: the pull request hides it.'
rf_commit 'T all pkg::suite late run' 'Run it again

Why: availability pkg::suite late — the filter no longer excludes it
Why: only the pull request ever ran it.'
rf_run "$rf_base"
rf_expect_violation 'availability witnessed only in the pull request'
rf_finish

rf_start one_red_does_not_cover_a_second_new_test
rf_repo one_red_two_tests ''
rf_commit 'T all pkg::suite marked run
T all pkg::suite second_unmarked run
F all pkg::suite marked
F all pkg::suite second_unmarked' 'Add two red tests with one marker

Red: pkg::suite marked
Why: the second test has no marker.'
rf_commit 'T all pkg::suite marked run
T all pkg::suite second_unmarked run' 'Implement both

Why: both tests now pass.'
rf_run "$rf_base"
rf_expect_violation 'second test without a marker'
rf_expect_stderr 'second test without a marker' second_unmarked
rf_repo wrong_marker ''
rf_commit 'T all pkg::suite actual run
F all pkg::suite actual' 'Add a red test marked under another name

Red: pkg::suite other_name
Why: the marker names a different test.'
rf_commit 'T all pkg::suite actual run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'marker on a different test'
rf_finish

rf_start later_marker_does_not_cover_the_introducing_commit
rf_repo later_marker ''
rf_commit 'T all pkg::suite introduced run
F all pkg::suite introduced' 'Add a red test without its marker

Why: the marker comes too late.'
rf_commit 'T all pkg::suite introduced run
F all pkg::suite introduced' 'Mark it red afterwards

Red: pkg::suite introduced
Why: a later marker cannot cover the introduction.'
rf_commit 'T all pkg::suite introduced run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'later marker'
rf_finish

rf_start declared_passing_control_passes_at_introduction_and_head
rf_repo control_ok ''
rf_commit 'T all pkg::suite red_case run
T all pkg::suite control_case run
F all pkg::suite red_case' 'Add a red test and a passing control

Red: pkg::suite red_case
Why: control pkg::suite control_case — the stub already handles the empty input
Why: the stub must fail the red case.'
rf_red=$rf_last
rf_commit 'T all pkg::suite red_case run
T all pkg::suite control_case run' 'Implement it

Why: both tests now pass.'
rf_run "$rf_base"
rf_expect_pass 'red plus control'
rf_read_report
for rf_entry in "\"$rf_red pkg::suite red_case\":\"pass\"" "\"$rf_red pkg::suite control_case\":\"pass\""; do
	case $rf_report in
	*"$rf_entry"*) ;;
	*) rf_note "report lacks $rf_entry: '$rf_report'" ;;
	esac
done
rf_repo control_fails_at_intro ''
rf_commit 'T all pkg::suite control_case run
F all pkg::suite control_case' 'Add a control that fails

Why: control pkg::suite control_case — it should pass against the stub
Why: the control must pass at introduction.'
rf_commit 'T all pkg::suite control_case run' 'Implement it

Why: the control now passes.'
rf_run "$rf_base"
rf_expect_violation 'control failing at introduction'
rf_repo control_fails_at_head ''
rf_commit 'T all pkg::suite control_case run' 'Add a control

Why: control pkg::suite control_case — it passes against the stub
Why: the control must keep passing.'
rf_commit 'T all pkg::suite control_case run
F all pkg::suite control_case' 'Break the control

Why: the head fails the control.'
rf_run "$rf_base"
rf_expect_violation 'control failing at HEAD'
rf_finish

rf_start blank_or_conflicting_control_fails
rf_index=0
for rf_declaration in 'Why: control pkg::suite control_case — ' 'Why: control pkg::suite control_case' 'Why: control pkg::suite control_case —
Red: pkg::suite control_case' 'Why: control pkg::suite control_case — it passes against the stub
Red: pkg::suite control_case' 'Why: control pkg::suite control_case — it passes against the stub
Why: control pkg::suite control_case — it passes against the stub'; do
	rf_index=$((rf_index + 1))
	rf_repo "control_bad_$rf_index" ''
	rf_commit 'T all pkg::suite control_case run' "Add a badly declared control

$rf_declaration
Why: the declaration is not usable."
	rf_run "$rf_base"
	rf_expect_violation "control declaration $rf_index"
done
rf_finish

rf_start every_selection_must_report_once_even_after_a_failure
rf_repo every_selection ''
rf_commit 'T all pkg::suite first_marked run
T all pkg::suite second_marked run
T all pkg::suite third_marked run
F all pkg::suite second_marked
F all pkg::suite third_marked' 'Add three red tests, one passing too early

Red: pkg::suite first_marked
Red: pkg::suite second_marked
Red: pkg::suite third_marked
Why: every selection must run after a failure.'
rf_red=$rf_last
rf_commit 'T all pkg::suite first_marked run
T all pkg::suite second_marked run
T all pkg::suite third_marked run' 'Implement them

Why: all three now pass.'
rf_head=$rf_last
rf_run "$rf_base"
rf_expect_violation 'first selection passes too early'
awk '
function flush() { if (have) print head "|" json "|" cwd "|" args }
$1 == "call" { flush(); have = 1; head = ""; json = ""; cwd = ""; args = ""; next }
$1 == "head" { head = substr($0, 6); next }
$1 == "json" { json = substr($0, 6); next }
$1 == "cwd" { cwd = substr($0, 5); next }
$1 == "arg" { args = args (args == "" ? "" : "|") substr($0, 5); next }
END { flush() }' "$rf_fake/calls.log" >"$rf_tmp/calls"
rf_red_cwd=
rf_head_cwd=
for rf_name in first_marked second_marked third_marked; do
	rf_line="|nextest|run|--locked|--workspace|--no-fail-fast|--retries|0|-E|binary_id(=pkg::suite) & test(=$rf_name)|--tool-config-file|CONFIG|--message-format|libtest-json-plus|--message-format-version|0.1|--color|never|--status-level|pass|--success-output|never|--failure-output|never"
	if ! rf_count=$(awk -F '|' -v OFS='|' -v h="$rf_red" -v want="$rf_line" '
		$1 == h && $2 == "1" && $14 ~ /^judge:(\/|[A-Za-z]:[\/\\])/ && $14 ~ /[\/\\]target[\/\\]red-first[\/\\]nextest\.toml$/ {
			$14 = "CONFIG"
			rest = substr($0, length($1) + length($2) + length($3) + 3)
			if (rest == want) n++
		}
		END { print n + 0 }' "$rf_tmp/calls"); then
		rf_note "cannot count the runs of $rf_name"
	elif [ "$rf_count" -ne 1 ]; then
		rf_note "$rf_name ran $rf_count times at its red commit with the exact command, expected 1"
	fi
done
if ! rf_red_cwd=$(awk -F '|' -v h="$rf_red" '$1 == h && $4 == "nextest" && $5 == "run" { print $3; exit }' "$rf_tmp/calls"); then
	rf_note 'cannot read the red working directory'
fi
if ! rf_head_cwd=$(awk -F '|' -v h="$rf_head" '$1 == h && $4 == "nextest" { print $3; exit }' "$rf_tmp/calls"); then
	rf_note 'cannot read the head working directory'
fi
if [ -z "$rf_red_cwd" ] || [ "$rf_red_cwd" = "$rf_head_cwd" ]; then
	rf_note "the red commit did not run in its own clone ('$rf_red_cwd' vs '$rf_head_cwd')"
fi
rf_repo duplicate_result ''
rf_commit 'T all pkg::suite reported_twice run
D all pkg::suite reported_twice' 'Add a red test reported twice

Red: pkg::suite reported_twice
Why: one selection must report exactly once.'
rf_commit 'T all pkg::suite reported_twice run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'duplicate terminal result'
rf_finish

rf_start exit_100_without_the_named_failure_is_not_red
for rf_mode in W M E; do
	rf_repo "exit_100_$rf_mode" ''
	rf_commit "T all pkg::suite named_case run
$rf_mode all pkg::suite named_case" 'Add a red test whose failure is not its own

Red: pkg::suite named_case
Why: only its own failure counts.'
	rf_commit 'T all pkg::suite named_case run' 'Implement it

Why: the test now passes.'
	rf_run "$rf_base"
	rf_expect_violation "exit 100 mode $rf_mode"
done
rf_finish

rf_start timeout_or_no_tests_is_not_red
for rf_mode in X N; do
	rf_repo "not_red_$rf_mode" ''
	rf_commit "T all pkg::suite slow_case run
$rf_mode all pkg::suite slow_case" 'Add a red test that times out or does not run

Red: pkg::suite slow_case
Why: a timeout or empty run is not a failure.'
	rf_commit 'T all pkg::suite slow_case run' 'Implement it

Why: the test now passes.'
	rf_run "$rf_base"
	rf_expect_violation "mode $rf_mode"
done
rf_finish

rf_start audit_and_red_first_share_listing_and_target_directory
rf_collect() {
	awk '$1 == "target" { print substr($0, 8) }' "$rf_fake/calls.log" >"$rf_tmp/raw-targets"
	sort -u "$rf_tmp/raw-targets" >"$rf_tmp/$1-targets"
	awk '
$1 == "call" { if (line != "") print line; line = ""; next }
$1 == "arg" { line = line (line == "" ? "" : " ") substr($0, 5) }
END { if (line != "") print line }' "$rf_fake/calls.log" >"$rf_tmp/raw-lists"
	sort -u "$rf_tmp/raw-lists" >"$rf_tmp/$1-lists"
}
rf_repo shared_listing ''
rf_commit 'T all pkg::suite shared_case run
F all pkg::suite shared_case' 'Add a red test

Red: pkg::suite shared_case
Why: the stub must fail it.'
rf_commit 'T all pkg::suite shared_case run' 'Implement it

Why: the test now passes.'
if (cd "$rf_dir" && PATH="$rf_fake:$PATH" sh "$rf_audit" "$rf_base") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
	rf_status=0
else
	rf_status=$?
fi
if [ "$rf_status" -eq 2 ]; then
	rf_note 'audit failed with exit 2'
fi
rf_collect audit
: >"$rf_fake/calls.log"
rf_run "$rf_base"
rf_expect_pass 'red-first after audit'
rf_collect red
rf_target_count=$(wc -l <"$rf_tmp/red-targets")
if [ "$rf_target_count" -ne 1 ]; then
	rf_note "red-first used $rf_target_count target directories, expected 1"
elif ! cmp -s "$rf_tmp/audit-targets" "$rf_tmp/red-targets"; then
	rf_note 'audit and red-first used different target directories'
elif ! rf_target=$(cat "$rf_tmp/red-targets"); then
	rf_note 'cannot read the target directory'
else
	case $rf_target in
	/*target* | [A-Za-z]:[/\\]*target*) ;;
	*) rf_note "the target directory '$rf_target' is not an absolute path under target" ;;
	esac
fi
for rf_list in 'nextest list --locked --workspace --message-format json' 'nextest list --locked --workspace --message-format json --ignore-default-filter --run-ignored all'; do
	if ! grep -Fxq -e "$rf_list" "$rf_tmp/red-lists"; then
		rf_note "red-first never ran '$rf_list'"
	elif ! grep -Fxq -e "$rf_list" "$rf_tmp/audit-lists"; then
		rf_note "audit never ran '$rf_list'"
	fi
done
rf_finish

rf_start malformed_markers_fail
rf_index=0
for rf_marker in 'Red: smoke' 'Red:  pkg::suite marked_case' 'Red: pkg::suite marked_case extra' 'Red: pkg::suite ' 'Red:pkg::suite marked_case'; do
	rf_index=$((rf_index + 1))
	rf_repo "malformed_$rf_index" ''
	rf_commit 'T all pkg::suite marked_case run
F all pkg::suite marked_case' "Add a red test with a malformed marker

Red: pkg::suite marked_case
$rf_marker
Why: malformed markers must fail."
	rf_commit 'T all pkg::suite marked_case run' 'Implement it

Why: the test now passes.'
	rf_run "$rf_base"
	rf_expect_violation "malformed marker $rf_index"
done
rf_repo duplicate_marker ''
rf_commit 'T all pkg::suite marked_case run
F all pkg::suite marked_case' 'Add a red test marked twice

Red: pkg::suite marked_case
Red: pkg::suite marked_case
Why: duplicate markers must fail.'
rf_commit 'T all pkg::suite marked_case run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'duplicate marker'
rf_finish

rf_start range_without_tests_or_markers_passes
rf_repo no_tests ''
rf_commit '' 'Change nothing testable

Why: the range has no tests or markers.'
rf_run "$rf_base"
rf_expect_pass 'range without tests'
rf_expect_report 'range without tests' "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{}}"
rf_base=$rf_last
rf_run "$rf_base"
rf_expect_pass 'empty range'
rf_finish

rf_start red_first_leaves_the_repository_unchanged
rf_repo unchanged ''
rf_commit 'T all pkg::suite kept_case run
F all pkg::suite kept_case' 'Add a red test

Red: pkg::suite kept_case
Why: the stub must fail it.'
rf_commit 'T all pkg::suite kept_case run' 'Implement it

Why: the test now passes.'
printf 'local edit\n' >>"$rf_dir/fake.cfg"
printf 'untracked\n' >"$rf_dir/untracked.txt"
rf_snapshot() {
	git -C "$rf_dir" status --porcelain=v1 -z --untracked-files=all >"$rf_tmp/snap-$1-status"
	cat "$rf_dir/.git/index" >"$rf_tmp/snap-$1-index"
	git -C "$rf_dir" for-each-ref >"$rf_tmp/snap-$1-refs"
	git -C "$rf_dir" config --local --list >"$rf_tmp/snap-$1-config"
	git -C "$rf_dir" symbolic-ref HEAD >"$rf_tmp/snap-$1-head"
	git -C "$rf_dir" rev-parse HEAD >>"$rf_tmp/snap-$1-head"
	git -C "$rf_dir" stash list >"$rf_tmp/snap-$1-stash"
	cat "$rf_dir/fake.cfg" "$rf_dir/untracked.txt" >"$rf_tmp/snap-$1-files"
}
rf_snapshot before
if (cd "$rf_dir" && GITHUB_OUTPUT=$rf_tmp/unchanged-ghout PATH="$rf_fake:$PATH" sh "$rf_script" "$rf_base") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
	rf_status=0
else
	rf_status=$?
fi
rf_snapshot after
for rf_part in status index refs config head stash files; do
	if ! cmp -s "$rf_tmp/snap-before-$rf_part" "$rf_tmp/snap-after-$rf_part"; then
		rf_note "the run changed the repository's $rf_part"
	fi
done
if [ "$rf_status" -eq 2 ]; then
	rf_note 'the run failed with exit 2'
fi
rf_finish

rf_start invalid_arguments_and_git_errors_exit_2
rf_repo invalid_arguments ''
rf_commit 'T all pkg::suite some_case run
F all pkg::suite some_case' 'Add a red test

Red: pkg::suite some_case
Why: the stub must fail it.'
rf_run
if [ "$rf_status" -ne 2 ]; then
	rf_note "no arguments: exit $rf_status, expected 2"
fi
rf_run "$rf_base" extra
if [ "$rf_status" -ne 2 ]; then
	rf_note "two arguments: exit $rf_status, expected 2"
fi
rf_run 0000000000000000000000000000000000000000
if [ "$rf_status" -ne 2 ]; then
	rf_note "unknown base: exit $rf_status, expected 2"
fi
rf_run no-such-revision
if [ "$rf_status" -ne 2 ]; then
	rf_note "bad revision: exit $rf_status, expected 2"
fi
rf_finish

rf_start wrong_exit_status_is_named
rf_repo wrong_exit_status ''
rf_commit 'T all pkg::suite odd_exit run
S all pkg::suite odd_exit' 'Add a red test whose run ends with another status

Red: pkg::suite odd_exit
Why: only a failed test run is red evidence.'
rf_commit 'T all pkg::suite odd_exit run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'red selection ending with 105'
if ! grep -F -e 'pkg::suite odd_exit' "$rf_tmp/err" >"$rf_tmp/named"; then
	rf_note 'no problem on stderr names the pair'
elif ! grep -Eq '(^|[^0-9a-f])105([^0-9a-f]|$)' "$rf_tmp/named"; then
	rf_note 'no problem line with the pair names exit status 105'
fi
rf_finish

rf_start git_failure_is_not_named_as_a_wrong_base
rf_repo broken_config ''
rf_commit '' 'Touch the fixture

Why: this is a valid revision range.'
git -C "$rf_dir" tag a-tree 'HEAD^{tree}'
for rf_wrong in no-such-revision a-tree; do
	rf_run "$rf_wrong"
	if [ "$rf_status" -ne 2 ]; then
		rf_note "$rf_wrong as base: exit $rf_status, expected 2"
	fi
	if grep -Fq -e 'git failed:' "$rf_tmp/err"; then
		rf_note "$rf_wrong was classified as a Git failure"
	fi
done
rf_lost=$(git -C "$rf_dir" commit-tree -p HEAD -m Lost 'HEAD^{tree}')
git -C "$rf_dir" branch lost-branch "$rf_lost"
git -C "$rf_dir" tag -a -m Lost lost-tag "$rf_lost"
rf_rest=${rf_lost#??}
rm -f -- "${rf_dir:?}/.git/objects/${rf_lost%"$rf_rest"}/$rf_rest"
for rf_missing in "$rf_lost" lost-branch lost-tag; do
	rf_run "$rf_missing"
	if [ "$rf_status" -ne 2 ]; then
		rf_note "missing object of $rf_missing: exit $rf_status, expected 2"
	fi
	rf_expect_stderr "missing object of $rf_missing" "git failed: rev-parse $rf_missing"
done
printf '\n[broken\n' >>"$rf_dir/.git/config"
rf_run "$rf_base"
if [ "$rf_status" -ne 2 ]; then
	rf_note "failing rev-parse: exit $rf_status, expected 2"
fi
rf_expect_stderr 'failing rev-parse' "git failed: rev-parse $rf_base"
rf_finish

rf_start missing_file_object_is_a_git_failure
rf_repo missing_object ''
rf_commit 'T all pkg::suite unmarked run' 'Add a test without a marker

Why: the marker is missing.'
rf_run "$rf_base"
rf_expect_violation 'control with every object'
rf_expect_stderr 'control with every object' 'pkg::suite unmarked'
for rf_revision in "$rf_last" "$rf_base"; do
	rf_lost=$(git -C "$rf_dir" rev-parse "$rf_revision:fake.cfg")
	rf_rest=${rf_lost#??}
	rf_object=${rf_dir:?}/.git/objects/${rf_lost%"$rf_rest"}/$rf_rest
	mv "$rf_object" "$rf_tmp/object"
	git -C "$rf_dir" rev-list --objects --all --missing=print >"$rf_tmp/objects"
	rf_missing=$(sed -n 's/^?//p' "$rf_tmp/objects")
	if [ "$rf_missing" != "$rf_lost" ]; then
		rf_note "missing objects are '$rf_missing', expected '$rf_lost'"
	fi
	rf_run "$rf_base"
	if [ "$rf_status" -ne 2 ]; then
		rf_note "without a file of $rf_revision: exit $rf_status, expected 2"
	fi
	rf_expect_stderr "without a file of $rf_revision" 'git failed: '
	if grep -Fq -e 'git failed: -' "$rf_tmp/err"; then
		rf_note "without a file of $rf_revision: an option is named as the Git operation"
	fi
	mv "$rf_tmp/object" "$rf_object"
done
rf_run "$rf_base"
rf_expect_violation 'control with the object back'
rf_finish

rf_start git_failure_while_listing_exits_2

rf_repo git_failure ''
rf_commit 'T all pkg::suite listed_case run
F all pkg::suite listed_case' 'Add a red test

Red: pkg::suite listed_case
Why: the stub must fail it.'
rf_commit 'T all pkg::suite listed_case run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_pass 'control with the real Git'
git -C "$rf_dir" config --local uploadpack.allowFilter junk
if git clone -q --no-checkout --shared "$rf_dir" "$rf_tmp/refused-clone" >"$rf_tmp/out" 2>"$rf_tmp/err"; then
	rf_note 'the setting did not stop git clone'
fi
if ! git -C "$rf_dir" merge-base "$rf_base" HEAD >"$rf_tmp/out" 2>"$rf_tmp/err"; then
	rf_note 'the setting stopped more than git clone'
fi
rf_run "$rf_base"
if [ "$rf_status" -ne 2 ]; then
	rf_note "failing clone: exit $rf_status, expected 2"
fi
rf_expect_stderr 'failing clone' 'git failed: clone'
if ! cat "$rf_tmp/out" "$rf_tmp/err" >"$rf_tmp/both"; then
	rf_note 'cannot read the output'
elif grep -Fq -e 'FAIL red-first' "$rf_tmp/both"; then
	rf_note "a Git failure printed a 'FAIL red-first' line"
fi
rf_finish

rf_start failed_listing_is_invalid_evidence
rf_repo failed_listing 'B all'
rf_commit 'T all pkg::suite some_case run
F all pkg::suite some_case' 'Add a red test

Red: pkg::suite some_case
Why: the base cannot be listed.'
rf_run "$rf_base"
rf_expect_violation 'base listing fails'
rf_finish

rf_start marker_text_is_never_evaluated_as_shell
rf_repo shell_text ''
rf_dollar=$(printf '\044')
rf_tick=$(printf '\140')
rf_ifs="$rf_dollar{IFS}"
rf_commit 'T all pkg::suite safe_case run
F all pkg::suite safe_case' "Add a red test and hostile markers

Red: pkg::suite safe_case
Red: pkg::suite $rf_dollar(touch${rf_ifs}evaluated_dollar)
Red: pkg::suite ${rf_tick}touch${rf_ifs}evaluated_tick$rf_tick
Red: pkg::suite x;touch${rf_ifs}evaluated_semicolon
Why: message text is data."
mkdir "$rf_tmp/hostile-tmp"
rf_commit 'T all pkg::suite safe_case run' 'Implement it

Why: the test now passes.'
if (cd "$rf_dir" && TMPDIR=$rf_tmp/hostile-tmp PATH="$rf_fake:$PATH" sh "$rf_script" "$rf_base") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
	rf_status=0
else
	rf_status=$?
fi
if [ "$rf_status" -eq 0 ]; then
	rf_note 'hostile markers passed'
fi
for rf_mark in evaluated_dollar evaluated_tick evaluated_semicolon; do
	find "$rf_tmp" -name "$rf_mark" >"$rf_tmp/found"
	if [ -s "$rf_tmp/found" ]; then
		rf_note "marker text ran as shell ($rf_mark)"
	fi
done
rf_finish

rf_start pinned_nextest_proves_two_reds_a_control_and_a_green_head
rf_real=yes
if ! command -v cargo >/dev/null 2>&1; then
	printf 'skip %s: cargo not on PATH\n' "$rf_case"
	rf_skipped=$((rf_skipped + 1))
	rf_real=
elif ! cargo nextest --version >/dev/null 2>&1; then
	printf 'skip %s: cargo nextest not available\n' "$rf_case"
	rf_skipped=$((rf_skipped + 1))
	rf_real=
elif [ -z "$rf_toolchain" ]; then
	printf 'skip %s: no active rustup toolchain for the project\n' "$rf_case"
	rf_skipped=$((rf_skipped + 1))
	rf_real=
fi
rf_real_repo() {
	rf_dir=$rf_tmp/$1
	mkdir -p "$rf_dir/src" "$rf_dir/tests"
	git -C "$rf_dir" init -q --template=
	git -C "$rf_dir" symbolic-ref HEAD refs/heads/main
	git -C "$rf_dir" config --local core.autocrlf false
	printf '/target\n' >"$rf_dir/.gitignore"
	printf '[package]\nname = "pkg"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n' >"$rf_dir/Cargo.toml"
	printf 'version = 4\n\n[[package]]\nname = "pkg"\nversion = "0.1.0"\n' >"$rf_dir/Cargo.lock"
	printf 'pub fn answer() -> u32 {\n    0\n}\n' >"$rf_dir/src/lib.rs"
	git -C "$rf_dir" add -A
	git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Start the crate' -m 'Why: the fixture needs a stub.'
	rf_base=$(git -C "$rf_dir" rev-parse HEAD)
	printf '#[test]\nfn red_one() {\n    assert_eq!(pkg::answer(), 42);\n}\n\n#[test]\nfn red_two() {\n    assert!(pkg::answer() > 40);\n}\n\n#[test]\nfn control() {\n    assert!(pkg::answer() < 100);\n}\n' >"$rf_dir/tests/suite.rs"
	printf '%s\n' "$2" >"$rf_dir/src/lib.rs"
	git -C "$rf_dir" add -A
	printf 'Add two red tests and a control\n\nRed: pkg::suite red_one\nRed: pkg::suite red_two\nWhy: control pkg::suite control \342\200\224 the stub already stays below the limit\nWhy: the stub must fail both red tests.\n' >"$rf_tmp/message"
	git -C "$rf_dir" -c commit.gpgsign=false commit -q --cleanup=verbatim -F "$rf_tmp/message"
	rf_red=$(git -C "$rf_dir" rev-parse HEAD)
	printf 'pub fn answer() -> u32 {\n    42\n}\n' >"$rf_dir/src/lib.rs"
	git -C "$rf_dir" add -A
	git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Implement the answer' -m 'Why: both red tests now pass.'
	rf_head=$(git -C "$rf_dir" rev-parse HEAD)
}
rf_real_run() {
	if (cd "$rf_dir" && RUSTUP_TOOLCHAIN=$rf_toolchain CARGO_NET_OFFLINE=true sh "$rf_script" "$rf_base") >"$rf_tmp/out" 2>"$rf_tmp/err"; then
		rf_status=0
	else
		rf_status=$?
	fi
}
if [ -n "$rf_real" ]; then
	rf_real_repo real_green 'pub fn answer() -> u32 {
    0
}'
	rf_real_run
	rf_expect_pass 'real red, control and green head'
	rf_read_report
	for rf_entry in "\"head\":\"$rf_head\"" "\"$rf_red pkg::suite red_one\":\"pass\"" "\"$rf_red pkg::suite red_two\":\"pass\"" "\"$rf_red pkg::suite control\":\"pass\""; do
		case $rf_report in
		*"$rf_entry"*) ;;
		*) rf_note "real report lacks $rf_entry: '$rf_report'" ;;
		esac
	done
	rf_finish
fi

rf_start pinned_nextest_broken_build_is_not_red
if [ -n "$rf_real" ]; then
	rf_real_repo real_broken 'pub fn answer() -> u32 {
    "not a number"
}'
	rf_real_run
	rf_expect_violation 'real broken build'
	rf_finish
else
	printf 'skip %s: cargo nextest not available\n' "$rf_case"
	rf_skipped=$((rf_skipped + 1))
fi

rf_real_single() {
	rf_dir=$rf_tmp/$1
	mkdir -p "$rf_dir/src" "$rf_dir/tests"
	git -C "$rf_dir" init -q --template=
	git -C "$rf_dir" symbolic-ref HEAD refs/heads/main
	git -C "$rf_dir" config --local core.autocrlf false
	printf '/target\n' >"$rf_dir/.gitignore"
	printf '[package]\nname = "pkg"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n' >"$rf_dir/Cargo.toml"
	printf 'version = 4\n\n[[package]]\nname = "pkg"\nversion = "0.1.0"\n' >"$rf_dir/Cargo.lock"
	printf 'pub fn answer() -> u32 {\n    0\n}\n' >"$rf_dir/src/lib.rs"
	if [ "$#" -eq 6 ]; then
		printf '%s\n' '#!/bin/sh' 'exec "$@"' >"$rf_dir/$6"
	fi
	git -C "$rf_dir" add -A
	if [ "$#" -eq 6 ]; then
		git -C "$rf_dir" update-index --chmod=+x -- "$6"
	fi
	git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Start the crate' -m 'Why: the fixture needs a stub.'
	rf_base=$(git -C "$rf_dir" rev-parse HEAD)
	printf '%s\n' "$2" >"$rf_dir/tests/suite.rs"
	if [ "$#" -ge 5 ]; then
		mkdir -p "$rf_dir/.config"
		printf '%s\n' "$5" >"$rf_dir/.config/nextest.toml"
	fi
	git -C "$rf_dir" add -A
	if [ "$#" -eq 6 ]; then
		git -C "$rf_dir" update-index --chmod=-x -- "$6"
	fi
	printf 'Add red tests\n\n%s\nWhy: the stub must fail them.\n' "$3" >"$rf_tmp/message"
	git -C "$rf_dir" -c commit.gpgsign=false commit -q --cleanup=verbatim -F "$rf_tmp/message"
	rf_red=$(git -C "$rf_dir" rev-parse HEAD)
	printf '%s\n' "$4" >"$rf_dir/tests/suite.rs"
	if [ "$#" -ge 5 ]; then
		git -C "$rf_dir" rm -q -- .config/nextest.toml
	fi
	git -C "$rf_dir" add -A
	git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Fix the tests' -m 'Why: the tests now pass.'
	rf_head=$(git -C "$rf_dir" rev-parse HEAD)
}
rf_need_real() {
	rf_real=yes
	if ! command -v cargo >/dev/null 2>&1; then
		printf 'skip %s: cargo not on PATH\n' "$rf_case"
		rf_skipped=$((rf_skipped + 1))
		rf_real=
	elif ! cargo nextest --version >/dev/null 2>&1; then
		printf 'skip %s: cargo nextest not available\n' "$rf_case"
		rf_skipped=$((rf_skipped + 1))
		rf_real=
	elif [ -z "$rf_toolchain" ]; then
		printf 'skip %s: no active rustup toolchain for the project\n' "$rf_case"
		rf_skipped=$((rf_skipped + 1))
		rf_real=
	fi
}

rf_start assertion_text_is_not_a_status
for rf_mode in K L; do
	rf_repo "assertion_text_$rf_mode" ''
	rf_commit "T all pkg::suite worded_case run
$rf_mode all pkg::suite worded_case" 'Add a red test whose failure text names statuses

Red: pkg::suite worded_case
Why: the words in the failure text are not statuses.'
	rf_red=$rf_last
	rf_commit 'T all pkg::suite worded_case run' 'Implement it

Why: the test now passes.'
	rf_run "$rf_base"
	rf_expect_pass "assertion text mode $rf_mode"
	rf_expect_report "assertion text mode $rf_mode" "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_red pkg::suite worded_case\":\"pass\"}}"
done
rf_need_real
if [ -n "$rf_real" ]; then
	rf_real_single real_assertion_text '#[test]
fn text_case() {
    panic!("timeout: abort cancel");
}

'\#'[test]
fn output_case() {
    println!("abort\ncancel\n   TIMEOUT [  1.000s] (1/1) pkg::suite output_case");
    eprintln!("timeout\nSIGABRT [  1.000s] (1/1) pkg::suite output_case");
    assert!(false);
}' 'Red: pkg::suite text_case
Red: pkg::suite output_case' '#[test]
fn text_case() {}

'\#'[test]
fn output_case() {}'
	rf_real_run
	rf_expect_pass 'real failing tests with status words in their text'
	rf_read_report
	for rf_entry in "\"$rf_red pkg::suite text_case\":\"pass\"" "\"$rf_red pkg::suite output_case\":\"pass\""; do
		case $rf_report in
		*"$rf_entry"*) ;;
		*) rf_note "real report lacks $rf_entry: '$rf_report'" ;;
		esac
	done
fi
rf_finish

rf_start aborted_test_is_not_red
for rf_mode in Q G H Y V Z; do
	rf_repo "not_red_status_$rf_mode" ''
	rf_commit "T all pkg::suite ended_case run
$rf_mode all pkg::suite ended_case" 'Add a red test that does not end normally

Red: pkg::suite ended_case
Why: only a normal failure is red evidence.'
	rf_commit 'T all pkg::suite ended_case run' 'Implement it

Why: the test now passes.'
	rf_run "$rf_base"
	rf_expect_violation "status mode $rf_mode"
	rf_expect_stderr "status mode $rf_mode" ended_case
done
rf_need_real
if [ -n "$rf_real" ]; then
	rf_real_single real_abort '#[test]
fn aborting_case() {
    std::process::abort();
}' 'Red: pkg::suite aborting_case' '#[test]
fn aborting_case() {}'
	rf_real_run
	rf_expect_violation 'real aborting test'
	rf_expect_stderr 'real aborting test' aborting_case
fi
rf_finish

rf_start test_that_cannot_start_or_exits_with_3_is_not_red
for rf_mode in 3 7 J; do
	rf_repo "junit_$rf_mode" ''
	rf_commit "T all pkg::suite ended_case run
$rf_mode all pkg::suite ended_case" 'Add a test without valid JUnit evidence

Red: pkg::suite ended_case
Why: the failed event alone does not prove a libtest failure.'
	rf_commit 'T all pkg::suite ended_case run' 'Implement it

Why: the test now passes.'
	rf_run "$rf_base"
	rf_expect_violation "JUnit mode $rf_mode"
	rf_expect_stderr "JUnit mode $rf_mode" 'pkg::suite ended_case'
done
rf_finish

rf_start a_junit_report_from_an_earlier_run_is_not_red_evidence
rf_repo stale_junit ''
rf_commit 'T all pkg::suite repeated run
F all pkg::suite repeated' 'Add a red test with fresh evidence

Red: pkg::suite repeated
Why: the first run produces a report.'
rf_commit 'T all pkg::suite repeated run
J all pkg::suite repeated' 'Extend the test without a fresh report

Red: pkg::suite repeated
Why: evidence from the previous revision cannot satisfy this run.'
rf_stale=$rf_last
rf_commit 'T all pkg::suite repeated run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_violation 'stale JUnit report for the same test'
rf_short "$rf_stale"
if ! grep -F -e "$rf_abbrev" "$rf_tmp/err" >"$rf_tmp/stale-errors" ||
	! grep -Fq -e 'pkg::suite repeated' "$rf_tmp/stale-errors"; then
	rf_note 'no error identifies the revision without fresh JUnit evidence'
fi
rf_finish

rf_start failed_libtest_with_leaked_handles_is_still_red
rf_repo junit_leak ''
rf_commit 'T all pkg::suite leak_case run
I all pkg::suite leak_case' 'Add a normally failing test with leaked handles

Red: pkg::suite leak_case
Why: the libtest failure still uses exit code 101.'
rf_red=$rf_last
rf_commit 'T all pkg::suite leak_case run' 'Implement it

Why: the test now passes.'
rf_run "$rf_base"
rf_expect_pass 'JUnit records exit 101 with leaked handles'
rf_expect_report 'leaked handles' "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_red pkg::suite leak_case\":\"pass\"}}"
rf_finish

rf_junit_identity() {
	rf_repo "junit_identity_$1" ''
	rf_commit "T all pkg::suite selected_case run
$1 all pkg::suite selected_case" 'Add a test with a JUnit report

Red: pkg::suite selected_case
Why: the report must identify the selected test and binary.'
	rf_red=$rf_last
	rf_commit 'T all pkg::suite selected_case run' 'Implement it

Why: the selected test now passes.'
	rf_run "$rf_base"
}

rf_start junit_failure_for_another_test_or_binary_is_not_red
for rf_mode in A 8; do
	rf_junit_identity "$rf_mode"
	rf_expect_violation "JUnit identity mode $rf_mode"
	rf_expect_stderr "JUnit identity mode $rf_mode" 'pkg::suite selected_case'
done
rf_finish

rf_start duplicate_selected_junit_testcases_are_not_red
rf_junit_identity 2
rf_expect_violation 'JUnit repeats the selected testcase'
rf_expect_stderr 'JUnit repeats the selected testcase' 'pkg::suite selected_case'
rf_finish

rf_start junit_setup_testcase_does_not_reject_the_selected_failure
rf_junit_identity C
rf_expect_pass 'JUnit includes an unrelated setup testcase'
rf_expect_report 'JUnit with setup' "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_red pkg::suite selected_case\":\"pass\"}}"
rf_finish

rf_start real_process_without_a_normal_test_failure_is_not_red
rf_real_single missing_program '#[test]
fn missing_program() {}' 'Red: pkg::suite missing_program' '#[test]
fn missing_program() {}' 'experimental = ["wrapper-scripts"]

[scripts.wrapper.missing]
command = { command-line = "missing-program", relative-to = "workspace-root" }

[[profile.default.scripts]]
filter = "test(=missing_program)"
run-wrapper = "missing"'
rf_real_run
rf_expect_violation 'test program cannot start'
rf_expect_stderr 'test program cannot start' 'pkg::suite missing_program'
rf_real_single without_execute_permission '#[test]
fn cannot_execute() {}' 'Red: pkg::suite cannot_execute' '#[test]
fn cannot_execute() {}' 'experimental = ["wrapper-scripts"]

[scripts.wrapper.non-executable]
command = { command-line = "run-test", relative-to = "workspace-root" }

[[profile.default.scripts]]
filter = "test(=cannot_execute)"
run-wrapper = "non-executable"' run-test
rf_real_run
rf_expect_violation 'test launcher has no execute permission'
rf_expect_stderr 'test launcher has no execute permission' 'pkg::suite cannot_execute'
rf_real_single process_exit_three '#[test]
fn exits_three() {
    println!(r#"<testsuites><testsuite name="pkg::suite"><testcase name="exits_three" classname="pkg::suite"><failure type="test failure with exit code 101"/></testcase></testsuite></testsuites>"#);
    std::process::exit(3);
}' 'Red: pkg::suite exits_three' '#[test]
fn exits_three() {}'
rf_real_run
rf_expect_violation 'test process exits with 3'
rf_expect_stderr 'test process exits with 3' 'pkg::suite exits_three'
rf_finish

rf_start ordinary_assertion_failure_is_red
rf_real_single assertion_red '#[test]
fn ordinary_failure() {
    assert_eq!(pkg::answer(), 1);
}' 'Red: pkg::suite ordinary_failure' '#[test]
fn ordinary_failure() {
    assert_eq!(pkg::answer(), 0);
}'
rf_real_run
rf_expect_pass 'ordinary assertion failure with a green head'
rf_expect_report 'ordinary assertion failure' "{\"head\":\"$rf_head\",\"os\":\"Linux\",\"results\":{\"$rf_red pkg::suite ordinary_failure\":\"pass\"}}"
rf_finish

rf_start repository_junit_path_cannot_supply_the_judge_report
rf_real_single redirected_junit '#[test]
fn redirected_case() {
    assert_eq!(pkg::answer(), 1);
}' 'Red: pkg::suite redirected_case' '#[test]
fn redirected_case() {
    assert_eq!(pkg::answer(), 0);
}' '[profile.default.junit]
path = "redirected.xml"'
rf_real_run
rf_expect_violation 'nextest writes JUnit to the repository path'
rf_expect_stderr 'nextest writes JUnit to the repository path' 'pkg::suite redirected_case'
rf_finish

rf_start setup_script_status_does_not_reject_a_red_test
rf_real_single setup_script '#[test]
fn setup_case() {
    assert_eq!(pkg::answer(), 1);
}' 'Red: pkg::suite setup_case' '#[test]
fn setup_case() {
    assert_eq!(pkg::answer(), 0);
}' 'experimental = ["setup-scripts"]

[scripts.setup.prepare]
command = ["rustc", "--version"]
capture-stdout = true
capture-stderr = true

[[profile.default.scripts]]
filter = "test(=setup_case)"
setup = "prepare"'
rf_real_run
rf_expect_pass 'ordinary assertion failure after a successful setup script'
rf_expect_report 'ordinary assertion failure after setup' "{\"head\":\"$rf_head\",\"os\":\"Linux\",\"results\":{\"$rf_red pkg::suite setup_case\":\"pass\"}}"
rf_finish

rf_start setup_script_output_does_not_reject_a_test
rf_need_real
if [ -n "$rf_real" ]; then
	rf_dir=$rf_tmp/setup_output
	mkdir -p "$rf_dir/src" "$rf_dir/tests" "$rf_dir/.config"
	git -C "$rf_dir" init -q --template=
	git -C "$rf_dir" symbolic-ref HEAD refs/heads/main
	git -C "$rf_dir" config --local core.autocrlf false
	printf '/target\n' >"$rf_dir/.gitignore"
	printf '[package]\nname = "pkg"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n' >"$rf_dir/Cargo.toml"
	printf 'version = 4\n\n[[package]]\nname = "pkg"\nversion = "0.1.0"\n' >"$rf_dir/Cargo.lock"
	printf 'pub fn answer() -> u32 {\n    0\n}\n' >"$rf_dir/src/lib.rs"
	cat >"$rf_dir/prepare.sh" <<'EOF'
printf 'preparing the database\n{"level":"info"}\ncaf\351\nno line end'
printf 'INFO [db] ready\nERROR [   0.005s] x\n' >&2
EOF
	printf '%s\n' 'experimental = ["setup-scripts"]' '' '[scripts.setup.prepare]' 'command = ["sh", "prepare.sh"]' '' '[[profile.default.scripts]]' 'filter = "all()"' 'setup = "prepare"' >"$rf_dir/.config/nextest.toml"
	git -C "$rf_dir" add -A
	git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Start the crate' -m 'Why: the fixture needs a stub.'
	rf_base=$(git -C "$rf_dir" rev-parse HEAD)
	printf '#[test]\nfn red_case() {\n    assert_eq!(pkg::answer(), 42);\n}\n\n#[test]\nfn control_case() {\n    assert!(pkg::answer() < 100);\n}\n' >"$rf_dir/tests/suite.rs"
	git -C "$rf_dir" add -A
	git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Add two tests' -m 'Red: pkg::suite red_case' -m 'Why: control pkg::suite control_case — the stub already stays below the limit' -m 'Why: the stub must fail the red test.'
	rf_red=$(git -C "$rf_dir" rev-parse HEAD)
	printf 'pub fn answer() -> u32 {\n    42\n}\n' >"$rf_dir/src/lib.rs"
	git -C "$rf_dir" add -A
	git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Implement the answer' -m 'Why: the red test now passes.'
	rf_real_run
	rf_expect_pass 'red test and control after a setup script that prints'
	rf_read_report
	for rf_entry in "\"$rf_red pkg::suite red_case\":\"pass\"" "\"$rf_red pkg::suite control_case\":\"pass\""; do
		case $rf_report in
		*"$rf_entry"*) ;;
		*) rf_note "real report lacks $rf_entry: '$rf_report'" ;;
		esac
	done
fi
rf_finish

rf_start failing_setup_script_is_not_red
rf_need_real
if [ -n "$rf_real" ]; then
	rf_real_single failing_setup '#[test]
fn setup_case() {
    assert_eq!(pkg::answer(), 1);
}' 'Red: pkg::suite setup_case' '#[test]
fn setup_case() {
    assert_eq!(pkg::answer(), 0);
}' 'experimental = ["setup-scripts"]

[scripts.setup.prepare]
command = ["rustc", "--no-such-option"]

[[profile.default.scripts]]
filter = "test(=setup_case)"
setup = "prepare"'
	rf_real_run
	rf_expect_violation 'the setup script fails'
	if ! grep -F -e 'pkg::suite setup_case' "$rf_tmp/err" >"$rf_tmp/named"; then
		rf_note 'no problem on stderr names the pair'
	elif ! grep -Eq '(^|[^0-9a-f])105([^0-9a-f]|$)' "$rf_tmp/named"; then
		rf_note 'no problem line with the pair names exit status 105'
	fi
fi
rf_finish

rf_start control_for_a_test_that_is_new_on_one_system_passes_the_matrix
rf_dir=$rf_tmp/cross_os_control
mkdir -p "$rf_dir/src" "$rf_dir/tests"
git -C "$rf_dir" init -q --template=
git -C "$rf_dir" config --local core.autocrlf false
printf '/target\n' >"$rf_dir/.gitignore"
printf '[package]\nname = "pkg"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n' >"$rf_dir/Cargo.toml"
printf 'version = 4\n\n[[package]]\nname = "pkg"\nversion = "0.1.0"\n' >"$rf_dir/Cargo.lock"
printf 'pub fn answer() -> u32 { 42 }\n' >"$rf_dir/src/lib.rs"
cat >"$rf_dir/build.rs" <<'EOF'
fn main() {
    println!("cargo:rerun-if-env-changed=RUNNER_OS");
    println!("cargo:rustc-check-cfg=cfg(matrix_macos)");
    if std::env::var("RUNNER_OS").as_deref() == Ok("macOS") {
        println!("cargo:rustc-cfg=matrix_macos");
    }
}
EOF
cat >"$rf_dir/tests/suite.rs" <<'EOF'
#[cfg(not(matrix_macos))]
#[test]
fn cross_os_control() {
    assert_eq!(pkg::answer(), 42);
}
EOF
git -C "$rf_dir" add -A
git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Start with the control on Linux and Windows' -m 'Why: the base has platform-limited coverage.'
rf_base=$(git -C "$rf_dir" rev-parse HEAD)
sed '1d' "$rf_dir/tests/suite.rs" >"$rf_tmp/expanded-suite.rs"
mv -- "$rf_tmp/expanded-suite.rs" "$rf_dir/tests/suite.rs"
git -C "$rf_dir" add -- tests/suite.rs
git -C "$rf_dir" -c commit.gpgsign=false commit -q -m 'Enable the same test on macOS' -m 'Why: control pkg::suite cross_os_control — the existing answer is also correct on macOS' -m 'Why: expand coverage to all runners.'
rf_head=$(git -C "$rf_dir" rev-parse HEAD)
rf_key="$rf_head pkg::suite cross_os_control"
rf_own_os=$RUNNER_OS
for rf_os in Linux Windows macOS; do
	rm -f -- "$rf_dir/target/red-first/report.json"
	RUNNER_OS=$rf_os
	rf_real_run
	RUNNER_OS=$rf_own_os
	rf_expect_pass "$rf_os cross-system control"
	rf_outcome=existing
	if [ "$rf_os" = macOS ]; then
		rf_outcome=pass
	fi
	rf_expect_report "$rf_os cross-system control" "{\"head\":\"$rf_head\",\"os\":\"$rf_os\",\"results\":{\"$rf_key\":\"$rf_outcome\"}}"
	if [ "$rf_status" -ne 0 ]; then
		rf_report=
	fi
	case $rf_os in
	Linux) rf_linux=$rf_report ;;
	Windows) rf_windows=$rf_report ;;
	macOS) rf_macos=$rf_report ;;
	esac
done
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
rf_expect_pass 'combined cross-system control'
rf_finish

rf_start control_for_a_test_that_is_new_nowhere_fails_the_matrix
rf_listing='T Linux pkg::suite old_control run
T macOS pkg::suite old_control run'
rf_repo nowhere_new "$rf_listing"
rf_commit "$rf_listing" 'Declare an unchanged control

Why: control pkg::suite old_control — the original answer still passes
Why: check whether the declaration adds coverage.'
rf_key="$rf_last pkg::suite old_control"
rf_linux="{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_key\":\"existing\"}}"
rf_windows="{\"head\":\"$rf_last\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"not compiled\"}}"
rf_macos="{\"head\":\"$rf_last\",\"os\":\"macOS\",\"results\":{\"$rf_key\":\"existing\"}}"
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
rf_expect_violation 'no runner reports a new control'
rf_expect_stderr 'no runner reports a new control' "$rf_key"
rf_macos="{\"head\":\"$rf_last\",\"os\":\"macOS\",\"results\":{\"$rf_key\":\"pass\"}}"
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
rf_expect_pass 'the same matrix with a new control on macOS'
rf_finish

rf_start existing_control_must_still_pass_at_introduction_and_head
for rf_revision in introduction head; do
	rf_repo "existing_control_$rf_revision" 'T Linux pkg::suite old_control run'
	rf_intro_listing='T all pkg::suite old_control run'
	rf_head_listing=$rf_intro_listing
	rf_failure='F Linux pkg::suite old_control'
	if [ "$rf_revision" = introduction ]; then
		rf_intro_listing="$rf_intro_listing
$rf_failure"
	else
		rf_head_listing="$rf_head_listing
$rf_failure"
	fi
	rf_commit "$rf_intro_listing" 'Enable the existing control on more systems

Why: control pkg::suite old_control — the same behaviour should hold everywhere
Why: expand test coverage.'
	rf_intro=$rf_last
	rf_commit "$rf_head_listing" 'Advance to a distinct head

Why: verify the result at both revisions.'
	rf_run "$rf_base"
	rf_expect_violation "existing control failing at $rf_revision"
	if [ "$rf_revision" = introduction ]; then
		rf_expect_stderr 'existing control failing at introduction' "$rf_intro invalid introduction pkg::suite old_control"
	else
		rf_expect_stderr 'existing control failing at HEAD' "$rf_last invalid head $rf_intro pkg::suite old_control"
	fi
	rf_expect_stderr "existing control failing at $rf_revision" 'FAIL red-first: 1 problems'
done
rf_finish

rf_start control_for_a_test_that_was_ignored_before_is_rejected
rf_repo ignored_control 'T Linux pkg::suite ignored_control ignored'
rf_commit 'T all pkg::suite ignored_control run' 'Enable the ignored test

Why: control pkg::suite ignored_control — it now passes on all runners
Why: exercise the previously ignored test.'
rf_run "$rf_base"
rf_expect_violation 'a compiled but ignored test declared as a control'
rf_expect_stderr 'a compiled but ignored test declared as a control' "$rf_last missing Red: or invalid classification pkg::suite ignored_control"
rf_finish

rf_start renamed_control_that_was_runnable_before_is_existing
rf_repo renamed_control 'T all pkg::suite old_name run'
rf_commit 'T all pkg::suite new_name run' 'Rename a test and declare it as a control

Audit: test-removed tests/suite.rs — pkg::suite old_name — rename to pkg::suite new_name — the name now says what it checks
Why: control pkg::suite new_name — it passed under its old name
Why: clearer test names.'
rf_key="$rf_last pkg::suite new_name"
for rf_os in Linux Windows macOS; do
	rf_run_os "$rf_os" "$rf_base"
	rf_expect_pass "$rf_os renamed control"
	rf_expect_report "$rf_os renamed control" "{\"head\":\"$rf_last\",\"os\":\"$rf_os\",\"results\":{\"$rf_key\":\"existing\"}}"
	case $rf_os in
	Linux) rf_linux=$rf_report ;;
	Windows) rf_windows=$rf_report ;;
	macOS) rf_macos=$rf_report ;;
	esac
done
rf_combine "$rf_linux" "$rf_windows" "$rf_macos"
rf_expect_violation 'a renamed control that is new nowhere'
rf_expect_stderr 'a renamed control that is new nowhere' "$rf_key"
rf_finish

rf_start control_for_a_test_that_is_hidden_at_its_commit_is_rejected
for rf_state in ignored filtered; do
	rf_repo "hidden_control_$rf_state" 'T all pkg::suite kept_control run'
	rf_commit "T all pkg::suite kept_control $rf_state" 'Hide a test and declare it as a control

Why: control pkg::suite kept_control — it passed before this change
Why: check a control that cannot run.'
	rf_intro=$rf_last
	rf_commit 'T all pkg::suite kept_control run' 'Run the test again

Why: availability pkg::suite kept_control — nothing hides it any more
Why: only the earlier commit hides the test.'
	rf_run "$rf_base"
	rf_expect_violation "control that is $rf_state at its commit"
	rf_short "$rf_intro"
	if ! grep -F -e "$rf_abbrev" "$rf_tmp/err" >"$rf_tmp/hidden" ||
		! grep -F -e 'pkg::suite kept_control' "$rf_tmp/hidden" >"$rf_tmp/hidden-pair" ||
		! grep -Fq -e 'not runnable' "$rf_tmp/hidden-pair"; then
		rf_note "control that is $rf_state at its commit: no problem says that the pair is not runnable there"
	fi
done
rf_finish

rf_existing_in_one_report() {
	for rf_old_os in Linux Windows macOS; do
		rf_linux=pass
		rf_windows=pass
		rf_macos=pass
		case $rf_old_os in
		Linux) rf_linux=existing ;;
		Windows) rf_windows=existing ;;
		macOS) rf_macos=existing ;;
		esac
		rf_combine "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_key\":\"$rf_linux\"}}" \
			"{\"head\":\"$rf_last\",\"os\":\"Windows\",\"results\":{\"$rf_key\":\"$rf_windows\"}}" \
			"{\"head\":\"$rf_last\",\"os\":\"macOS\",\"results\":{\"$rf_key\":\"$rf_macos\"}}"
		rf_expect_violation "an existing outcome for $1 on $rf_old_os"
		rf_expect_stderr "an existing outcome for $1 on $rf_old_os" "$rf_key"
	done
}

rf_start red_marker_is_never_reported_as_existing
rf_repo existing_red 'T all pkg::suite regression run'
rf_commit 'T all pkg::suite regression run
F all pkg::suite regression' 'Extend a test to cover a regression

Red: pkg::suite regression
Why: the new assertion exposes the bug.'
rf_intro=$rf_last
rf_commit 'T all pkg::suite regression run' 'Fix the regression

Why: the extended test now passes.'
rf_key="$rf_intro pkg::suite regression"
rf_run "$rf_base"
rf_expect_pass 'red evidence from an existing test'
rf_expect_report 'a red marker on an existing test' "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_key\":\"pass\"}}"
rf_existing_in_one_report 'a red marker'
rf_repo existing_availability 'T all pkg::suite returning run'
rf_commit 'T all pkg::suite returning filtered' 'Filter a test on the base branch

Why: the base branch hid it for a while.'
rf_base=$rf_last
rf_commit 'T all pkg::suite returning run' 'Run the filtered test again

Why: availability pkg::suite returning — the default filter no longer excludes it
Why: the test should run in every gate.'
rf_key="$rf_last pkg::suite returning"
rf_run "$rf_base"
rf_expect_pass 'availability with a base witness'
rf_expect_report 'an availability declaration' "{\"head\":\"$rf_last\",\"os\":\"Linux\",\"results\":{\"$rf_key\":\"pass\"}}"
rf_existing_in_one_report 'an availability declaration'
rf_finish

printf 'red-first: %s failed, %s skipped\n' "$rf_failed" "$rf_skipped"
if [ "$rf_failed" -ne 0 ]; then
	exit 1
fi
