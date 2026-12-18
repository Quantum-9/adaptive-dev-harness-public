set -eu
LC_ALL=C
export LC_ALL
gate_index=${GIT_INDEX_FILE:-}
. "${0%/*}/git-env.sh"
if [ -n "$gate_index" ]; then
	GIT_INDEX_FILE=$gate_index
	export GIT_INDEX_FILE
fi

if [ "$#" -ne 1 ]; then
	printf 'gate: expected one check name\n' >&2
	exit 2
fi
gate_name=$1
gate_main=
case $gate_name in
shellcheck) set -- shellcheck --norc -s sh -P SCRIPTDIR -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which ;;
shfmt)
	set -- shfmt -ln posix -i 0
	gate_main=-d
	;;
actionlint) set -- actionlint -no-color ;;
deny) set -- cargo deny --locked check -D warnings ;;
fmt) set -- cargo fmt --all --check ;;
clippy) set -- cargo clippy --locked --workspace --all-targets -- -D warnings ;;
nextest) set -- cargo nextest run --locked --workspace ;;
*)
	printf "gate: unknown check '%s'\n" "$gate_name" >&2
	exit 2
	;;
esac

gate_ls() {
	gate_listed=1
	gate_files=
	gate_list=${gate_out%.log}.files
	if git ls-files -z -- "$@" >"$gate_list" 2>>"$gate_out"; then
		gate_files=$(tr '\0' '\n' <"$gate_list")
	else
		gate_listed=
		printf 'git ls-files failed\n' >>"$gate_out"
	fi
}

gate_with_files() {
	while IFS= read -r gate_file; do
		[ -z "$gate_file" ] || set -- "$@" "$gate_file"
	done <<EOF
$gate_files
EOF
	gate_status=0
	"$@" >>"$gate_out" 2>&1 || gate_status=$?
}

gate_log=target/gate/$gate_name.log
gate_out=$gate_log
mkdir -p target/gate
: >"$gate_out"
gate_listed=1
gate_files=
gate_none=
case $gate_name in
shellcheck | shfmt)
	gate_ls scripts .githooks
	gate_none='no shell files'
	;;
actionlint)
	gate_ls .github/workflows
	gate_none='no workflow files'
	;;
*) ;;
esac
gate_ok=
if [ -n "$gate_listed" ] && [ -n "$gate_none" ] && [ -z "$gate_files" ]; then
	printf '%s\n' "$gate_none" >>"$gate_out"
elif [ -n "$gate_listed" ]; then
	gate_with_files "$@" ${gate_main:+"$gate_main"}
	[ "$gate_status" -ne 0 ] || gate_ok=1
fi

gate_tests_ok=1
gate_count=0
if [ "$gate_name" = shellcheck ] || [ "$gate_name" = shfmt ]; then
	gate_out=target/gate/$gate_name-tests.log
	: >"$gate_out"
	gate_ls 'tests/shell/*.sh' 'tests/proof/*.sh'
	gate_status=0
	if [ -z "$gate_listed" ]; then
		gate_status=1
	elif [ -n "$gate_files" ] && [ "$gate_name" = shellcheck ]; then
		gate_with_files "$@" -f gcc
	elif [ -n "$gate_files" ]; then
		gate_with_files "$@" -l
	fi
	while IFS= read -r gate_line || [ -n "$gate_line" ]; do
		[ -z "$gate_line" ] || gate_count=$((gate_count + 1))
	done <"$gate_out"
	if [ "$gate_status" -ne 0 ] || [ "$gate_count" -ne 0 ]; then
		gate_tests_ok=
	fi
fi

if [ -n "$gate_ok" ] && [ -n "$gate_tests_ok" ]; then
	printf 'pass %s\n' "$gate_name"
	exit 0
fi
if [ -z "$gate_ok" ]; then
	printf 'FAIL %s: last 40 lines of %s\n' "$gate_name" "$gate_log" >&2
	tail -n 40 "$gate_log" >&2
fi
if [ -z "$gate_tests_ok" ]; then
	printf 'FAIL %s: tests lint: %s findings (for the Tester)\n' "$gate_name" "$gate_count" >&2
fi
exit 1
