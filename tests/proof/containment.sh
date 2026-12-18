set -eu
LC_ALL=C
export LC_ALL

unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_CONFIG GIT_CONFIG_COUNT GIT_CONFIG_PARAMETERS GIT_DIR GIT_GRAFT_FILE GIT_IMPLICIT_WORK_TREE GIT_INDEX_FILE GIT_NO_REPLACE_OBJECTS GIT_OBJECT_DIRECTORY GIT_PREFIX GIT_REPLACE_REF_BASE GIT_SHALLOW_FILE GIT_WORK_TREE

proof_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo=$(git -C "$proof_dir" rev-parse --show-toplevel)
proof_tmp=$(mktemp -d)
trap 'rm -rf "$proof_tmp"' EXIT
cd "$proof_tmp"

failed=0
check_containment() {
	case_name=$1
	expected_part=$2
	copy=$proof_tmp/$case_name
	git -c core.hooksPath="$proof_tmp/no-hooks" clone --quiet --no-local --template= -- "$repo" "$copy"
	git -C "$copy" config --local core.hooksPath "$proof_tmp/no-hooks"
	mkdir -p "$copy/tests/proof"
	git -C "$repo" -c core.safecrlf=false -c diff.autoRefreshIndex=false diff --no-ext-diff --no-textconv --binary HEAD -- tests/proof/run.sh >"$proof_tmp/runner.patch"
	if [ -s "$proof_tmp/runner.patch" ]; then
		git -C "$copy" apply "$proof_tmp/runner.patch"
	fi
	printf '%s\n' '#!/bin/sh' 'exit 0' >"$copy/tests/proof/panic_safety.sh"
	printf '%s\n' '#!/bin/sh' 'exit 0' >"$copy/tests/proof/containment.sh"
	{
		printf '%s\n' '#!/bin/sh' 'set -eu'
		case $case_name in
		a_proof_that_writes_into_the_repo_fails)
			printf '%s\n' "printf \"%s\\n\" changed >\"\$CONTAINMENT_COPY/containment-tracked\""
			;;
		a_proof_that_creates_an_untracked_file_fails)
			printf '%s\n' "printf \"%s\\n\" created >\"\$CONTAINMENT_COPY/containment-untracked\""
			;;
		a_proof_that_moves_a_ref_fails)
			printf '%s\n' "git -C \"\$CONTAINMENT_COPY\" update-ref refs/heads/containment-fixture HEAD"
			;;
		a_proof_that_changes_local_config_fails)
			printf '%s\n' "git -C \"\$CONTAINMENT_COPY\" config --local containment.fixture changed"
			;;
		an_edit_to_an_already_dirty_tracked_file_fails)
			cat <<'PROOF'
printf '%s\n' changed-again >"$CONTAINMENT_COPY/containment-tracked"
PROOF
			;;
		an_append_to_an_existing_untracked_file_fails)
			cat <<'PROOF'
printf '%s\n' appended >>"$CONTAINMENT_COPY/containment-untracked"
PROOF
			;;
		a_new_ignored_file_fails)
			cat <<'PROOF'
printf '%s\n' created >"$CONTAINMENT_COPY/.env"
PROOF
			;;
		an_index_only_change_fails)
			cat <<'PROOF'
git -C "$CONTAINMENT_COPY" add -- containment-tracked
PROOF
			;;
		a_proof_that_refreshes_index_stat_data_fails)
			cat <<'PROOF'
GIT_OPTIONAL_LOCKS=1 git -C "$CONTAINMENT_COPY" -c diff.autoRefreshIndex=true diff --no-ext-diff >/dev/null
PROOF
			;;
		a_head_only_change_fails)
			cat <<'PROOF'
git -C "$CONTAINMENT_COPY" symbolic-ref HEAD refs/heads/containment-same-commit
PROOF
			;;
		a_write_relative_to_the_cwd_stays_out_of_the_repo)
			cat <<'PROOF'
proof_cwd=$(pwd -P)
case $proof_cwd in
"$CONTAINMENT_WORK"/*) ;;
*) exit 1 ;;
esac
printf '%s\n' created >containment-relative
PROOF
			;;
		a_write_inside_an_ignored_folder_passes)
			cat <<'PROOF'
printf '%s\n' created >"$CONTAINMENT_COPY/containment-ignored/added"
PROOF
			;;
		a_new_empty_directory_passes)
			cat <<'PROOF'
mkdir "$CONTAINMENT_COPY/containment-empty"
PROOF
			;;
		esac
	} >"$copy/tests/proof/hooks.sh"
	printf '%s\n' original >"$copy/containment-tracked"
	git -C "$copy" add -f -- tests/proof/run.sh tests/proof/panic_safety.sh tests/proof/hooks.sh tests/proof/containment.sh containment-tracked
	git -C "$copy" -c user.name=proof -c user.email=proof@example.invalid -c commit.gpgSign=false commit -qm 'Prepare containment fixture'
	git -C "$copy" update-ref refs/heads/containment-fixture HEAD^

	mkdir -p "$copy/.git/info"
	case $case_name in
	an_edit_to_an_already_dirty_tracked_file_fails | an_index_only_change_fails)
		printf '%s\n' already-dirty >"$copy/containment-tracked"
		;;
	an_append_to_an_existing_untracked_file_fails)
		printf '%s\n' original >"$copy/containment-untracked"
		;;
	a_new_ignored_file_fails)
		printf '\n/.env\n' >>"$copy/.git/info/exclude"
		;;
	a_head_only_change_fails)
		git -C "$copy" update-ref refs/heads/containment-same-commit HEAD
		;;
	a_write_inside_an_ignored_folder_passes)
		printf '\n/containment-ignored/\n' >>"$copy/.git/info/exclude"
		mkdir "$copy/containment-ignored"
		printf '%s\n' original >"$copy/containment-ignored/original"
		;;
	snapshots_leave_index_bytes_unchanged)
		touch -m -t 200001010000 "$copy/containment-tracked"
		cp "$copy/.git/index" "$proof_tmp/index-before-$case_name"
		;;
	a_proof_that_refreshes_index_stat_data_fails)
		touch -m -t 200001010000 "$copy/containment-tracked"
		cp "$copy/.git/index" "$proof_tmp/index-before-$case_name"
		git -C "$copy" ls-files -s -z >"$proof_tmp/staged-before-$case_name"
		;;
	a_snapshot_error_fails_the_run)
		printf '%s\n' 'not an index' >"$copy/.git/index"
		;;
	harmless_proofs_pass_with_an_untracked_nested_checkout)
		git init -q --template= "$copy/containment-nested"
		printf '%s\n' nested >"$copy/containment-nested/nested-file"
		git -C "$copy/containment-nested" add -- nested-file
		git -C "$copy/containment-nested" -c core.hooksPath="$proof_tmp/no-hooks" -c user.name=proof -c user.email=proof@example.invalid -c commit.gpgSign=false commit -qm 'Prepare nested checkout'
		git -C "$copy" ls-files -o --exclude-standard -z >"$proof_tmp/untracked-$case_name"
		tr '\0' '\n' <"$proof_tmp/untracked-$case_name" >"$proof_tmp/untracked-lines-$case_name"
		;;
	esac

	runner_work=$proof_tmp/work-$case_name
	mkdir "$runner_work"
	runner_work=$(CDPATH='' cd -- "$runner_work" && pwd -P)
	runner_status=0
	(
		cd "$copy" || exit 2
		TMPDIR=$runner_work CONTAINMENT_WORK=$runner_work CONTAINMENT_COPY=$copy sh tests/proof/run.sh
	) >"$proof_tmp/out" 2>"$proof_tmp/err" || runner_status=$?

	allowed_parts=$expected_part
	case $expected_part in
	index) allowed_parts='index|status' ;;
	esac
	case $case_name in
	a_proof_that_writes_into_the_repo_fails) allowed_parts='status|tracked' ;;
	a_proof_that_creates_an_untracked_file_fails) allowed_parts='status|untracked' ;;
	esac

	if [ "$case_name" = snapshots_leave_index_bytes_unchanged ]; then
		if [ "$runner_status" -eq 0 ] &&
			cmp -s "$proof_tmp/index-before-$case_name" "$copy/.git/index"; then
			printf 'ok %s\n' "$case_name"
		else
			printf 'FAIL %s: expected exit 0 and identical index bytes, got exit %s\n' "$case_name" "$runner_status"
			failed=$((failed + 1))
		fi
	elif [ "$case_name" = a_proof_that_refreshes_index_stat_data_fails ]; then
		git -C "$copy" ls-files -s -z >"$proof_tmp/staged-after-$case_name"
		if [ "$runner_status" -eq 1 ] &&
			! cmp -s "$proof_tmp/index-before-$case_name" "$copy/.git/index" &&
			cmp -s "$proof_tmp/staged-before-$case_name" "$proof_tmp/staged-after-$case_name" &&
			grep -Fxq 'proofs: hooks changed the real repository: index' "$proof_tmp/err" &&
			grep -Fxq 'proofs: failed: hooks' "$proof_tmp/err" &&
			! grep -Eq "^proofs: .* changed the real repository: " "$proof_tmp/out" &&
			! grep -Evxq 'proofs: hooks changed the real repository: index|proofs: failed: hooks' "$proof_tmp/err"; then
			printf 'ok %s\n' "$case_name"
		else
			printf 'FAIL %s: expected exit 1, changed index bytes with identical staged contents and only an index diagnostic for hooks, got exit %s\n' "$case_name" "$runner_status"
			failed=$((failed + 1))
		fi
	elif [ "$case_name" = a_snapshot_error_fails_the_run ]; then
		if [ "$runner_status" -eq 1 ] &&
			grep -Exq 'proofs: hooks: cannot snapshot (status|tracked|untracked|ignored|index)' "$proof_tmp/err" &&
			grep -Fxq 'proofs: failed: panic_safety hooks containment' "$proof_tmp/err" &&
			! grep -Fq 'changed the real repository' "$proof_tmp/err" &&
			! grep -Fq 'changed the real repository' "$proof_tmp/out"; then
			printf 'ok %s\n' "$case_name"
		else
			printf 'FAIL %s: expected exit 1, a snapshot error for hooks and every proof failed, got exit %s\n' "$case_name" "$runner_status"
			failed=$((failed + 1))
		fi
	elif [ "$case_name" = harmless_proofs_pass_with_an_untracked_nested_checkout ]; then
		if [ "$runner_status" -eq 0 ] &&
			grep -Fxq 'containment-nested/' "$proof_tmp/untracked-lines-$case_name" &&
			! grep -Fq 'cannot snapshot' "$proof_tmp/err" &&
			! grep -Fq 'changed the real repository' "$proof_tmp/err"; then
			printf 'ok %s\n' "$case_name"
		else
			printf 'FAIL %s: expected Git to list the nested checkout and exit 0 with no snapshot error, got exit %s\n' "$case_name" "$runner_status"
			failed=$((failed + 1))
		fi
	elif [ -z "$expected_part" ] && [ "$runner_status" -eq 0 ] &&
		[ ! -e "$copy/containment-relative" ]; then
		printf 'ok %s\n' "$case_name"
	elif [ -n "$expected_part" ] && [ "$runner_status" -eq 1 ] &&
		grep -Fxq "proofs: hooks changed the real repository: $expected_part" "$proof_tmp/err" &&
		grep -Fxq 'proofs: failed: hooks' "$proof_tmp/err" &&
		! grep -Eq "^proofs: .* changed the real repository: " "$proof_tmp/out" &&
		! grep -Evxq "proofs: hooks changed the real repository: ($allowed_parts)|proofs: failed: hooks" "$proof_tmp/err"; then
		printf 'ok %s\n' "$case_name"
	else
		if [ -z "$expected_part" ]; then
			printf 'FAIL %s: expected exit 0 and no relative file in the repository, got exit %s\n' "$case_name" "$runner_status"
		else
			printf 'FAIL %s: expected exit 1 and a %s diagnostic for hooks, got exit %s\n' "$case_name" "$expected_part" "$runner_status"
		fi
		failed=$((failed + 1))
	fi
}

check_containment harmless_proofs_pass ''
check_containment a_proof_that_writes_into_the_repo_fails status
check_containment a_proof_that_creates_an_untracked_file_fails status
check_containment a_proof_that_moves_a_ref_fails refs
check_containment a_proof_that_changes_local_config_fails config
check_containment an_edit_to_an_already_dirty_tracked_file_fails tracked
check_containment an_append_to_an_existing_untracked_file_fails untracked
check_containment a_new_ignored_file_fails ignored
check_containment an_index_only_change_fails index
check_containment a_head_only_change_fails HEAD
check_containment a_write_relative_to_the_cwd_stays_out_of_the_repo ''
check_containment a_write_inside_an_ignored_folder_passes ''
check_containment a_new_empty_directory_passes ''
check_containment snapshots_leave_index_bytes_unchanged ''
check_containment a_snapshot_error_fails_the_run ''
check_containment a_proof_that_refreshes_index_stat_data_fails index
check_containment harmless_proofs_pass_with_an_untracked_nested_checkout ''

check_hooks_early_failure() {
	case_name=hooks_reports_an_early_failure
	early_count=
	case_result=ok
	for cleanup_fails in no yes; do
		copy=$proof_tmp/$case_name-$cleanup_fails
		git -c core.hooksPath="$proof_tmp/no-hooks" clone --quiet --no-local --template= -- "$repo" "$copy"
		git -C "$copy" config --local core.hooksPath "$proof_tmp/no-hooks"
		mkdir -p "$copy/tests/proof"
		git -C "$repo" -c core.safecrlf=false -c diff.autoRefreshIndex=false diff --no-ext-diff --no-textconv --binary HEAD -- tests/proof/hooks.sh >"$proof_tmp/hooks.patch"
		if [ -s "$proof_tmp/hooks.patch" ]; then
			git -C "$copy" apply "$proof_tmp/hooks.patch"
		fi
		fake_bin=$proof_tmp/fake-bin-$case_name-$cleanup_fails
		mkdir "$fake_bin"
		printf '%s\n' '#!/bin/sh' 'exit 1' >"$fake_bin/mktemp"
		chmod +x "$fake_bin/mktemp"
		if [ "$cleanup_fails" = yes ]; then
			printf '%s\n' '#!/bin/sh' 'exit 1' >"$fake_bin/rm"
			chmod +x "$fake_bin/rm"
		fi
		hooks_work=$proof_tmp/work-$case_name-$cleanup_fails
		mkdir "$hooks_work"
		hooks_status=0
		(
			cd "$copy" || exit 2
			PATH=$fake_bin:$PATH TMPDIR=$hooks_work sh tests/proof/hooks.sh
		) >"$proof_tmp/out" 2>"$proof_tmp/err" || hooks_status=$?
		hooks_count=$(awk '/^hooks: [0-9]+ failed$/ { n++; c = $2 + 0 } { l = $0 } END { if (n == 1 && c > 0 && l ~ /^hooks: [0-9]+ failed$/) print c }' "$proof_tmp/out")
		if [ "$hooks_status" -eq 0 ] || [ -z "$hooks_count" ]; then
			case_result="expected a non-zero exit and exactly one final positive hooks summary with cleanup failing: $cleanup_fails, got exit $hooks_status"
			break
		fi
		if [ "$cleanup_fails" = no ]; then
			early_count=$hooks_count
		elif [ "$hooks_count" -ne $((early_count + 1)) ]; then
			case_result="expected the failed cleanup to raise the hooks count from $early_count to $((early_count + 1)), got $hooks_count"
		fi
	done
	if [ "$case_result" = ok ]; then
		printf 'ok %s\n' "$case_name"
	else
		printf 'FAIL %s: %s\n' "$case_name" "$case_result"
		failed=$((failed + 1))
	fi
}

check_hooks_early_failure

printf 'containment: %s failed\n' "$failed"
[ "$failed" -eq 0 ]
