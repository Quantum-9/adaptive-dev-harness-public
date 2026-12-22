proof_platform() {
	case $1 in
	Linux-x86_64) printf 'x86_64-unknown-linux-gnu\n' ;;
	Darwin-arm64) printf 'aarch64-apple-darwin\n' ;;
	MINGW*-x86_64 | MSYS*-x86_64) printf 'x86_64-pc-windows-msvc\n' ;;
	*) ;;
	esac
}

proof_quoted() {
	case $1 in
	*..*) return 0 ;;
	docs/*.md | tests/*.spec.md) [ -f "$1" ] || return 0 ;;
	*) return 0 ;;
	esac
	proof_text=$2 awk '
		function plain(s) { gsub(/[ \t\r\n]+/, " ", s); sub(/^ /, "", s); sub(/ $/, "", s); return s }
		{ all = all " " $0 }
		END {
			text = plain(ENVIRON["proof_text"])
			if (text != "" && index(plain(all), text)) print "yes"
		}
	' "$1"
}
