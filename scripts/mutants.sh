set -eu
LC_ALL=C
export LC_ALL

if [ $# -ne 1 ]; then
	printf 'mutants: expected one base revision\n' >&2
	exit 2
fi
mutants_judge=${0%/*}/../target/debug/judge
mutants_pins=${0%/*}/../.config/pins.txt
mutants_cr=$(printf '\r')

mkdir -p target/mutants
mutants_run=$(mktemp -d target/mutants/run.XXXXXXXXXX)
"$mutants_judge" mutants-diff "$1" >"$mutants_run/pr.diff"
if [ ! -s "$mutants_run/pr.diff" ]; then
	printf 'pass mutants: no Rust changes\n'
	exit 0
fi

mutants_status=0
# EXTERNAL: https://git.kernel.org/pub/scm/utils/dash/dash.git/tree/src/eval.c dash redirects a simple command in the parent shell, so its own signal notice would enter the tool log. A subshell keeps the log to tool output.
(exec cargo mutants --in-diff "$mutants_run/pr.diff" --test-tool nextest --no-shuffle --output "$mutants_run" --cargo-arg=--locked) >"$mutants_run/mutants.log" 2>&1 || mutants_status=$?

# EXTERNAL: https://github.com/sourcefrog/cargo-mutants/blob/v27.1.0/src/main.rs#L597-L616 When --in-diff leaves no mutants, v27.1.0 logs this line, padded to the five-column level width, and exits 0 before creating mutants.out. Re-verify on every pin change.
if [ "$mutants_status" -eq 0 ] && [ ! -e "$mutants_run/mutants.out" ]; then
	while IFS= read -r mutants_line || [ -n "$mutants_line" ]; do
		if [ "${mutants_line%"$mutants_cr"}" = ' INFO No mutants to filter' ]; then
			printf 'pass mutants: 0 mutants\n'
			exit 0
		fi
	done <"$mutants_run/mutants.log"
fi
exec "$mutants_judge" mutants "$mutants_run" "$mutants_status" "$mutants_pins"
