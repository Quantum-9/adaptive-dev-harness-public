set -eu
LC_ALL=C
export LC_ALL

pins_nl='
'

pins_fail() {
	printf 'pins: %s\n' "$1" >&2
	exit 1
}

pins_need_tool() {
	case $1 in
	rustup | just | cargo-nextest | cargo-deny | shellcheck | shfmt | actionlint | cargo-mutants | kani | tlc | temurin-jre) ;;
	*) pins_fail "$2" ;;
	esac
}

pins_need_triple() {
	case $1 in
	x86_64-unknown-linux-gnu | x86_64-pc-windows-msvc | aarch64-apple-darwin) ;;
	*) pins_fail "$2" ;;
	esac
}

pins_need_version() {
	pins_number=$2
	if [ "$1" = temurin-jre ]; then
		case $2 in
		*[!0-9.+]*) pins_fail "$3" ;;
		*+*+* | *+ | *+*[!0-9]*) pins_fail "$3" ;;
		*+*) pins_number=${2%+*} ;;
		*) pins_fail "$3" ;;
		esac
		case $pins_number in
		*.*.*.*.* | *.) pins_fail "$3" ;;
		*.*.*.*) pins_number=${pins_number%.*} ;;
		*) ;;
		esac
	fi
	case $pins_number in
	*[!0-9.]* | *..* | *.*.*.*) pins_fail "$3" ;;
	[0-9]*.[0-9]*.[0-9]*) ;;
	*) pins_fail "$3" ;;
	esac
}

pins_load() {
	pins_loaded=
	pins_data=
	pins_file=${1:-}
	[ -f "$pins_file" ] || pins_fail "cannot read $pins_file"
	pins_text=$(cat 2>/dev/null <"$pins_file" && printf x) || pins_fail "cannot read $pins_file"
	pins_text=${pins_text%x}
	pins_new=$pins_nl
	pins_n=0
	while [ -n "$pins_text" ]; do
		pins_raw=${pins_text%%"$pins_nl"*}
		pins_text=${pins_text#"$pins_raw"}
		pins_text=${pins_text#"$pins_nl"}
		pins_n=$((pins_n + 1))
		pins_where="$pins_file:$pins_n"
		IFS=' ' read -r pins_tool pins_version pins_triple pins_sha256 pins_rest <<EOF
$pins_raw
EOF
		[ -n "$pins_sha256" ] && [ -z "$pins_rest" ] || pins_fail "$pins_where: expected 4 fields"
		pins_need_tool "$pins_tool" "$pins_where: unknown tool '$pins_tool'"
		pins_need_triple "$pins_triple" "$pins_where: unknown triple '$pins_triple'"
		pins_need_version "$pins_tool" "$pins_version" "$pins_where: bad version '$pins_version'"
		case $pins_sha256 in
		*[!0-9a-f]*) pins_fail "$pins_where: bad sha256" ;;
		*) [ "${#pins_sha256}" -eq 64 ] || pins_fail "$pins_where: bad sha256" ;;
		esac
		case $pins_new in
		*"$pins_nl$pins_tool $pins_triple "*) pins_fail "$pins_where: duplicate pin for $pins_tool $pins_triple" ;;
		*) ;;
		esac
		pins_new="$pins_new$pins_tool $pins_triple $pins_version $pins_sha256$pins_nl"
	done
	pins_data=$pins_new
	pins_loaded=1
}

pins_lookup() {
	[ -n "${pins_loaded:-}" ] || pins_fail "not loaded"
	[ "$#" -eq 2 ] || pins_fail "no pin for $*"
	pins_need_tool "$1" "no pin for $1 $2"
	pins_need_triple "$2" "no pin for $1 $2"
	pins_found=${pins_data#*"$pins_nl$1 $2 "}
	[ "$pins_found" != "$pins_data" ] || pins_fail "no pin for $1 $2"
	pins_found=${pins_found%%"$pins_nl"*}
}

pins_version() {
	pins_lookup "$@"
	printf '%s\n' "${pins_found%% *}"
}

pins_sha256() {
	pins_lookup "$@"
	printf '%s\n' "${pins_found#* }"
}
