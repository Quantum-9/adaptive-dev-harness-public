set -eu
LC_ALL=C
export LC_ALL

unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_CONFIG GIT_CONFIG_COUNT GIT_CONFIG_PARAMETERS GIT_DIR GIT_GRAFT_FILE GIT_IMPLICIT_WORK_TREE GIT_INDEX_FILE GIT_NO_REPLACE_OBJECTS GIT_OBJECT_DIRECTORY GIT_PREFIX GIT_REPLACE_REF_BASE GIT_SHALLOW_FILE GIT_WORK_TREE TAR_OPTIONS

proof_failed=0
proof_tmp=$(mktemp -d)
trap 'rm -rf "$proof_tmp"' EXIT

proof_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo=$(git -C "$proof_dir" rev-parse --show-toplevel)
cd "$proof_tmp"

proof_copy_files() {
	if ! git -C "$1" ls-files -z >"$proof_tmp/files"; then
		printf 'FAIL: git ls-files failed\n' >&2
		return 1
	fi
	git -C "$1" -c core.autocrlf=false checkout-index -f --prefix="$2/" -z --stdin <"$proof_tmp/files"
}

proof_case=copies_a_tracked_file_with_a_non_ascii_name
proof_name=$(printf 'scripts/caf\303\251.sh')
mkdir -p "$proof_tmp/paths/src/scripts" "$proof_tmp/paths/dst"
(
	cd "$proof_tmp/paths/src"
	git init -q --template=
	git config --local core.quotePath true
	git config --local core.autocrlf false
	printf 'tracked content\n' >"$proof_tmp/paths/src/$proof_name"
	git -c core.hooksPath="$proof_tmp/paths/dst" add -- "$proof_name"
)
proof_copy_status=$(
	set +e
	proof_copy_files "$proof_tmp/paths/src" "$proof_tmp/paths/dst" >"$proof_tmp/out" 2>&1
	printf '%s\n' "$?"
)
if [ "$proof_copy_status" -eq 0 ] &&
	cmp -s "$proof_tmp/paths/src/$proof_name" "$proof_tmp/paths/dst/$proof_name"; then
	printf 'ok %s\n' "$proof_case"
else
	printf 'FAIL %s: tracked file was not copied with its original name and contents\n' "$proof_case"
	proof_failed=$((proof_failed + 1))
fi

mkdir "$proof_tmp/ws"
proof_copy_files "$repo" "$proof_tmp/ws"
git -C "$repo" -c core.safecrlf=false -c diff.autoRefreshIndex=false diff --no-ext-diff --no-textconv --binary >"$proof_tmp/worktree.patch"
if [ -s "$proof_tmp/worktree.patch" ]; then
	git -C "$proof_tmp/ws" -c core.autocrlf=false apply "$proof_tmp/worktree.patch"
fi
cd "$proof_tmp/ws"
CARGO_TARGET_DIR=$proof_tmp/target
export CARGO_TARGET_DIR

proof_fail() {
	printf 'FAIL %s: %s\n' "$1" "$2"
	proof_failed=$((proof_failed + 1))
}

proof_clippy() {
	printf '%s\n' "$3" >"$proof_tmp/ws"/crates/harness/src/main.rs
	if cargo clippy --locked --workspace --all-targets -- -D warnings >"$proof_tmp/out" 2>&1; then
		proof_status=0
	else
		proof_status=$?
	fi
	if [ "$2" = pass ] && [ "$proof_status" -eq 0 ]; then
		printf 'ok %s\n' "$1"
	elif [ "$2" = pass ]; then
		proof_fail "$1" "clippy failed"
	elif [ "$proof_status" -eq 0 ]; then
		proof_fail "$1" "clippy passed"
	elif grep -q '#indexing_slicing' "$proof_tmp/out"; then
		printf 'ok %s\n' "$1"
	else
		proof_fail "$1" "clippy failed without naming indexing_slicing"
	fi
}

proof_overflow() {
	proof_overflow_case=$1
	proof_overflow_expected=$2
	shift 2
	if cargo run --locked --quiet --bin harness "$@" >"$proof_tmp/out" 2>&1; then
		proof_status=0
	else
		proof_status=$?
	fi
	if [ "$proof_overflow_expected" = wraps ] && [ "$proof_status" -eq 0 ]; then
		printf 'ok %s\n' "$proof_overflow_case"
	elif [ "$proof_overflow_expected" = wraps ]; then
		proof_fail "$proof_overflow_case" "expected a silent wrap"
	elif [ "$proof_status" -ne 0 ] && grep -q 'attempt to add with overflow' "$proof_tmp/out"; then
		printf 'ok %s\n' "$proof_overflow_case"
	else
		proof_fail "$proof_overflow_case" "expected an overflow panic"
	fi
}

proof_vec='use std::hint::black_box;

fn main() {
    let values = black_box(vec![1_u8, 2]);
    black_box(INDEX);
}'
proof_vec_head=${proof_vec%%INDEX*}
proof_vec_tail=${proof_vec#*INDEX}
proof_map='use std::collections::HashMap;
use std::hint::black_box;

fn main() {
    let map: HashMap<u8, u8> = black_box(HashMap::new());
    black_box(INDEX);
}'
proof_map_head=${proof_map%%INDEX*}
proof_map_tail=${proof_map#*INDEX}

proof_clippy indexing_a_vec_is_denied deny "${proof_vec_head}values[1]$proof_vec_tail"
proof_clippy control_vec_get_passes pass "${proof_vec_head}values.get(1)$proof_vec_tail"
proof_clippy slicing_a_vec_is_denied deny "$proof_vec_head&values[0..1]$proof_vec_tail"
proof_clippy control_vec_get_range_passes pass "${proof_vec_head}values.get(0..1)$proof_vec_tail"
proof_clippy indexing_a_hashmap_is_denied deny "${proof_map_head}map[&1]$proof_map_tail"
proof_clippy control_hashmap_get_passes pass "${proof_map_head}map.get(&1)$proof_map_tail"
proof_clippy indexing_in_tests_is_allowed pass 'fn main() {}

#[cfg(test)]
mod tests {
    #[test]
    fn indexing_is_allowed_in_tests() {
        let values = std::hint::black_box(vec![1_u8, 2]);
        let map = std::collections::HashMap::from([(1_u8, 2_u8)]);
        assert_eq!(values[0], 1);
        assert_eq!(&values[0..1], &[1]);
        assert_eq!(map[&1], 2);
    }
}'

printf '%s\n' 'use std::hint::black_box;

fn main() {
    let max = black_box(u8::MAX);
    black_box(max + black_box(1));
}' >"$proof_tmp/ws"/crates/harness/src/main.rs
proof_overflow dev_overflow_panics panics
proof_overflow release_overflow_panics panics --release
CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=false
export CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS
proof_overflow control_release_overflow_wraps_without_the_setting wraps --release
unset CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS

printf 'panic safety: %s failed\n' "$proof_failed"
[ "$proof_failed" -eq 0 ]
