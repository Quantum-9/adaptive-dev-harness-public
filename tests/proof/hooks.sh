set -eu
LC_ALL=C
export LC_ALL

unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_CONFIG GIT_CONFIG_COUNT GIT_CONFIG_PARAMETERS GIT_DIR GIT_GRAFT_FILE GIT_IMPLICIT_WORK_TREE GIT_INDEX_FILE GIT_NO_REPLACE_OBJECTS GIT_OBJECT_DIRECTORY GIT_PREFIX GIT_REPLACE_REF_BASE GIT_SHALLOW_FILE GIT_WORK_TREE TAR_OPTIONS

hooks_failed=0
hooks_done=

offline_snapshot=
case $# in
0) ;;
1)
	case $1 in
	/*) offline_snapshot=$1 ;;
	*) exit 2 ;;
	esac
	;;
*) exit 2 ;;
esac
hooks_tmp=
hooks_finish() {
	hooks_status=$?
	if ! rm -rf -- ${hooks_tmp:+"$hooks_tmp"}; then
		printf 'FAIL hooks_cleanup: could not remove the temporary folder\n'
		hooks_failed=$((hooks_failed + 1))
	fi
	if [ -z "$hooks_done" ]; then
		printf 'FAIL hooks_completes: aborted with exit %s\n' "$hooks_status"
		hooks_failed=$((hooks_failed + 1))
	fi
	printf 'hooks: %s failed\n' "$hooks_failed"
	if [ "$hooks_failed" -ne 0 ]; then
		exit 1
	fi
	exit "$hooks_status"
}
trap hooks_finish EXIT
hooks_tmp=$(mktemp -d)

proof_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo=$(git -C "$proof_dir" rev-parse --show-toplevel)
cd "$hooks_tmp"

hooks_fail() {
	printf 'FAIL %s: %s\n' "$1" "$2"
	hooks_failed=$((hooks_failed + 1))
}

if ! hooks_path=$(git -C "$repo" config core.hooksPath); then
	hooks_path=
fi
if [ "$hooks_path" = .githooks ]; then
	printf 'ok setup_set_core_hooks_path\n'
else
	printf "FAIL setup_set_core_hooks_path: core.hooksPath is '%s'\n" "$hooks_path"
	hooks_failed=$((hooks_failed + 1))
fi

hooks_copy_files() {
	if ! git -C "$1" ls-files -z >"$hooks_tmp/files"; then
		printf 'FAIL: git ls-files failed\n' >&2
		return 1
	fi
	git -C "$1" -c core.autocrlf=false checkout-index -f --prefix="$2/" -z --stdin <"$hooks_tmp/files"
}

hooks_case=copies_a_tracked_file_with_a_non_ascii_name
hooks_name=$(printf 'scripts/caf\303\251.sh')
mkdir -p "$hooks_tmp/paths/src/scripts" "$hooks_tmp/paths/dst"
(
	cd "$hooks_tmp/paths/src"
	git init -q --template=
	git config --local core.quotePath true
	git config --local core.autocrlf false
	printf 'tracked content\n' >"$hooks_tmp/paths/src/$hooks_name"
	git -c core.hooksPath="$hooks_tmp/paths/dst" add -- "$hooks_name"
)
hooks_copy_status=$(
	set +e
	hooks_copy_files "$hooks_tmp/paths/src" "$hooks_tmp/paths/dst" >"$hooks_tmp/out" 2>&1
	printf '%s\n' "$?"
)
if [ "$hooks_copy_status" -eq 0 ] &&
	cmp -s "$hooks_tmp/paths/src/$hooks_name" "$hooks_tmp/paths/dst/$hooks_name"; then
	printf 'ok %s\n' "$hooks_case"
else
	printf 'FAIL %s: tracked file was not copied with its original name and contents\n' "$hooks_case"
	hooks_failed=$((hooks_failed + 1))
fi

mkdir "$hooks_tmp/ws"
hooks_copy_files "$repo" "$hooks_tmp/ws"
git -C "$repo" -c core.safecrlf=false -c diff.autoRefreshIndex=false diff --no-ext-diff --no-textconv --binary >"$hooks_tmp/worktree.patch"
if [ -s "$hooks_tmp/worktree.patch" ]; then
	git -C "$hooks_tmp/ws" -c core.autocrlf=false apply "$hooks_tmp/worktree.patch"
fi
git init -q --template= --bare "$hooks_tmp/remote.git"
cd "$hooks_tmp/ws"
git init -q --template=
git config --local core.hooksPath .githooks
git config --local user.name proof
git config --local user.email proof@example.invalid
git add -A

hooks_missing_why=
if git commit -q -m 'Commit without a reason' >"$hooks_tmp/out" 2>&1; then
	hooks_fail commit_msg_rejects_a_message_without_why "the commit was accepted"
elif hooks_missing_why=$(grep '^commit-msg: ' "$hooks_tmp/out"); then
	printf 'ok commit_msg_rejects_a_message_without_why\n'
else
	hooks_fail commit_msg_rejects_a_message_without_why "rejected, but not by commit-msg"
fi

mkdir -p "$hooks_tmp/ws/crates/harness/tests"
printf '%s\n' '#[test]
fn red_first() {
    assert_eq!(std::hint::black_box(1), 2);
}' >"$hooks_tmp/ws"/crates/harness/tests/hooks_proof_red_first.rs
git add -- crates/harness/tests/hooks_proof_red_first.rs
if ! git commit -q -m 'Commit with a reason' -m 'Why: the hook proof needs one commit.' >"$hooks_tmp/out" 2>&1; then
	hooks_fail pre_commit_runs_lint "the commit was rejected"
elif grep -q '^pass clippy$' "$hooks_tmp/out" && ! grep -q '^pass nextest$' "$hooks_tmp/out"; then
	printf 'ok pre_commit_runs_lint\n'
else
	hooks_fail pre_commit_runs_lint "lint output missing, or tests ran"
fi

git rm -q -- crates/harness/tests/hooks_proof_red_first.rs

hooks_why_case=commit_msg_rejects_why_followed_only_by_whitespace
hooks_why_failure=
for hooks_variant in tab spaces mixed; do
	case $hooks_variant in
	tab) printf 'Commit with a blank reason\n\nWhy: \t\n' ;;
	spaces) printf 'Commit with a blank reason\n\nWhy:   \n' ;;
	mixed) printf 'Commit with a blank reason\n\nWhy:  \t \n' ;;
	esac >"$hooks_tmp/message"
	if git commit -q --allow-empty --cleanup=verbatim -F "$hooks_tmp/message" >"$hooks_tmp/out" 2>&1; then
		hooks_why_failure="$hooks_variant: the commit was accepted"
		break
	elif [ -z "$hooks_missing_why" ] || ! grep -Fxq -e "$hooks_missing_why" "$hooks_tmp/out"; then
		hooks_why_failure="$hooks_variant: missing the expected commit-msg diagnostic"
		break
	fi
done
if [ -z "$hooks_why_failure" ]; then
	printf 'ok %s\n' "$hooks_why_case"
else
	hooks_fail "$hooks_why_case" "$hooks_why_failure"
fi

hooks_decl_case=commit_msg_rejects_declaration_only_messages
hooks_decl_failure=
for hooks_variant in control availability control_pair availability_pair red_and_control control_crlf; do
	case $hooks_variant in
	control) printf 'Declare a control\n\nWhy: control\n' ;;
	availability) printf 'Declare availability\n\nWhy: availability\n' ;;
	control_pair) printf 'Declare a control\n\nWhy: control pkg::suite passes_on_stub \342\200\224 the stub already handles it\n' ;;
	availability_pair) printf 'Declare availability\n\nWhy: availability pkg::suite filtered_case \342\200\224 the filter no longer hides it\n' ;;
	red_and_control) printf 'Declare a red test and a control\n\nRed: pkg::suite fails_on_stub\nWhy: control pkg::suite passes_on_stub \342\200\224 the stub already handles it\n' ;;
	control_crlf) printf 'Declare a control\r\n\r\nWhy: control pkg::suite passes_on_stub \342\200\224 the stub already handles it\r\n' ;;
	esac >"$hooks_tmp/message"
	if git commit -q --allow-empty --cleanup=verbatim -F "$hooks_tmp/message" >"$hooks_tmp/out" 2>&1; then
		hooks_decl_failure="$hooks_variant: the commit was accepted"
		break
	elif ! grep -q '^commit-msg: ' "$hooks_tmp/out"; then
		hooks_decl_failure="$hooks_variant: rejected, but not by commit-msg"
		break
	fi
done
if [ -z "$hooks_decl_failure" ]; then
	printf 'ok %s\n' "$hooks_decl_case"
else
	hooks_fail "$hooks_decl_case" "$hooks_decl_failure"
fi

for hooks_line_ending in lf crlf; do
	case $hooks_line_ending in
	lf) printf 'Declare a control with a reason\n\nWhy: control pkg::suite passes_on_stub \342\200\224 the stub already handles it\nWhy: the empty input must keep working.\n' ;;
	crlf) printf 'Declare availability with a reason\r\n\r\nWhy: availability pkg::suite filtered_case \342\200\224 the filter no longer hides it\r\nWhy: the test should run in every gate.\r\n' ;;
	esac >"$hooks_tmp/message"
	if ! git commit -q --allow-empty --cleanup=verbatim -F "$hooks_tmp/message" >"$hooks_tmp/out" 2>&1; then
		hooks_fail "commit_msg_accepts_a_reason_alongside_a_declaration_with_$hooks_line_ending" "the commit was rejected"
	else
		printf 'ok commit_msg_accepts_a_reason_alongside_a_declaration_with_%s\n' "$hooks_line_ending"
	fi
done

for hooks_line_ending in lf crlf; do
	case $hooks_line_ending in
	lf) printf 'Commit with a reason\n\nWhy: real reason\n' ;;
	crlf) printf 'Commit with a reason\r\n\r\nWhy: real reason\r\n' ;;
	esac >"$hooks_tmp/message"
	if ! git commit -q --allow-empty --cleanup=verbatim -F "$hooks_tmp/message" >"$hooks_tmp/out" 2>&1; then
		hooks_fail "commit_msg_accepts_a_reason_with_$hooks_line_ending" "the commit was rejected"
	else
		printf 'ok commit_msg_accepts_a_reason_with_%s\n' "$hooks_line_ending"
	fi
done

if ! ADH_OFFLINE_PROOF_ROOT=${offline_snapshot:+"$hooks_tmp"} ADH_CI_OFFLINE_SNAPSHOT=$offline_snapshot git push -q "$hooks_tmp/remote.git" HEAD:refs/heads/proof >"$hooks_tmp/out" 2>&1; then
	hooks_fail pre_push_runs_check "the push was rejected"
elif grep -q '^pass deny$' "$hooks_tmp/out" && grep -q '^pass nextest$' "$hooks_tmp/out"; then
	printf 'ok pre_push_runs_check\n'
else
	hooks_fail pre_push_runs_check "check output missing"
fi

hooks_main="$hooks_tmp/ws/crates/harness/src/main.rs"
hooks_gate="$hooks_tmp/ws/target/gate"
hooks_remote="$hooks_tmp/remote.git"

hooks_case=clean_baseline_commits_and_pushes
git checkout -q -b step14-baseline
hooks_base=
if ! git commit -q --allow-empty -m 'Mark the clean baseline' -m 'Why: step 14 branches start here.' >"$hooks_tmp/out" 2>&1; then
	hooks_fail "$hooks_case" "the baseline commit was rejected"
elif ! hooks_base=$(git rev-parse HEAD); then
	hooks_fail "$hooks_case" "cannot read the baseline commit"
elif ! ADH_OFFLINE_PROOF_ROOT=${offline_snapshot:+"$hooks_tmp"} ADH_CI_OFFLINE_SNAPSHOT=$offline_snapshot git push -q "$hooks_remote" HEAD:refs/heads/step14-smoke >"$hooks_tmp/out" 2>&1; then
	hooks_fail "$hooks_case" "the baseline push was rejected"
elif ! hooks_dest=$(git -C "$hooks_remote" rev-parse --verify -q refs/heads/step14-smoke); then
	hooks_fail "$hooks_case" "the destination ref is missing"
elif [ "$hooks_dest" != "$hooks_base" ]; then
	hooks_fail "$hooks_case" "the destination ref is not the baseline"
else
	printf 'ok %s\n' "$hooks_case"
fi

hooks_case=pre_commit_rejects_unwrap
if [ -z "$hooks_base" ]; then
	hooks_fail "$hooks_case" "no clean baseline"
else
	git checkout -q -b step14-unwrap "$hooks_base"
	printf '%s\n' 'fn main() {' '    std::env::args().next().unwrap();' '}' >"$hooks_main"
	git add -- crates/harness/src/main.rs
	rm -f "$hooks_gate/clippy.log"
	if git commit -q -m 'Use unwrap' -m 'Why: step 14 proves clippy rejects unwrap.' >"$hooks_tmp/out" 2>&1; then
		hooks_fail "$hooks_case" "the commit was accepted"
	elif ! hooks_tip=$(git rev-parse HEAD); then
		hooks_fail "$hooks_case" "cannot read the branch tip"
	elif [ "$hooks_tip" != "$hooks_base" ]; then
		hooks_fail "$hooks_case" "the branch tip moved"
	elif grep -q '^commit-msg: ' "$hooks_tmp/out"; then
		hooks_fail "$hooks_case" "rejected by commit-msg"
	elif ! grep -q '^pass fmt$' "$hooks_tmp/out"; then
		hooks_fail "$hooks_case" "fmt did not pass"
	elif ! grep -q '^FAIL clippy: ' "$hooks_tmp/out"; then
		hooks_fail "$hooks_case" "rejected, but not by clippy"
	elif grep -Fq -e unwrap_used -e unwrap-used "$hooks_tmp/out"; then
		printf 'ok %s\n' "$hooks_case"
	elif [ -f "$hooks_gate/clippy.log" ] && grep -Fq -e unwrap_used -e unwrap-used "$hooks_gate/clippy.log"; then
		printf 'ok %s\n' "$hooks_case"
	else
		hooks_fail "$hooks_case" "clippy failed without the unwrap diagnostic"
	fi
	git reset -q --hard
fi

hooks_case=pre_commit_rejects_bad_formatting
if [ -z "$hooks_base" ]; then
	hooks_fail "$hooks_case" "no clean baseline"
else
	git checkout -q -b step14-format "$hooks_base"
	printf '%s\n' 'fn   main( )   {' '}' >"$hooks_main"
	git add -- crates/harness/src/main.rs
	if git commit -q -m 'Misformat main' -m 'Why: step 14 proves fmt rejects bad formatting.' >"$hooks_tmp/out" 2>&1; then
		hooks_fail "$hooks_case" "the commit was accepted"
	elif ! hooks_tip=$(git rev-parse HEAD); then
		hooks_fail "$hooks_case" "cannot read the branch tip"
	elif [ "$hooks_tip" != "$hooks_base" ]; then
		hooks_fail "$hooks_case" "the branch tip moved"
	elif grep -q '^commit-msg: ' "$hooks_tmp/out"; then
		hooks_fail "$hooks_case" "rejected by commit-msg"
	elif grep -q '^FAIL fmt: ' "$hooks_tmp/out"; then
		printf 'ok %s\n' "$hooks_case"
	else
		hooks_fail "$hooks_case" "rejected, but not by fmt"
	fi
	git reset -q --hard
fi

hooks_mutate_smoke() {
	if ! awk '
		$0 == "    let Some(command) = args.next() else {" {
			print
			if (++matched != 1 || getline != 1 || $0 != "        return Ok(ExitCode::SUCCESS);") exit 1
			print "        return Ok(ExitCode::FAILURE);"
			next
		}
		{ print }
		END { if (matched != 1) exit 1 }
	' "$1" >"$2"; then
		hooks_fail "$hooks_case" "expected exactly one unchanged bare smoke branch"
		exit 1
	fi
}

hooks_case=pre_push_rejects_failing_smoke_test
if [ -z "$hooks_base" ]; then
	hooks_fail "$hooks_case" "no clean baseline"
else
	git checkout -q -b step14-smoke "$hooks_base"
	hooks_mutate_smoke "$hooks_main" "$hooks_tmp/main.smoke.rs"
	mv -- "$hooks_tmp/main.smoke.rs" "$hooks_main"
	git add -- crates/harness/src/main.rs
	rm -f "$hooks_gate/nextest.log"
	hooks_smoke=
	if ! git commit -q -m 'Fail the smoke test' -m 'Why: step 14 proves pre-push rejects a failing test.' >"$hooks_tmp/out" 2>&1; then
		hooks_fail "$hooks_case" "the commit was rejected"
	elif ! grep -q '^pass fmt$' "$hooks_tmp/out" || ! grep -q '^pass clippy$' "$hooks_tmp/out"; then
		hooks_fail "$hooks_case" "fmt or clippy did not pass"
	elif ! hooks_tip=$(git rev-parse HEAD); then
		hooks_fail "$hooks_case" "cannot read the branch tip"
	elif [ "$hooks_tip" = "$hooks_base" ]; then
		hooks_fail "$hooks_case" "the commit did not advance the branch"
	elif ADH_OFFLINE_PROOF_ROOT=${offline_snapshot:+"$hooks_tmp"} ADH_CI_OFFLINE_SNAPSHOT=$offline_snapshot git push -q "$hooks_remote" HEAD:refs/heads/step14-smoke >"$hooks_tmp/out" 2>&1; then
		hooks_fail "$hooks_case" "the push was accepted"
	elif ! hooks_dest=$(git -C "$hooks_remote" rev-parse --verify -q refs/heads/step14-smoke); then
		hooks_fail "$hooks_case" "the destination ref is missing"
	elif [ "$hooks_dest" != "$hooks_base" ]; then
		hooks_fail "$hooks_case" "the destination ref advanced"
	elif ! grep -q '^FAIL nextest: ' "$hooks_tmp/out"; then
		hooks_fail "$hooks_case" "rejected, but not by nextest"
	else
		hooks_smoke=out
	fi
	if [ "$hooks_smoke" = out ]; then
		if grep -Fq binary_runs_silently_and_exits_zero "$hooks_tmp/out" && grep -Fq assertion "$hooks_tmp/out"; then
			printf 'ok %s\n' "$hooks_case"
		elif [ -f "$hooks_gate/nextest.log" ] && grep -Fq binary_runs_silently_and_exits_zero "$hooks_gate/nextest.log" && grep -Fq assertion "$hooks_gate/nextest.log"; then
			printf 'ok %s\n' "$hooks_case"
		else
			hooks_fail "$hooks_case" "nextest failed without the smoke assertion"
		fi
	fi
fi

hooks_done=yes
