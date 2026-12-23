set -eu
LC_ALL=C
export LC_ALL

if [ $# -ne 0 ]; then
	printf 'kani: expected no arguments\n' >&2
	exit 2
fi

kani_fail() {
	printf 'FAIL kani: %s\n' "$1" >&2
	exit 1
}

kani_names=$(awk 'BEGIN {
	for (name in ENVIRON)
		if (name != "RUSTUP_HOME" && toupper(name) ~ /^(GIT_|CARGO|RUST|KANI)[A-Z0-9_]*$/) print name
}')
for kani_name in $kani_names; do
	unset "$kani_name"
done
GIT_NO_REPLACE_OBJECTS=1
GIT_GRAFT_FILE=/dev/null/none
GIT_CONFIG_NOSYSTEM=1
GIT_CONFIG_GLOBAL=/dev/null
export GIT_NO_REPLACE_OBJECTS GIT_GRAFT_FILE GIT_CONFIG_NOSYSTEM GIT_CONFIG_GLOBAL

kani_head=$(git rev-parse --verify 'HEAD^{commit}')
kani_run=$(mktemp -d "${TMPDIR:-/tmp}/kani.XXXXXXXXXX")
kani_run=$(CDPATH='' cd -- "$kani_run" && pwd -P)
kani_above=$kani_run
while [ -n "$kani_above" ]; do
	kani_above=${kani_above%/*}
	for kani_file in "$kani_above/.cargo/config" "$kani_above/.cargo/config.toml"; do
		[ ! -e "$kani_file" ] || kani_fail "$kani_file would change the build"
	done
done

git -c core.quotePath=false ls-tree -r "$kani_head" >"$kani_run/tree"
kani_odd=$(awk '$1 !~ /^100(644|755)$/ { sub(/^[^\t]*\t/, ""); print; exit }' "$kani_run/tree")
[ -z "$kani_odd" ] || kani_fail "$kani_odd is not an ordinary file"
kani_steers=$(awk '{ sub(/^[^\t]*\t/, "") } tolower($0) ~ /(^|\/)\.cargo\/|^target\// { print; exit }' "$kani_run/tree")
[ -z "$kani_steers" ] || kani_fail "$kani_steers would change the build"
git -c tar.umask=0022 archive --format=tar --output="$kani_run/head.tar" "$kani_head"
mkdir "$kani_run/all"
tar -xf "$kani_run/head.tar" -C "$kani_run/all"
awk '{ print $3 }' "$kani_run/tree" >"$kani_run/blobs"
kani_dir=$kani_run/all awk '{ sub(/^[^\t]*\t/, ""); print ENVIRON["kani_dir"] "/" $0 }' "$kani_run/tree" >"$kani_run/files"
if ! git hash-object --no-filters --stdin-paths <"$kani_run/files" >"$kani_run/hashes" 2>"$kani_run/hash.log" ||
	! cmp -s "$kani_run/blobs" "$kani_run/hashes"; then
	kani_fail 'the copy differs from HEAD'
fi
cmp -s "$0" "$kani_run/all/scripts/kani.sh" || kani_fail 'scripts/kani.sh differs from HEAD'

mkdir -p target/proof-tools
kani_tools=$(CDPATH='' cd -- target/proof-tools && pwd -P)
CARGO_HOME=$kani_run/cargo
export CARGO_HOME
cd "$kani_run/all"
exec sh scripts/kani-proofs.sh "$kani_run" "$kani_tools"
