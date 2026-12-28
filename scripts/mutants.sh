set -eu
LC_ALL=C
export LC_ALL

mutants_root=${0%/*}/..
exec "$mutants_root/target/debug/judge" mutants "$mutants_root/.config/pins.txt" "$@"
