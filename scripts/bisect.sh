set -eu
LC_ALL=C
export LC_ALL
. "${0%/*}/git-env.sh"

usage() {
	printf 'bisect: expected step CMD... or run GOOD BAD CMD...\n' >&2
	exit 2
}

case ${1:-} in
step)
	[ "$#" -ge 2 ] || usage
	shift
	commit=$(git cat-file commit HEAD)
	case "
${commit#*"

"}" in
	*'
Red: '*) exit 125 ;;
	esac
	exec "$@"
	;;
run)
	[ "$#" -ge 4 ] || usage
	good=$2
	bad=$3
	shift 3
	tmp=$(mktemp -d)
	trap 'rm -f "$tmp/step.sh" "$tmp/git-env.sh"; rmdir "$tmp"' EXIT
	cp "$0" "$tmp/step.sh"
	cp "${0%/*}/git-env.sh" "$tmp"
	git bisect start "$bad" "$good" --
	git bisect run sh "$tmp/step.sh" step "$@"
	;;
*) usage ;;
esac
