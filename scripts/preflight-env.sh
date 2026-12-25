set -eu
LC_ALL=C
export LC_ALL

preflight_fail() {
	printf 'preflight: %s\n' "$1" >&2
	exit 1
}

if [ "$#" -ne 0 ]; then
	printf 'preflight: expected no arguments\n' >&2
	exit 2
fi
preflight_os=$(uname -s) || preflight_os=
preflight_windows=
case $preflight_os in
'') preflight_fail 'cannot tell which system this is. Check that uname works' ;;
MINGW* | MSYS* | CYGWIN*) preflight_windows=1 ;;
*) ;;
esac

preflight_status=0
preflight_count=$(awk -v windows="$preflight_windows" '
	function full(path) {
		return path == "" || path ~ /^\// || windows && path ~ /^([A-Za-z]:[\\\/]|\\\\)/
	}
	BEGIN {
		for (name in ENVIRON) {
			count++
			upper = toupper(name)
			if (upper !~ /^(CARGO|RUST_|RUSTC|RUSTDOC|RUSTFLAGS|RUSTFMT|RUSTUP|CLIPPY|NEXTEST|PROPTEST|KANI|JUST)/ && upper != "SHELLCHECK_OPTS" && upper != "SYSROOT") continue
			if (name == "CARGO_NET_OFFLINE" || name == "CARGO_BUILD_JOBS" || name == "RUSTUP_AUTO_INSTALL" && ENVIRON[name] == "0") continue
			why = " is set and can change what the checks do. Unset it: unset " name
			if (name == "CARGO_HOME" || name == "RUSTUP_HOME") {
				if (full(ENVIRON[name])) continue
				why = " is not a full path. Give the full path or unset it"
			}
			print "preflight: " name why | "sort >&2"
			bad = 1
		}
		if (bad) {
			close("sort >&2")
			exit 3
		}
		print count + 0
	}
') || preflight_status=$?
case $preflight_status-$preflight_count in
3-*) exit 1 ;;
0-0* | 0- | 0-*[!0-9]* | [!0]*) preflight_fail 'cannot read the environment. Check that awk works' ;;
*) ;;
esac
printf 'pass environment: %s variables\n' "$preflight_count"
