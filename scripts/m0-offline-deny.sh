set -eu
LC_ALL=C
export LC_ALL

fail() {
	printf 'offline-ci: %s\n' "$1" >&2
	exit 1
}

[ "$#" -eq 1 ] || fail 'snapshot argument is required'
case $1 in
/*) ;;
*) fail 'snapshot path must be absolute' ;;
esac
[ -f "$1" ] && [ ! -L "$1" ] || fail 'snapshot is missing or not a regular file'
host_os=$(uname -s) || fail 'cannot identify the operating system'
[ "$host_os" = Linux ] || fail 'requires the Linux disposable cleanroom'

stamp=1797513823
now=$(date -u +%s) || fail 'snapshot clock unavailable'
case $now in
'' | *[!0-9]*) fail 'snapshot clock invalid' ;;
esac
[ "$now" -ge "$stamp" ] || fail 'snapshot date is in the future'
[ "$now" -le "$((stamp + 604800))" ] || fail 'snapshot is stale'

case ${TMPDIR:-} in
/*) ;;
*) fail 'requires an explicit absolute private TMPDIR' ;;
esac
parent=$(CDPATH='' cd -P -- "$TMPDIR" && pwd -P) || fail 'private TMPDIR unavailable'
[ "$parent" = "$TMPDIR" ] || fail 'TMPDIR must be canonical'
owner=$(id -u) || fail 'cannot identify private TMPDIR owner'
identity=$(stat -c '%u:%a' -- "$parent") || fail 'cannot inspect private TMPDIR'
[ "$identity" = "$owner:700" ] || fail 'TMPDIR must be user-owned and mode 0700'

umask 077
scratch=$(mktemp -d -- "$parent/m0-offline-deny.XXXXXXXX") || fail 'cannot allocate private scratch'
trap 'rm -rf -- "$scratch"' 0
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

archive=$scratch/snapshot.tar
cp -- "$1" "$archive" || fail 'snapshot copy failed'
digest=$(sha256sum <"$archive") || fail 'snapshot checksum failed'
[ "${digest%% *}" = 6ddb9a8db5e07c223d8cc2b34ced4b5318d3b9fe90a0e1b732eb89984022f350 ] ||
	fail 'snapshot checksum did not match approved input'

cargo_home=$scratch/cargo-home
db=$cargo_home/advisory-dbs/advisory-db-3157b0e258782691
mkdir -p -- "$db"
tar --no-same-owner --no-same-permissions -xf "$archive" -C "$db" || fail 'snapshot extraction failed'

set -- env -i "PATH=$PATH" LC_ALL=C GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
	GIT_NO_REPLACE_OBJECTS=1 git -C "$db"

head=$("$@" rev-parse --verify HEAD) || fail 'snapshot commit unavailable'
[ "$head" = 79da0be5562ad9d0ef2455b2ec0144c376375db4 ] || fail 'snapshot commit did not match approved input'
tree=$("$@" rev-parse --verify 'HEAD^{tree}') || fail 'snapshot tree unavailable'
[ "$tree" = 826f2118ae0f855cb0d297ba55683a8e6423f66f ] || fail 'snapshot tree did not match approved input'
epoch=$("$@" show -s --format=%ct "$head") || fail 'snapshot timestamp unavailable'
[ "$epoch" = "$stamp" ] || fail 'snapshot timestamp did not match approved input'
origin=$("$@" config --local --get remote.origin.url) || fail 'snapshot origin unavailable'
[ "$origin" = https://github.com/RustSec/advisory-db ] || fail 'snapshot origin did not match approved input'

registry=/home/agent/.cargo/registry
[ -d "$registry" ] && [ ! -L "$registry" ] || fail 'cleanroom Cargo registry cache unavailable'
ln -s -- "$registry" "$cargo_home/registry"
printf 'offline-ci: verified RustSec snapshot %s (offline evidence only)\n' "$head"
CARGO_HOME=$cargo_home cargo deny --offline --locked check -D warnings
printf 'pass deny\n'
