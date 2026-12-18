set -eu
exec "${0%/*}/../target/debug/judge" red-first "$@"
