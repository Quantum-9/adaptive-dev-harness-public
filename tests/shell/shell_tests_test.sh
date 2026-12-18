set -eu
LC_ALL=C
export LC_ALL

repo=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
runners='pins gate setup shell_tests'

fail() {
	printf '%s\n' "$1"
	exit 1
}

same() {
	cmp -s "$1" "$2" || fail "$3"
}

invoke() {
	actual_status=0
	sh "$repo/scripts/shell-tests.sh" "$@" </dev/null >stdout 2>stderr || actual_status=$?
	[ "$actual_status" -eq "$expected_status" ] ||
		fail "expected exit $expected_status, got $actual_status"
}

make_fakes() {
	mkdir -p tests/shell
	for runner in $runners; do
		cat >"tests/shell/${runner}_test.sh" <<'EOF'
#!/bin/sh
set -eu
name=${0##*/}
name=${name%_test.sh}
printf '%s\n' "$name" >>order
printf '%s stdout\n' "$name"
printf '%s stderr\n' "$name" >&2
printf '%s\n' \
	"${http_proxy-unset}" "${https_proxy-unset}" \
	"${HTTP_PROXY-unset}" "${HTTPS_PROXY-unset}" \
	"${ALL_PROXY-unset}" "${all_proxy-unset}" \
	"${NO_PROXY+present}" "${no_proxy+present}" \
	"${SHELL_TEST_MARKER-unset}" >"$name.env"
	if [ -f "$name.status" ]; then
		read -r status <"$name.status"
		exit "$status"
	fi
EOF
		chmod +x "tests/shell/${runner}_test.sh"
	done
}

check_run() {
	: >expected.stdout
	: >expected.order
	for runner in $runners; do
		printf '%s\n' "$runner" >>expected.order
		printf '%s stdout\n%s stderr\n' "$runner" "$runner" >expected.log
		cat expected.log >>expected.stdout
		same expected.log "target/shell/$runner.out" "$runner log differed"
		same expected.env "$runner.env" "$runner environment differed"
	done
	same expected.order order 'runner order differed'
	same expected.stdout stdout 'printed logs differed'
	same expected.stderr stderr 'failure diagnostic differed'
}

clean_logs() {
	mkdir -p target/shell
	for runner in $runners; do
		printf '%s\n' 'ok example' >"target/shell/$runner.out"
	done
}

check_no_skips() {
	invoke no-skips
	[ ! -s stdout ] || fail 'unexpected stdout'
	same expected.stderr stderr 'skip diagnostic differed'
	[ ! -e order ] || fail 'no-skips ran a runner'
}

check_usage() {
	expected_status=2
	invoke "$@"
	[ ! -s stdout ] || fail 'usage error printed stdout'
	printf '%s\n' 'shell-tests: expected run or no-skips' >expected.stderr
	same expected.stderr stderr 'usage diagnostic differed'
	[ ! -e order ] || fail 'usage error ran a runner'
}

run_case() {
	case_name=$1
	cd "$2"
	make_fakes
	: >expected.stderr
	case "$case_name" in
	run_creates_logs_and_keeps_runner_environment | run_overwrites_logs_and_continues_after_failures)
		export http_proxy=original https_proxy=original HTTP_PROXY=original HTTPS_PROXY=original
		export ALL_PROXY=original all_proxy=original NO_PROXY=original no_proxy=original
		export SHELL_TEST_MARKER='caller value'
		proxy=http://127.0.0.1:9
		printf '%s\n' "$proxy" "$proxy" "$proxy" "$proxy" "$proxy" "$proxy" '' '' \
			"$SHELL_TEST_MARKER" >expected.env
		expected_status=0
		if [ "$case_name" = run_overwrites_logs_and_continues_after_failures ]; then
			clean_logs
			printf '7\n' >pins.status
			printf '23\n' >setup.status
			printf '%s\n' 'shell-tests: failed: pins setup' >expected.stderr
			expected_status=1
		fi
		invoke run
		check_run
		;;
	no_skips_passes_with_clean_logs | no_skips_ignores_text_away_from_line_start)
		clean_logs
		if [ "$case_name" = no_skips_ignores_text_away_from_line_start ]; then
			printf '%s\n' ' skip indented' 'ok skip embedded' 'skip' 'skipped example' \
				>>target/shell/pins.out
		fi
		expected_status=0
		check_no_skips
		;;
	no_skips_fails_for_pins | no_skips_fails_for_gate | no_skips_fails_for_setup | no_skips_fails_for_shell_tests)
		clean_logs
		log="target/shell/${case_name#no_skips_fails_for_}.out"
		printf '%s\n' 'skip example: unavailable' >>"$log"
		printf '%s: %s\n' "$log" 'skip example: unavailable' >expected.stderr
		expected_status=1
		check_no_skips
		;;
	no_skips_fails_when_a_log_is_missing)
		clean_logs
		rm target/shell/gate.out
		printf '%s\n' 'shell-tests: cannot read target/shell/gate.out' >expected.stderr
		expected_status=1
		check_no_skips
		;;
	no_skips_fails_when_a_log_is_unreadable)
		clean_logs
		log=target/shell/setup.out
		chmod 000 "$log"
		if cat "$log" >/dev/null 2>&1; then
			printf '%s\n' 'file permissions are not enforced'
			exit 77
		fi
		printf '%s\n' "shell-tests: cannot read $log" >expected.stderr
		expected_status=1
		check_no_skips
		;;
	no_skips_reports_every_problem_in_order)
		clean_logs
		printf '%s\n' 'skip first' 'ok example' 'skip second' >target/shell/pins.out
		rm target/shell/gate.out
		printf '%s\n' 'skip last' >target/shell/shell_tests.out
		printf '%s\n' \
			'target/shell/pins.out: skip first' \
			'target/shell/pins.out: skip second' \
			'shell-tests: cannot read target/shell/gate.out' \
			'target/shell/shell_tests.out: skip last' >expected.stderr
		expected_status=1
		check_no_skips
		;;
	usage_rejects_no_arguments) check_usage ;;
	usage_rejects_extra_arguments) check_usage run extra ;;
	usage_rejects_unknown_mode) check_usage other ;;
	usage_rejects_empty_mode) check_usage '' ;;
	*) fail 'unknown test case' ;;
	esac
}

if [ "$#" -ne 0 ]; then
	run_case "$@"
	exit 0
fi

scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
passed=0
failed=0
skipped=0
for case_name in \
	run_creates_logs_and_keeps_runner_environment \
	run_overwrites_logs_and_continues_after_failures \
	no_skips_passes_with_clean_logs \
	no_skips_ignores_text_away_from_line_start \
	no_skips_fails_for_pins \
	no_skips_fails_for_gate \
	no_skips_fails_for_setup \
	no_skips_fails_for_shell_tests \
	no_skips_fails_when_a_log_is_missing \
	no_skips_fails_when_a_log_is_unreadable \
	no_skips_reports_every_problem_in_order \
	usage_rejects_no_arguments \
	usage_rejects_extra_arguments \
	usage_rejects_unknown_mode \
	usage_rejects_empty_mode; do
	project="$scratch/$case_name"
	mkdir "$project"
	if detail=$(sh "$0" "$case_name" "$project" 2>"$project/case.err"); then
		printf 'ok %s\n' "$case_name"
		passed=$((passed + 1))
	else
		case $? in
		77)
			printf 'skip %s: %s\n' "$case_name" "$detail"
			skipped=$((skipped + 1))
			;;
		*)
			printf 'FAIL %s: %s\n' "$case_name" "${detail:-case setup or execution failed}"
			failed=$((failed + 1))
			;;
		esac
	fi
done
printf '%s passed, %s failed, %s skipped\n' "$passed" "$failed" "$skipped"
[ "$failed" -eq 0 ]
