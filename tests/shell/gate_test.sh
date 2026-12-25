set -eu
export LC_ALL=C

runner_dir=$(dirname -- "$0")
repo=$(CDPATH='' cd -- "$runner_dir/../.." && pwd)
: "${CARGO_HOME:=$HOME/.cargo}" "${RUSTUP_HOME:=$HOME/.rustup}"
export CARGO_HOME RUSTUP_HOME
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
passed=0
failed=0
skipped=0

fail() {
	printf '%s\n' "$1"
	exit 1
}

fixture() {
	export HOME="$case_dir/home"
	export XDG_CONFIG_HOME="$HOME/.config"
	unset SHELLCHECK_OPTS
	mkdir -p "$HOME/project" || fail 'cannot create fixture project'
	cd "$HOME/project" || fail 'cannot enter fixture project'
	git init -q --template= || fail 'git init failed'
}

track() {
	git -c core.autocrlf=false add -- "$@" || fail 'git add failed'
}

fake_tools() {
	mkdir "$case_dir/bin" || fail 'cannot create fake tool directory'
	cat >"$case_dir/bin/cargo" <<'FAKE' || fail 'cannot write fake tool'
#!/bin/sh
set -eu
printf '%s\n' "${0##*/}" "$@" >>"$record"
cat "$tool_stdout"
cat "$tool_stderr" >&2
exit "$tool_status"
FAKE
	cp "$case_dir/bin/cargo" "$case_dir/bin/shellcheck" || fail 'cannot copy shellcheck fake'
	cp "$case_dir/bin/cargo" "$case_dir/bin/shfmt" || fail 'cannot copy shfmt fake'
	cp "$case_dir/bin/cargo" "$case_dir/bin/actionlint" || fail 'cannot copy actionlint fake'
	chmod +x "$case_dir/bin/cargo" "$case_dir/bin/shellcheck" "$case_dir/bin/shfmt" "$case_dir/bin/actionlint" ||
		fail 'cannot make fake tools executable'
	export PATH="$case_dir/bin:$PATH"
	export record="$case_dir/args" tool_stdout="$case_dir/tool.out" tool_stderr="$case_dir/tool.err"
	export tool_status=0
	: >"$tool_stdout" || fail 'cannot initialize fake stdout'
	: >"$tool_stderr" || fail 'cannot initialize fake stderr'
}

run_gate() {
	status=0
	sh "$repo/scripts/gate.sh" "$@" >"$case_dir/stdout" 2>"$case_dir/stderr" || status=$?
}

same() {
	cmp -s "$1" "$2" || fail "$3"
}

assert_pass() {
	[ "$status" -eq 0 ] || fail "expected exit 0, got $status"
	printf 'pass %s\n' "$1" >"$case_dir/expected.out" || fail 'cannot write expected stdout'
	same "$case_dir/expected.out" "$case_dir/stdout" 'stdout differs from the pass line'
	[ ! -s "$case_dir/stderr" ] || fail 'expected empty stderr'
}

assert_failure() {
	[ "$status" -eq 1 ] || fail "expected exit 1, got $status"
	[ ! -s "$case_dir/stdout" ] || fail 'expected empty stdout'
	printf 'FAIL %s: last 40 lines of target/gate/%s.log\n' "$1" "$1" >"$case_dir/expected.err" ||
		fail 'cannot write expected failure header'
	cat "$2" >>"$case_dir/expected.err" || fail 'cannot write expected failure body'
	same "$case_dir/expected.err" "$case_dir/stderr" 'stderr differs from the failure header and expected tail'
}

shell_files() {
	mkdir -p scripts tests/shell .githooks other || fail 'cannot create shell fixture directories'
	for path in '.githooks/pre-commit' 'scripts/z space.sh' scripts/a.sh tests/x.sh \
		scripts/data.txt tests/shell/ignore.txt other/ignore.sh root.sh scripts/untracked.sh; do
		printf ':\n' >"$path" || fail 'cannot write shell fixture'
	done
	track tests/x.sh 'scripts/z space.sh' .githooks/pre-commit scripts/a.sh \
		scripts/data.txt tests/shell/ignore.txt other/ignore.sh root.sh
}

shell_command() {
	check=$1
	shift
	fake_tools
	shell_files
	printf '%s\n' "$check" "$@" .githooks/pre-commit scripts/a.sh scripts/data.txt 'scripts/z space.sh' \
		>"$case_dir/expected.args" || fail 'cannot write expected arguments'
	run_gate "$check"
	assert_pass "$check"
	same "$case_dir/expected.args" "$record" 'tool name, flags, or tracked file arguments differ'
	same "$tool_stdout" "target/gate/$check.log" 'expected an empty log'
}

shellcheck_uses_exact_command_and_tracked_files() {
	shell_command shellcheck --norc -s sh -P SCRIPTDIR \
		-o check-set-e-suppressed,check-extra-masked-returns,deprecate-which
}

shfmt_uses_exact_command_and_tracked_files() {
	shell_command shfmt -ln posix -i 0 -d
}

cargo_command() {
	check=$1
	fake_tools
	printf '%s\n' cargo "$@" >"$case_dir/expected.args" || fail 'cannot write expected arguments'
	run_gate "$check"
	assert_pass "$check"
	same "$case_dir/expected.args" "$record" 'cargo arguments differ'
	same "$tool_stdout" "target/gate/$check.log" 'expected an empty log'
}

deny_uses_exact_command() {
	cargo_command deny --locked check -D warnings
}

fmt_uses_exact_command() {
	cargo_command fmt --all --check
}

clippy_uses_exact_command() {
	cargo_command clippy --locked --workspace --all-targets -- -D warnings
}

nextest_uses_exact_command() {
	cargo_command nextest run --locked --workspace
}

pass_logs_both_streams_and_overwrites_previous_log() {
	fake_tools
	printf 'first stdout\nfirst stderr\n' >"$case_dir/first" || fail 'cannot write first expected log'
	printf 'first stdout\n' >"$tool_stdout" || fail 'cannot write first tool stdout'
	printf 'first stderr\n' >"$tool_stderr" || fail 'cannot write first tool stderr'
	run_gate fmt
	[ -s "$record" ] || fail 'fake cargo did not run'
	assert_pass fmt
	same "$case_dir/first" target/gate/fmt.log 'first log differs'
	rm -- "$record" || fail 'cannot clear first tool invocation'

	printf 'second stdout\nsecond stderr\n' >"$case_dir/second" || fail 'cannot write second expected log'
	printf 'second stdout\n' >"$tool_stdout" || fail 'cannot write second tool stdout'
	printf 'second stderr\n' >"$tool_stderr" || fail 'cannot write second tool stderr'
	run_gate fmt
	[ -s "$record" ] || fail 'fake cargo did not run'
	assert_pass fmt
	same "$case_dir/second" target/gate/fmt.log 'second log differs or was appended'
}

failure_logs_all_output_and_prints_exactly_the_last_40_lines() {
	fake_tools
	tool_status=7
	line=1
	while [ "$line" -le 47 ]; do
		if [ "$line" -le 30 ]; then
			stream=$tool_stdout
		else
			stream=$tool_stderr
		fi
		printf 'tool line %02d\n' "$line" >>"$stream" || fail 'cannot write tool output'
		line=$((line + 1))
	done
	cat "$tool_stdout" "$tool_stderr" >"$case_dir/full" || fail 'cannot write expected log'
	sed -n '8,47p' "$case_dir/full" >"$case_dir/tail" || fail 'cannot write expected tail'
	run_gate clippy
	[ -s "$record" ] || fail 'fake cargo did not run'
	assert_failure clippy "$case_dir/tail"
	same "$case_dir/full" target/gate/clippy.log 'full log differs'
}

invalid_invocation() {
	message=$1
	shift
	fake_tools
	run_gate "$@"
	[ "$status" -eq 2 ] || fail "expected exit 2, got $status"
	[ ! -s "$case_dir/stdout" ] || fail 'expected empty stdout'
	printf '%s\n' "$message" >"$case_dir/expected.err" || fail 'cannot write expected stderr'
	same "$case_dir/expected.err" "$case_dir/stderr" 'invocation error differs'
	[ ! -e target/gate ] || fail 'unexpected gate log directory'
	[ ! -e "$record" ] || fail 'unexpected tool invocation'
}

rejects_unknown_check_name() {
	invalid_invocation "gate: unknown check 'unknown check'" 'unknown check'
}

rejects_empty_check_name() {
	invalid_invocation "gate: unknown check ''" ''
}

rejects_missing_check_name() {
	invalid_invocation 'gate: expected one check name'
}

rejects_extra_arguments() {
	invalid_invocation 'gate: expected one check name' fmt extra
}

git_failure() {
	check=$1
	diagnostic=$2
	run_gate "$check"
	[ "$status" -eq 1 ] || fail "expected exit 1, got $status"
	[ ! -s "$case_dir/stdout" ] || fail 'expected empty stdout'
	log=target/gate/$check.log
	grep -E "$diagnostic" "$log" >/dev/null 2>&1 || fail 'log lacks the expected file discovery diagnostic'
	tail -n 40 "$log" >"$case_dir/tail" || fail 'cannot read log tail'
	assert_failure "$check" "$case_dir/tail"
	[ ! -e "$record" ] || fail 'tool ran without a valid file list'
}

fails_when_git_ls_files_fails() {
	fake_tools
	shell_files
	cat >"$case_dir/bin/git" <<'FAKE' || fail 'cannot write failing git fake'
#!/bin/sh
set -eu
case "$*" in
"ls-files -z -- scripts .githooks")
	printf '%s\n' "$@" >"$ls_files_args"
	exit 23
	;;
esac
exit 0
FAKE
	chmod +x "$case_dir/bin/git" || fail 'cannot make failing git fake executable'
	export ls_files_args="$case_dir/git.args"
	git_failure shellcheck 'git ls-files failed'
	printf '%s\n' ls-files -z -- scripts .githooks >"$case_dir/expected.git" ||
		fail 'cannot write expected git arguments'
	same "$case_dir/expected.git" "$ls_files_args" 'git arguments differ'
}

fails_when_git_ls_files_is_empty() {
	fake_tools
	git_failure shfmt 'no shell files'
}

real_fixture() {
	mkdir scripts || fail 'cannot create fixture directory'
	printf '%s\n' "$@" >scripts/check.sh || fail 'cannot write fixture script'
	track scripts/check.sh
}

shellcheck_control_files() {
	control_status=0
	shellcheck -s sh -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which "$@" \
		>"$case_dir/control" 2>&1 || control_status=$?
}

shellcheck_control() {
	shellcheck_control_files "$@" scripts/check.sh
}

assert_real_failure() {
	check=$1
	run_gate "$check"
	same "$case_dir/control" "target/gate/$check.log" 'log differs from real tool output'
	tail -n 40 "$case_dir/control" >"$case_dir/tail" || fail 'cannot read real tool output tail'
	assert_failure "$check" "$case_dir/tail"
}

shellcheck_ignores_a_planted_rc_file() {
	real_fixture "printf '%s\\n' \$1"
	shellcheck_control -P SCRIPTDIR
	[ "$control_status" -eq 1 ] || fail 'ShellCheck without rc did not flag the fixture'
	grep -F SC2086 "$case_dir/control" >/dev/null || fail 'baseline diagnostic lacks SC2086'
	printf 'disable=SC2086\n' >.shellcheckrc || fail 'cannot plant shellcheck rc'
	shellcheck_control -P SCRIPTDIR
	[ "$control_status" -eq 0 ] && [ ! -s "$case_dir/control" ] ||
		fail 'ShellCheck without --norc did not honor the planted rc'
	shellcheck_control --norc -P SCRIPTDIR
	[ "$control_status" -eq 1 ] || fail 'ShellCheck with --norc did not flag the fixture'
	grep -F SC2086 "$case_dir/control" >/dev/null || fail 'explicit diagnostic lacks SC2086'
	assert_real_failure shellcheck
}

shellcheck_follows_a_source_next_to_the_script() {
	mkdir scripts || fail 'cannot create fixture directory'
	printf '%s\n' ". \"\${0%/*}/lib.sh\"" 'greet world' >scripts/main.sh || fail 'cannot write main script'
	printf '%s\n' 'greet() {' "printf '%s\\n' \"\$1\"" '}' >scripts/lib.sh || fail 'cannot write library script'
	track scripts/main.sh scripts/lib.sh

	shellcheck_control_files --norc scripts/lib.sh scripts/main.sh
	[ "$control_status" -eq 1 ] || fail 'ShellCheck without -P SCRIPTDIR did not fail'
	grep -F SC1091 "$case_dir/control" >/dev/null || fail 'control diagnostic lacks SC1091'
	shellcheck_control_files --norc -P SCRIPTDIR scripts/lib.sh scripts/main.sh
	[ "$control_status" -eq 0 ] && [ ! -s "$case_dir/control" ] ||
		fail 'ShellCheck with -P SCRIPTDIR did not accept the fixture'
	run_gate shellcheck
	assert_pass shellcheck
	same "$case_dir/control" target/gate/shellcheck.log 'gate log differs from the empty control'

	printf '%s\n' 'greet() {' "printf '%s\\n' \$1" '}' >scripts/lib.sh || fail 'cannot plant library issue'
	shellcheck_control_files --norc -P SCRIPTDIR scripts/lib.sh scripts/main.sh
	[ "$control_status" -eq 1 ] || fail 'ShellCheck did not flag the library issue'
	grep -F 'scripts/lib.sh line 2:' "$case_dir/control" >/dev/null || fail 'control diagnostic lacks the library location'
	grep -F SC2086 "$case_dir/control" >/dev/null || fail 'control diagnostic lacks SC2086'
	assert_real_failure shellcheck
}

shfmt_diff_control() {
	control_status=0
	shfmt "$@" -d scripts/check.sh >"$case_dir/control" 2>"$case_dir/control.err" || control_status=$?
	[ ! -s "$case_dir/control.err" ] || fail 'shfmt control wrote unexpected stderr'
}

assert_indent_diff() {
	[ "$control_status" -eq 1 ] || fail "shfmt control did not report a diff with $1 EditorConfig"
	grep -Fx '+  :' "$case_dir/control" >/dev/null ||
		fail "shfmt diff lacks the two-space indent from $1 EditorConfig"
}

shfmt_result_is_unchanged_by_a_planted_editorconfig() {
	tab=$(printf '\t') || fail 'cannot create fixture indentation'
	real_fixture 'if true; then' "${tab}:" 'fi'
	shfmt_diff_control
	[ "$control_status" -eq 0 ] && [ ! -s "$case_dir/control" ] ||
		fail 'shfmt baseline control did not accept the fixture'
	run_gate shfmt
	assert_pass shfmt
	same "$case_dir/control" target/gate/shfmt.log 'baseline log differs from the empty control'
	cp target/gate/shfmt.log "$case_dir/baseline.log" || fail 'cannot save baseline log'

	printf '%s\n' 'root = true' '[*.sh]' 'indent_style = space' 'indent_size = 2' >.editorconfig ||
		fail 'cannot plant project EditorConfig'
	shfmt_diff_control
	assert_indent_diff project
	run_gate shfmt
	assert_pass shfmt
	same "$case_dir/baseline.log" target/gate/shfmt.log 'project EditorConfig changed the gate log'

	mv .editorconfig "$HOME/.editorconfig" || fail 'cannot plant home EditorConfig'
	shfmt_diff_control
	assert_indent_diff home
	run_gate shfmt
	assert_pass shfmt
	same "$case_dir/baseline.log" target/gate/shfmt.log 'home EditorConfig changed the gate log'
}

shellcheck_check_fails_naming_the_check_on_a_planted_error() {
	real_fixture 'if true; then'
	shellcheck_control --norc -P SCRIPTDIR
	[ "$control_status" -eq 1 ] || fail 'ShellCheck control did not fail on the syntax error'
	grep -F 'error):' "$case_dir/control" >/dev/null || fail 'ShellCheck control lacks an error diagnostic'
	assert_real_failure shellcheck
}

shfmt_check_fails_naming_the_check_on_a_planted_formatting_difference() {
	real_fixture 'if true; then' '  :' 'fi'
	shfmt_diff_control -ln posix -i 0
	[ "$control_status" -eq 1 ] || fail 'shfmt control did not report a formatting difference'
	tab=$(printf '\t') || fail 'cannot create expected indentation'
	grep -Fx "+${tab}:" "$case_dir/control" >/dev/null || fail 'shfmt control lacks the expected diff'
	assert_real_failure shfmt
}

actionlint_uses_exact_command_and_tracked_workflows() {
	fake_tools
	mkdir -p .github/workflows other || fail 'cannot create workflow directories'
	for path in .github/workflows/a.yml '.github/workflows/z space.yaml' \
		.github/workflows/untracked.yml .github/ignore.yml other/ignore.yml; do
		: >"$path" || fail 'cannot write workflow fixture'
	done
	track '.github/workflows/z space.yaml' .github/workflows/a.yml .github/ignore.yml other/ignore.yml
	printf '%s\n' actionlint -no-color .github/workflows/a.yml '.github/workflows/z space.yaml' \
		>"$case_dir/expected.args" || fail 'cannot write expected arguments'
	run_gate actionlint
	assert_pass actionlint
	same "$case_dir/expected.args" "$record" 'actionlint flags or tracked workflow arguments differ'
	same "$tool_stdout" target/gate/actionlint.log 'expected an empty actionlint log'
}

actionlint_fails_with_no_tracked_workflows() {
	fake_tools
	git_failure actionlint 'no workflow files'
}

actionlint_fails_when_git_ls_files_fails() {
	fake_tools
	cat >"$case_dir/bin/git" <<'FAKE' || fail 'cannot write failing git fake'
#!/bin/sh
set -eu
printf '%s\n' "$@" >"$ls_files_args"
exit 23
FAKE
	chmod +x "$case_dir/bin/git" || fail 'cannot make failing git fake executable'
	export ls_files_args="$case_dir/git.args"
	git_failure actionlint 'git ls-files failed'
	printf '%s\n' ls-files -z -- .github/workflows >"$case_dir/expected.git" ||
		fail 'cannot write expected git arguments'
	same "$case_dir/expected.git" "$ls_files_args" 'git arguments differ'
}

test_files() {
	real_fixture ':'
	mkdir -p tests/shell tests/proof tests/other || fail 'cannot create test directories'
	for path in 'tests/proof/a space.sh' tests/shell/z.sh tests/shell/ignore.spec.md \
		tests/proof/ignore.txt tests/other/ignore.sh tests/x.sh tests/shell/untracked.sh; do
		printf ':\n' >"$path" || fail 'cannot write test fixture'
	done
	track tests/shell/z.sh 'tests/proof/a space.sh' tests/shell/ignore.spec.md \
		tests/proof/ignore.txt tests/other/ignore.sh tests/x.sh
}

fake_test_output() {
	cat >"$case_dir/bin/$1" <<'FAKE' || fail 'cannot write test lint fake'
#!/bin/sh
set -eu
printf '%s\n' "${0##*/}" "$@" >>"$record"
case " $* " in
*" -f gcc "*|*" -l "*)
	cat "$test_stdout"
	cat "$test_stderr" >&2
	exit "$test_status"
	;;
esac
cat "$tool_stdout"
cat "$tool_stderr" >&2
exit "$tool_status"
FAKE
	export test_stdout="$case_dir/test.out" test_stderr="$case_dir/test.err" test_status=0
	: >"$test_stdout" || fail 'cannot initialize test stdout'
	: >"$test_stderr" || fail 'cannot initialize test stderr'
}

assert_test_failure() {
	[ "$status" -eq 1 ] || fail "expected exit 1, got $status"
	[ ! -s "$case_dir/stdout" ] || fail 'expected empty stdout'
	printf 'FAIL %s: tests lint: %s findings (for the Tester)\n' "$1" "$2" \
		>>"$case_dir/expected.err" || fail 'cannot write expected test count'
	same "$case_dir/expected.err" "$case_dir/stderr" 'stderr differs from expected failure lines'
}

shellcheck_tests_use_exact_command_and_count_output() {
	fake_tools
	test_files
	fake_test_output shellcheck
	printf '%s\n' 'private stdout marker' '' >"$test_stdout" || fail 'cannot write test stdout'
	printf '%s\n' '' 'private stderr marker' >"$test_stderr" || fail 'cannot write test stderr'
	flags='check-set-e-suppressed,check-extra-masked-returns,deprecate-which'
	printf '%s\n' shellcheck --norc -s sh -P SCRIPTDIR -o "$flags" scripts/check.sh \
		shellcheck --norc -s sh -P SCRIPTDIR -o "$flags" -f gcc 'tests/proof/a space.sh' tests/shell/z.sh \
		>"$case_dir/expected.args" || fail 'cannot write expected arguments'
	run_gate shellcheck
	assert_test_failure shellcheck 2
	same "$case_dir/expected.args" "$record" 'shellcheck main or test invocation differs'
	cat "$test_stdout" "$test_stderr" >"$case_dir/expected.log" || fail 'cannot write expected test log'
	same "$case_dir/expected.log" target/gate/shellcheck-tests.log 'combined test log differs'
	same "$tool_stdout" target/gate/shellcheck.log 'main log should be empty'
}

shfmt_tests_run_after_a_failing_main_check() {
	fake_tools
	test_files
	fake_test_output shfmt
	tool_status=7
	test_status=8
	printf 'main failure\n' >"$tool_stderr" || fail 'cannot write main stderr'
	printf '%s\n' shfmt -ln posix -i 0 -d scripts/check.sh \
		shfmt -ln posix -i 0 -l 'tests/proof/a space.sh' tests/shell/z.sh \
		>"$case_dir/expected.args" || fail 'cannot write expected arguments'
	printf 'FAIL shfmt: last 40 lines of target/gate/shfmt.log\nmain failure\n' \
		>"$case_dir/expected.err" || fail 'cannot write expected main failure'
	run_gate shfmt
	assert_test_failure shfmt 0
	same "$case_dir/expected.args" "$record" 'shfmt main or test invocation differs'
	same "$test_stdout" target/gate/shfmt-tests.log 'test log should be empty'
}

test_lint_overwrites_its_log_and_skips_an_empty_file_list() {
	fake_tools
	test_files
	fake_test_output shfmt
	printf '%s\n' stale >"$test_stdout" || fail 'cannot write first test output'
	run_gate shfmt
	assert_test_failure shfmt 1
	same "$test_stdout" target/gate/shfmt-tests.log 'first test log differs'
	git rm --cached -q -- 'tests/proof/a space.sh' tests/shell/z.sh || fail 'cannot untrack tests'
	rm -- "$record" || fail 'cannot clear tool invocations'
	run_gate shfmt
	assert_pass shfmt
	printf '%s\n' shfmt -ln posix -i 0 -d scripts/check.sh \
		>"$case_dir/expected.args" || fail 'cannot write expected arguments'
	same "$case_dir/expected.args" "$record" 'tool ran for an empty test file list'
	same "$tool_stdout" target/gate/shfmt-tests.log 'empty test list did not clear the test log'
}

formatter_test_finding() {
	fake_tools
	test_files
	fake_test_output shfmt
	case $1 in
	lf) printf '%s\n' tests/shell/z.sh >"$test_stdout" ;;
	no-lf) printf '%s' tests/shell/z.sh >"$test_stdout" ;;
	esac || fail 'cannot write formatter output'
	run_gate shfmt
	assert_test_failure shfmt 1
	same "$test_stdout" target/gate/shfmt-tests.log 'test log differs from the formatter output'
}

test_lint_counts_a_formatter_finding_ending_in_lf() {
	formatter_test_finding lf
}

test_lint_counts_a_final_formatter_finding_without_lf() {
	formatter_test_finding no-lf
}

test_lint_passes_empty_output_from_a_formatter_exiting_zero() {
	fake_tools
	test_files
	fake_test_output shfmt
	printf '%s\n' shfmt -ln posix -i 0 -d scripts/check.sh \
		shfmt -ln posix -i 0 -l 'tests/proof/a space.sh' tests/shell/z.sh \
		>"$case_dir/expected.args" || fail 'cannot write expected arguments'
	run_gate shfmt
	assert_pass shfmt
	same "$case_dir/expected.args" "$record" 'formatter did not run on the test files'
	[ -f target/gate/shfmt-tests.log ] && [ ! -s target/gate/shfmt-tests.log ] ||
		fail 'expected an empty test log'
}

test_lint_fails_when_git_ls_files_fails() {
	fake_tools
	real_fixture ':'
	cat >"$case_dir/bin/git" <<'FAKE' || fail 'cannot write failing git fake'
#!/bin/sh
set -eu
case "$*" in
"ls-files -z -- scripts .githooks")
	printf '%s\000' scripts/check.sh
	;;
"ls-files -- scripts .githooks")
	printf '%s\n' scripts/check.sh
	;;
"ls-files -z -- tests/shell/*.sh tests/proof/*.sh"|"ls-files -- tests/shell/*.sh tests/proof/*.sh")
	exit 23
	;;
*)
	exit 24
	;;
esac
FAKE
	chmod +x "$case_dir/bin/git" || fail 'cannot make failing git fake executable'
	run_gate shfmt
	assert_test_failure shfmt 1
	printf '%s\n' shfmt -ln posix -i 0 -d scripts/check.sh \
		>"$case_dir/expected.args" || fail 'cannot write expected arguments'
	same "$case_dir/expected.args" "$record" 'tool ran after test file discovery failed'
	grep -F 'git ls-files failed' target/gate/shfmt-tests.log >/dev/null ||
		fail 'test log lacks the file discovery diagnostic'
}

actionlint_check_fails_naming_the_check_on_a_planted_workflow_error() {
	mkdir -p .github/workflows || fail 'cannot create workflow directory'
	workflow=.github/workflows/check.yml
	printf '%s\n' 'on: push' 'jobs:' '  check:' '    runs-on: ubuntu-latest' \
		'    steps:' '      - run: ":"' >"$workflow" || fail 'cannot write valid workflow'
	track "$workflow"
	actionlint -no-color "$workflow" >"$case_dir/valid.log" 2>&1 || fail 'actionlint control rejected the valid workflow'
	[ ! -s "$case_dir/valid.log" ] || fail 'valid workflow should produce an empty log'
	cp "$workflow" "$case_dir/valid.yml" || fail 'cannot save valid workflow'
	printf '%s\n' '    unknown_key: true' >>"$workflow" || fail 'cannot plant workflow error'
	control_status=0
	actionlint -no-color "$workflow" >"$case_dir/control" 2>&1 || control_status=$?
	[ "$control_status" -ne 0 ] || fail 'actionlint control accepted the planted workflow error'
	grep -F unknown_key "$case_dir/control" >/dev/null || fail 'control did not identify the unknown key'
	assert_real_failure actionlint
	cp "$case_dir/valid.yml" "$workflow" || fail 'cannot restore valid workflow'
	run_gate actionlint
	assert_pass actionlint
	same "$case_dir/valid.log" target/gate/actionlint.log 'valid workflow log differs from control'
}

tests_lint_counts_real_findings_without_showing_them() {
	real_fixture ':'
	mkdir -p tests/shell || fail 'cannot create test directory'
	printf '%s\n' "printf '%s\\n' private_test_marker \$1" >tests/shell/x_test.sh ||
		fail 'cannot write test with planted finding'
	track tests/shell/x_test.sh
	shellcheck_control_files --norc -P SCRIPTDIR -f gcc tests/shell/x_test.sh
	[ "$control_status" -eq 1 ] || fail 'ShellCheck control did not flag the test fixture'
	printf '1\n' >"$case_dir/expected.count" || fail 'cannot write expected finding count'
	awk 'NF { count++ } END { print count+0 }' "$case_dir/control" >"$case_dir/count" ||
		fail 'cannot count control findings'
	same "$case_dir/expected.count" "$case_dir/count" 'control did not report exactly one finding'
	grep -F SC2086 "$case_dir/control" >/dev/null || fail 'control lacks the expected finding'
	run_gate shellcheck
	assert_test_failure shellcheck 1
	same "$case_dir/control" target/gate/shellcheck-tests.log 'test log differs from ShellCheck control'
	[ -f target/gate/shellcheck.log ] && [ ! -s target/gate/shellcheck.log ] ||
		fail 'clean main script should produce an empty log'
}

special_file_names_reach_the_tools_unquoted() {
	fake_tools
	mkdir -p scripts tests/shell .github/workflows || fail 'cannot create fixture directories'
	for path in scripts/café.sh tests/shell/café_test.sh .github/workflows/café.yml; do
		printf ':\n' >"$path" || fail 'cannot write non-ASCII fixture'
	done
	track scripts/café.sh tests/shell/café_test.sh .github/workflows/café.yml

	tab=$(printf '\t') || fail 'cannot create tab character'
	printf '%s\n' scripts/café.sh >"$case_dir/shell.paths" || fail 'cannot record required shell path'
	unavailable=''
	for path in "scripts/a${tab}b.sh" 'scripts/b"c.sh' 'scripts/d\e.sh'; do
		if (printf ':\n' >"$path") 2>"$case_dir/probe.err"; then
			printf '%s\000' "$path" >"$case_dir/probe.expected" || fail 'cannot write expected probe path'
			git ls-files --others -z -- scripts >"$case_dir/probe.actual" || fail 'cannot list probe path'
			[ -s "$case_dir/probe.actual" ] || fail 'created probe file missing from Git listing'
			if cmp -s "$case_dir/probe.expected" "$case_dir/probe.actual"; then
				git -c core.autocrlf=false --literal-pathspecs add -- "$path" || fail 'cannot track special shell path'
				printf '%s\n' "$path" >>"$case_dir/shell.paths" || fail 'cannot record special shell path'
				continue
			else
				[ "$?" -eq 1 ] || fail 'cannot compare probe paths'
			fi
			rm -- "$path" || fail 'cannot remove remapped probe file'
		else
			[ ! -e "$path" ] || fail 'cannot write an existing special shell path'
			printf ':\n' >scripts/control.sh || fail 'cannot create a control file in the same directory'
			rm -- scripts/control.sh || fail 'cannot remove the control file'
		fi
		case "$path" in
		*"$tab"*) character=tab ;;
		*'"'*) character='double quote' ;;
		*) character=backslash ;;
		esac
		unavailable="${unavailable:+$unavailable, }$character"
	done
	sort "$case_dir/shell.paths" >"$case_dir/shell.sorted" || fail 'cannot sort expected shell paths'

	flags='check-set-e-suppressed,check-extra-masked-returns,deprecate-which'
	{
		printf '%s\n' shellcheck --norc -s sh -P SCRIPTDIR -o "$flags" &&
			cat "$case_dir/shell.sorted" &&
			printf '%s\n' shellcheck --norc -s sh -P SCRIPTDIR -o "$flags" -f gcc tests/shell/café_test.sh &&
			printf '%s\n' shfmt -ln posix -i 0 -d &&
			cat "$case_dir/shell.sorted" &&
			printf '%s\n' shfmt -ln posix -i 0 -l tests/shell/café_test.sh \
				actionlint -no-color .github/workflows/café.yml
	} >"$case_dir/expected.args" || fail 'cannot write expected arguments'
	for check in shellcheck shfmt actionlint; do
		run_gate "$check"
		assert_pass "$check"
	done
	same "$case_dir/expected.args" "$record" 'special file names differ from the tracked paths'
	if [ -n "$unavailable" ]; then
		printf 'cannot create filenames containing: %s\n' "$unavailable" >"$case_dir/skip" ||
			fail 'cannot record skipped filename checks'
	fi
}

real_shellcheck_lints_a_test_file_with_a_non_ascii_name() {
	mkdir -p scripts tests/shell || fail 'cannot create fixture directories'
	for path in scripts/café.sh tests/shell/café_test.sh; do
		printf ':\n' >"$path" || fail 'cannot write non-ASCII fixture'
	done
	track scripts/café.sh tests/shell/café_test.sh
	run_gate shellcheck
	assert_pass shellcheck
	for log in target/gate/shellcheck.log target/gate/shellcheck-tests.log; do
		[ -f "$log" ] && [ ! -s "$log" ] || fail 'expected an empty ShellCheck log'
	done
}

listed_args() {
	flags='check-set-e-suppressed,check-extra-masked-returns,deprecate-which'
	printf '%s\n' shellcheck --norc -s sh -P SCRIPTDIR -o "$flags" .githooks/pre-commit "$@" \
		shellcheck --norc -s sh -P SCRIPTDIR -o "$flags" -f gcc tests/proof/p.sh tests/shell/sub/deep.sh tests/shell/z.sh \
		shfmt -ln posix -i 0 -d .githooks/pre-commit "$@" \
		shfmt -ln posix -i 0 -l tests/proof/p.sh tests/shell/sub/deep.sh tests/shell/z.sh \
		actionlint -no-color .github/workflows/a.yml
}

run_all_lists() {
	: >"$record" || fail 'cannot clear tool invocations'
	for check in shellcheck shfmt actionlint; do
		run_gate "$check"
		assert_pass "$check"
	done
}

plain_lists() {
	{
		git ls-files -z -- scripts .githooks &&
			printf 'tests\n' &&
			git ls-files -z -- 'tests/shell/*.sh' 'tests/proof/*.sh' &&
			printf 'workflows\n' &&
			git ls-files -z -- .github/workflows
	} >"$1" || fail 'plain git ls-files failed'
}

same_or_show() {
	if ! cmp -s "$1" "$2"; then
		got=$(tr '\n' ' ' <"$2") || fail "$3; cannot read what it got"
		fail "$3; got: $got"
	fi
}

git_variables_do_not_change_the_file_lists() {
	mkdir "$case_dir/other" || fail 'cannot create the other project'
	(
		cd "$case_dir/other" || exit 1
		git init -q --template= || exit 1
		mkdir -p scripts tests/shell .github/workflows || exit 1
		for path in scripts/other.sh tests/shell/other.sh .github/workflows/other.yml; do
			printf ':\n' >"$path" || exit 1
		done
		git -c core.autocrlf=false add -- scripts tests .github || exit 1
	) || fail 'cannot fill the other project'
	fake_tools
	mkdir -p scripts tests/shell/sub tests/proof .github/workflows .githooks || fail 'cannot create fixture directories'
	for path in .githooks/pre-commit scripts/a.sh tests/shell/z.sh tests/shell/sub/deep.sh tests/proof/p.sh \
		.github/workflows/a.yml; do
		printf ':\n' >"$path" || fail 'cannot write fixture file'
	done
	track .githooks scripts tests .github
	blob=$(git -c core.autocrlf=false hash-object -w scripts/a.sh) || fail 'cannot write fixture blob'
	git update-index --add --cacheinfo "100644,$blob,SCRIPTS/upper.sh" || fail 'cannot index the upper-case path'

	listed_args scripts/a.sh >"$case_dir/expected.args"
	run_all_lists
	same_or_show "$case_dir/expected.args" "$record" 'file lists differ without any Git variable'
	plain_lists "$case_dir/plain"
	for variable in GIT_LITERAL_PATHSPECS=1 GIT_NOGLOB_PATHSPECS=1 GIT_GLOB_PATHSPECS=1 GIT_ICASE_PATHSPECS=1 \
		"GIT_DIR=$case_dir/other/.git"; do
		export "${variable?}"
		plain_lists "$case_dir/changed"
		if cmp -s "$case_dir/plain" "$case_dir/changed"; then
			fail "${variable%%=*} does not change a plain git ls-files"
		fi
		run_all_lists
		unset "${variable%%=*}"
		same_or_show "$case_dir/expected.args" "$record" "${variable%%=*} changed a file list"
	done

	cp .git/index "$case_dir/index" || fail 'cannot copy the index'
	printf ':\n' >scripts/staged.sh || fail 'cannot write the staged script'
	GIT_INDEX_FILE="$case_dir/index" git -c core.autocrlf=false -c core.ignorecase=false add -- scripts/staged.sh ||
		fail 'cannot stage into the other index'
	printf '%s\n' scripts/a.sh >"$case_dir/usual.list" || fail 'cannot write the usual listing'
	printf '%s\n' scripts/a.sh scripts/staged.sh >"$case_dir/other.list" || fail 'cannot write the other listing'
	git ls-files -- scripts >"$case_dir/listed" || fail 'cannot list the usual index'
	same_or_show "$case_dir/usual.list" "$case_dir/listed" 'the usual index of the fixture is wrong'
	GIT_INDEX_FILE="$case_dir/index" git ls-files -- scripts >"$case_dir/listed" || fail 'cannot list the other index'
	same_or_show "$case_dir/other.list" "$case_dir/listed" 'the other index of the fixture is wrong'
	run_all_lists
	same_or_show "$case_dir/expected.args" "$record" 'a script of another index was listed without GIT_INDEX_FILE'
	listed_args scripts/a.sh scripts/staged.sh >"$case_dir/staged.args"
	export GIT_INDEX_FILE="$case_dir/index"
	run_all_lists
	same_or_show "$case_dir/staged.args" "$record" 'GIT_INDEX_FILE did not name the listed index'
	export GIT_LITERAL_PATHSPECS=1
	run_all_lists
	same_or_show "$case_dir/staged.args" "$record" 'GIT_LITERAL_PATHSPECS with GIT_INDEX_FILE changed a file list'
	unset GIT_INDEX_FILE GIT_LITERAL_PATHSPECS

	fake_test_output shellcheck
	fake_test_output shfmt
	printf '%s\n' 'tests/shell/z.sh: fixture finding' >"$test_stdout" || fail 'cannot write test finding'
	for variable in GIT_LITERAL_PATHSPECS GIT_NOGLOB_PATHSPECS; do
		export "$variable=1"
		for check in shellcheck shfmt; do
			: >"$case_dir/expected.err" || fail 'cannot clear expected stderr'
			run_gate "$check"
			assert_test_failure "$check" 1
			same_or_show "$test_stdout" "target/gate/$check-tests.log" "$variable changed the findings"
		done
		unset "$variable"
	done
}

assert_refused() {
	first=$(sed -n '1p' "$case_dir/stderr") || fail 'cannot read stderr'
	[ "$status" -eq 1 ] || fail "expected exit 1, got $status; stderr starts: $first"
	[ ! -s "$case_dir/stdout" ] || fail 'expected empty stdout'
	printf '%s\n' "$@" >"$case_dir/expected.err" || fail 'cannot write expected stderr'
	same_or_show "$case_dir/expected.err" "$case_dir/stderr" 'stderr differs from the expected messages'
}

rust_project() {
	unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR CARGO_BUILD_BUILD_DIR CARGO_ENCODED_RUSTFLAGS RUSTFLAGS \
		RUSTUP_TOOLCHAIN CLIPPY_CONF_DIR CLIPPY_ARGS PROPTEST_CASES
	export RUSTUP_AUTO_INSTALL=0 CARGO_NET_OFFLINE=true
	cp "$repo/rust-toolchain.toml" rust-toolchain.toml || fail 'cannot copy the toolchain file'
	printf '/target\n' >.gitignore || fail 'cannot write the ignore file'
	track rust-toolchain.toml .gitignore
}

rust_package() {
	mkdir -p "$1/src" || fail 'cannot create a package folder'
	printf '[package]\nname = "%s"\nversion = "0.0.0"\nedition = "2024"\n' "$2" >"$1/Cargo.toml" ||
		fail 'cannot write a manifest'
	printf 'pub fn %s() {}\n' "$2" >"$1/src/lib.rs" || fail 'cannot write a library'
	track "$1/Cargo.toml" "$1/src/lib.rs"
}

rust_lock() {
	printf 'version = 4\n' >Cargo.lock || fail 'cannot write the lock file'
	for name in "$@"; do
		printf '\n[[package]]\nname = "%s"\nversion = "0.0.0"\n' "$name" >>Cargo.lock || fail 'cannot write the lock file'
	done
	track Cargo.lock
}

rust_workspace() {
	rust_project
	printf '[workspace]\nmembers = ["crates/a", "crates/b"]\nresolver = "3"\n' >Cargo.toml ||
		fail 'cannot write the workspace manifest'
	track Cargo.toml
	rust_package crates/a a
	rust_package crates/b b
	rust_lock a b
}

single_package() {
	rust_project
	rust_package . a
	rust_lock a
}

plant_build_script() {
	printf 'fn main() {\n    println!("cargo::rustc-env=%s");\n}\n' "$1" >"$2" || fail 'cannot plant the build script'
}

expect_from_cargo() {
	wanted=$1
	problem=$2
	shift 2
	control_status=0
	cargo "$@" >"$case_dir/control" 2>&1 || control_status=$?
	case $wanted in
	pass) [ "$control_status" -eq 0 ] || fail "$problem" ;;
	*)
		[ "$control_status" -ne 0 ] || fail "$problem"
		grep -F -e "$wanted" "$case_dir/control" >/dev/null || fail "$problem: the output lacks $wanted"
		;;
	esac
}

expect_from_clippy() {
	expect_from_cargo "$1" "$2" clippy --locked --workspace --all-targets -- -D warnings
}

refuses_code_in_the_build() {
	run_gate packages
	assert_refused "$1"
}

build_code_message='FAIL packages: a package of ours runs code during the build. Remove its build script (build.rs, or build = in Cargo.toml) or its proc-macro'

packages_uses_exact_command() {
	fake_tools
	printf ':\n' >Cargo.toml || fail 'cannot write the manifest'
	track Cargo.toml
	printf '%s\n' '{"packages":[{"name":"a","targets":[{"kind":["lib"],"name":"a"}],"manifest_path":"/w/Cargo.toml","metadata":null}],"workspace_root":"/w","metadata":null}' \
		>"$tool_stdout" || fail 'cannot write the fake metadata'
	printf '%s\n' cargo metadata --locked --no-deps --format-version 1 >"$case_dir/expected.args" ||
		fail 'cannot write expected arguments'
	run_gate packages
	assert_pass 'packages: 1 packages'
	same "$case_dir/expected.args" "$record" 'cargo arguments differ'
	same "$tool_stdout" target/gate/packages.log 'log differs from the metadata'
}

build_script_that_changes_clippy_settings_fails() {
	single_package
	printf 'pub fn a(x: u8, y: u8) -> u8 {\n    x & y\n}\n' >src/lib.rs || fail 'cannot write the finding'
	printf 'too-many-arguments-threshold = 1\n' >clippy.toml || fail 'cannot write the settings'
	mkdir "$HOME/weak" || fail 'cannot create the other settings folder'
	printf 'too-many-arguments-threshold = 9\n' >"$HOME/weak/clippy.toml" || fail 'cannot write the other settings'
	expect_from_clippy too_many_arguments 'Clippy missed the finding without a build script'
	plant_build_script CLIPPY_CONF_DIR=../weak build.rs
	expect_from_clippy pass 'the build script did not change the settings of Clippy'
	refuses_code_in_the_build "$build_code_message"
}

build_script_that_changes_clippy_flags_fails() {
	single_package
	printf 'pub fn a() -> bool {\n    let x = true;\n    return x;\n}\n' >src/lib.rs || fail 'cannot write the finding'
	expect_from_clippy needless_return 'Clippy missed the finding without a build script'
	plant_build_script CLIPPY_ARGS=--cap-lints__CLIPPY_HACKERY__allow__CLIPPY_HACKERY__ build.rs
	expect_from_clippy pass 'the build script did not change the flags of Clippy'
	refuses_code_in_the_build "$build_code_message"
}

build_script_that_changes_the_tests_fails() {
	single_package
	printf '#[test]\nfn all_cases_run() {\n    assert!(std::env::var_os("PROPTEST_CASES").is_none());\n}\n' \
		>src/lib.rs || fail 'cannot write the test'
	expect_from_cargo pass 'the test failed without a build script' nextest run --locked --workspace
	plant_build_script PROPTEST_CASES=0 build.rs
	expect_from_cargo all_cases_run 'the build script did not reach the test' nextest run --locked --workspace
	refuses_code_in_the_build "$build_code_message"
}

build_script_with_another_name_fails() {
	single_package
	printf 'build = "tool.rs"\n' >>Cargo.toml || fail 'cannot name the build script'
	plant_build_script PLANTED=1 tool.rs
	refuses_code_in_the_build "$build_code_message"
}

proc_macro_package_fails() {
	rust_workspace
	printf '\n[lib]\nproc-macro = true\n' >>crates/b/Cargo.toml || fail 'cannot turn the package into a proc-macro'
	: >crates/b/src/lib.rs || fail 'cannot empty the proc-macro'
	refuses_code_in_the_build "$build_code_message"
}

outside_message() {
	printf 'FAIL packages: %s is not in the workspace, so no check sees it. Add its folder to members in Cargo.toml\n' "$1"
}

package_outside_the_workspace_fails() {
	rust_workspace
	excluded=$(outside_message crates/b/Cargo.toml)
	separate=$(outside_message tools/x/Cargo.toml)

	rust_package tools/x x
	printf '\n[workspace]\n' >>tools/x/Cargo.toml || fail 'cannot separate the new package'
	run_gate packages
	assert_refused "$separate"

	printf '[workspace]\nmembers = ["crates/a"]\nexclude = ["crates/b"]\nresolver = "3"\n' >Cargo.toml ||
		fail 'cannot exclude the member'
	rust_lock a
	run_gate packages
	assert_refused "$excluded" "$separate"

	plant_build_script PLANTED=1 crates/a/build.rs
	run_gate packages
	assert_refused "$build_code_message" "$excluded" "$separate"
}

workspace_with_every_package_passes() {
	rust_project
	printf '[workspace]\nmembers = ["crates/a", "crates/é b"]\nresolver = "3"\n' >Cargo.toml ||
		fail 'cannot write the workspace manifest'
	track Cargo.toml
	rust_package crates/a a
	rust_package 'crates/é b' b
	rust_lock a b
	cargo metadata --locked --no-deps --format-version 1 >"$case_dir/control" 2>&1 || fail 'cargo rejected the workspace'
	run_gate packages
	assert_pass 'packages: 2 packages'
	same "$case_dir/control" target/gate/packages.log 'log differs from the output of cargo'
}

recipe_fakes() {
	mkdir -p "$case_dir/bin" scripts tests/proof tests/shell || fail 'cannot create the fake checkout'
	cat >"$case_dir/bin/cargo" <<'FAKE' || fail 'cannot write the fake tool'
#!/bin/sh
printf '%s\n' "${0##*/}${*:+ $*}" >>"$record"
[ "${0##*/} $*" != "gate.sh ${refused:-}" ]
FAKE
	chmod +x "$case_dir/bin/cargo" || fail 'cannot make the fake tool executable'
	for path in "$case_dir/bin/rustup" scripts/gate.sh scripts/audit.sh scripts/red-first.sh scripts/mutants.sh \
		scripts/kani.sh scripts/tla.sh scripts/shell-tests.sh tests/proof/run.sh tests/shell/gate_test.sh; do
		cp "$case_dir/bin/cargo" "$path" || fail 'cannot copy the fake tool'
	done
	export PATH="$case_dir/bin:$PATH" record="$case_dir/args"
}

run_recipe() {
	: >"$record" || fail 'cannot clear the calls'
	case $1 in
	audit | mutants | red-first | red-matrix) set -- "$1" HEAD ;;
	shell-case) set -- "$1" gate ;;
	esac
	status=0
	just --justfile "$repo/justfile" --working-directory . "$@" >"$case_dir/stdout" 2>"$case_dir/stderr" || status=$?
}

recipes_that_compile_stop_after_failed_packages() {
	recipe_fakes
	compile='audit check ci judge-tools kani lint mutants proofs red-first red-matrix shell-case shell-tests'
	for recipe in $compile deny no-skips tla; do
		printf '%s\n' "$recipe"
	done >"$case_dir/known" || fail 'cannot write the known recipes'
	sort "$case_dir/known" >"$case_dir/known.sorted" || fail 'cannot sort the known recipes'
	just --justfile "$repo/justfile" --summary >"$case_dir/summary" || fail 'just cannot list the recipes'
	awk '{ sub(/\r$/, ""); for (i = 1; i <= NF; i++) print $i }' "$case_dir/summary" >"$case_dir/recipes" || fail 'cannot split the recipes'
	sort "$case_dir/recipes" >"$case_dir/recipes.sorted" || fail 'cannot sort the recipes'
	same_or_show "$case_dir/known.sorted" "$case_dir/recipes.sorted" 'decide for each recipe here whether it compiles'

	printf 'gate.sh packages\n' >"$case_dir/only" || fail 'cannot write the expected call'
	wrong=''
	for recipe in $compile; do
		unset refused
		run_recipe "$recipe"
		[ "$status" -eq 0 ] || fail "$recipe failed although every fake passed"
		calls=$(wc -l <"$record") || fail 'cannot count the calls'
		[ "$calls" -ge 1 ] || fail "$recipe started nothing"
		first=$(sed -n '1p' "$record") || fail 'cannot read the first call'
		repeated=$(grep -Fxc 'gate.sh packages' "$record") || repeated=0
		if [ "$first" != 'gate.sh packages' ] || [ "$repeated" -ne 1 ] || [ "$calls" -lt 2 ]; then
			wrong="$wrong $recipe"
			continue
		fi
		export refused=packages
		run_recipe "$recipe"
		if [ "$status" -eq 0 ] || ! cmp -s "$case_dir/only" "$record"; then
			wrong="$wrong $recipe"
		fi
	done
	[ -z "$wrong" ] || fail "these recipes do not start with the packages check or go on after it failed:$wrong"
}

run_case() {
	name=$1
	tool=${2:-}
	if [ -n "$tool" ] && ! command -v "$tool" >/dev/null 2>&1; then
		printf 'skip %s: %s not on PATH\n' "$name" "$tool"
		skipped=$((skipped + 1))
		return
	fi
	case_dir="$scratch/$name"
	set +e
	(
		set -e
		fixture
		"$name"
	) >"$scratch/detail" 2>&1
	case_status=$?
	set -e
	if [ "$case_status" -eq 0 ]; then
		if [ -s "$case_dir/skip" ]; then
			reason=$(cat "$case_dir/skip")
			printf 'skip %s: %s\n' "$name" "$reason"
			skipped=$((skipped + 1))
		else
			printf 'ok %s\n' "$name"
			passed=$((passed + 1))
		fi
	else
		detail=$(sed -n '1p' "$scratch/detail")
		printf 'FAIL %s: %s\n' "$name" "${detail:-case exited unsuccessfully}"
		failed=$((failed + 1))
	fi
}

run_case shellcheck_uses_exact_command_and_tracked_files
run_case shfmt_uses_exact_command_and_tracked_files
run_case deny_uses_exact_command
run_case fmt_uses_exact_command
run_case clippy_uses_exact_command
run_case nextest_uses_exact_command
run_case pass_logs_both_streams_and_overwrites_previous_log
run_case failure_logs_all_output_and_prints_exactly_the_last_40_lines
run_case rejects_unknown_check_name
run_case rejects_empty_check_name
run_case rejects_missing_check_name
run_case rejects_extra_arguments
run_case fails_when_git_ls_files_fails
run_case fails_when_git_ls_files_is_empty
run_case shellcheck_ignores_a_planted_rc_file shellcheck
run_case shellcheck_follows_a_source_next_to_the_script shellcheck
run_case shfmt_result_is_unchanged_by_a_planted_editorconfig shfmt
run_case shellcheck_check_fails_naming_the_check_on_a_planted_error shellcheck
run_case shfmt_check_fails_naming_the_check_on_a_planted_formatting_difference shfmt

run_case actionlint_uses_exact_command_and_tracked_workflows
run_case actionlint_fails_with_no_tracked_workflows
run_case actionlint_fails_when_git_ls_files_fails
run_case shellcheck_tests_use_exact_command_and_count_output
run_case shfmt_tests_run_after_a_failing_main_check
run_case test_lint_overwrites_its_log_and_skips_an_empty_file_list
run_case test_lint_fails_when_git_ls_files_fails
run_case test_lint_counts_a_formatter_finding_ending_in_lf
run_case test_lint_counts_a_final_formatter_finding_without_lf
run_case test_lint_passes_empty_output_from_a_formatter_exiting_zero
run_case actionlint_check_fails_naming_the_check_on_a_planted_workflow_error actionlint
run_case tests_lint_counts_real_findings_without_showing_them shellcheck
run_case special_file_names_reach_the_tools_unquoted
run_case real_shellcheck_lints_a_test_file_with_a_non_ascii_name shellcheck
run_case git_variables_do_not_change_the_file_lists

run_case packages_uses_exact_command
run_case build_script_that_changes_clippy_settings_fails cargo
run_case build_script_that_changes_clippy_flags_fails cargo
run_case build_script_that_changes_the_tests_fails cargo-nextest
run_case build_script_with_another_name_fails cargo
run_case proc_macro_package_fails cargo
run_case package_outside_the_workspace_fails cargo
run_case workspace_with_every_package_passes cargo
run_case recipes_that_compile_stop_after_failed_packages just

printf 'Summary: %s passed, %s failed, %s skipped\n' "$passed" "$failed" "$skipped"
[ "$failed" -eq 0 ]
