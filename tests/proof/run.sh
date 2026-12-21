set -eu
LC_ALL=C
# EXTERNAL: https://git-scm.com/docs/git#Documentation/git.txt-GITOPTIONALLOCKS prevent status from refreshing the real index
GIT_OPTIONAL_LOCKS=0
export LC_ALL GIT_OPTIONAL_LOCKS

script_dir=$(dirname -- "$0")
proof_dir=$(CDPATH='' cd -- "$script_dir" && pwd)
repo=$(git -C "$proof_dir" rev-parse --show-toplevel)
repo=$(CDPATH='' cd -- "$repo" && pwd -P)
temp_base=$(CDPATH='' cd -- "${TMPDIR:-/tmp}" && pwd -P)
case $temp_base in
"$repo" | "$repo"/*) exit 1 ;;
esac
runner_tmp=$(mktemp -d "$temp_base/proofs.XXXXXXXX")
trap 'rm -rf "$runner_tmp"' EXIT

offline_snapshot=
case $# in
0) ;;
2)
	[ "$1" = --offline-snapshot ] || exit 2
	case $2 in
	/*) offline_snapshot=$2 ;;
	*) exit 2 ;;
	esac
	;;
*) exit 2 ;;
esac

parts='status tracked untracked ignored index HEAD refs config'

snapshot_part() {
	snapshot_dir=$1
	# EXTERNAL: https://git-scm.com/docs/git#Documentation/git.txt---no-lazy-fetch prevent missing objects from being fetched into the real repository
	export GIT_NO_LAZY_FETCH=1
	# EXTERNAL: https://git-scm.com/docs/git-config#Documentation/git-config.txt-corefsmonitor prevent snapshot reads from starting a filesystem monitor
	export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.fsmonitor GIT_CONFIG_VALUE_0=false
	case $2 in
	status)
		git -C "$repo" status --porcelain=v1 -z --untracked-files=all
		;;
	tracked)
		index_path=$(git -C "$repo" rev-parse --path-format=absolute --git-path index)
		cp -- "$index_path" "$snapshot_dir/tracked-index"
		# EXTERNAL: https://git-scm.com/docs/git#Documentation/git.txt-GITINDEXFILE diff refreshes only the copied index
		GIT_INDEX_FILE=$snapshot_dir/tracked-index git -C "$repo" diff --no-ext-diff --no-textconv --binary HEAD --
		;;
	untracked)
		git -C "$repo" ls-files -o --exclude-standard -z >"$snapshot_dir/untracked-paths"
		cat "$snapshot_dir/untracked-paths"
		if [ -s "$snapshot_dir/untracked-paths" ]; then
			xargs -0 sh -c 'repo=$1; shift; for path do shift; case $path in */) ;; *) set -- "$@" "$path" ;; esac; done; [ "$#" -eq 0 ] || git -C "$repo" hash-object --no-filters -- "$@"' sh "$repo" <"$snapshot_dir/untracked-paths"
		fi
		;;
	ignored)
		git -C "$repo" ls-files -o -i --exclude-standard --directory -z
		;;
	index)
		index_path=$(git -C "$repo" rev-parse --path-format=absolute --git-path index)
		cat -- "$index_path"
		;;
	HEAD)
		git -C "$repo" rev-parse --verify HEAD
		git -C "$repo" symbolic-ref -q HEAD || [ "$?" -eq 1 ]
		;;
	refs)
		git -C "$repo" for-each-ref
		;;
	config)
		git -C "$repo" config --local --list
		;;
	*)
		exit 1
		;;
	esac
}

snapshot() {
	for part in $parts; do
		snapshot_part "$1" "$part" >"$1/$part" 2>/dev/null &
		if ! wait "$!"; then
			rm -f "$1/$part"
			printf 'proofs: %s: cannot snapshot %s\n' "$proof" "$part" >&2
			proof_failed=yes
		fi
	done
}

failed=
for proof in panic_safety hooks containment; do
	proof_work=$runner_tmp/$proof
	before=$runner_tmp/$proof-before
	after=$runner_tmp/$proof-after
	mkdir "$proof_work" "$before" "$after"
	proof_failed=
	snapshot "$before"
	if ! (
		cd "$proof_work" || exit 1
		if [ "$proof" = hooks ] && [ -n "$offline_snapshot" ]; then
			sh "$proof_dir/$proof.sh" "$offline_snapshot"
		else
			sh "$proof_dir/$proof.sh"
		fi
	); then
		proof_failed=yes
	fi
	snapshot "$after"
	for part in $parts; do
		if [ ! -f "$before/$part" ] || [ ! -f "$after/$part" ]; then
			continue
		fi
		comparison=0
		cmp -s "$before/$part" "$after/$part" || comparison=$?
		case $comparison in
		0) ;;
		1)
			printf 'proofs: %s changed the real repository: %s\n' "$proof" "$part" >&2
			proof_failed=yes
			;;
		*)
			printf 'proofs: %s: cannot snapshot %s\n' "$proof" "$part" >&2
			proof_failed=yes
			;;
		esac
	done
	if [ -n "$proof_failed" ]; then
		failed=${failed:+$failed }$proof
	fi
done

if [ -n "$failed" ]; then
	printf 'proofs: failed: %s\n' "$failed" >&2
	exit 1
fi
