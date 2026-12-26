set -eu
. "${0%/*}/preflight-env.sh"
. "${0%/*}/toolchain.sh"

preflight_lf='
'
preflight_seen=$preflight_lf
preflight_paths=0
preflight_bad=

preflight_report() {
	printf 'preflight: %s\n' "$1" >&2
	preflight_bad=1
}

preflight_look() {
	case $preflight_seen in
	*"$preflight_lf$1$preflight_lf"*) return 0 ;;
	*) ;;
	esac
	preflight_seen=$preflight_seen$1$preflight_lf
	preflight_paths=$((preflight_paths + 1))
	if [ -e "$1" ] || [ -L "$1" ]; then
		preflight_report "$1 can $2"
	fi
}

preflight_cargo() {
	for preflight_name in config config.toml; do
		preflight_look "$1/$preflight_name" 'change how Cargo builds. Move it away while the checks run'
	done
}

preflight_nextest() {
	preflight_look "$1/nextest/config.toml" 'change how nextest runs. Move it away while the checks run'
}

preflight_deny() {
	for preflight_name in deny.exceptions.toml .deny.exceptions.toml .cargo/deny.exceptions.toml .config/deny.exceptions.toml; do
		preflight_look "$1/$preflight_name" 'allow more licences. Move it away, or put the exception into deny.toml'
	done
}

preflight_form() {
	preflight_path=$1
	if [ -n "$preflight_windows" ]; then
		preflight_path=$(cygpath -m -l "$1") || exit 1
	fi
	while [ "$preflight_path" != "${preflight_path%/}" ]; do
		preflight_path=${preflight_path%/}
	done
}

preflight_climb() {
	preflight_form "$2"
	preflight_top=
	case $preflight_windows$preflight_path in
	1//*/*)
		preflight_share=${preflight_path#//*/}
		preflight_top=${preflight_path%"$preflight_share"}${preflight_share%%/*}
		;;
	*) ;;
	esac
	while :; do
		case $1 in
		cargo) preflight_cargo "$preflight_path/.cargo" ;;
		*) preflight_deny "$preflight_path" ;;
		esac
		[ "$preflight_path" != "$preflight_top" ] || return 0
		case $preflight_path in
		*/*) preflight_path=${preflight_path%/*} ;;
		*) return 0 ;;
		esac
	done
}

preflight_temp() {
	if ! preflight_real=$(CDPATH='' cd -- "$2" 2>/dev/null && pwd -P); then
		preflight_report "$1 names no folder. Create it or unset $1"
		return 0
	fi
	preflight_climb cargo "$preflight_real"
	[ -z "$preflight_windows" ] || preflight_climb cargo "$2"
}

preflight_root=$(pwd -P)
preflight_climb cargo "$preflight_root"
[ -z "$preflight_windows" ] || preflight_climb cargo "$PWD"
if [ "$preflight_os" = Darwin ] && [ -z "${TMPDIR:-}" ]; then
	preflight_report "TMPDIR is not set, so the temp folder cannot be found. Set it: export TMPDIR=\"\$(getconf DARWIN_USER_TEMP_DIR)\""
else
	preflight_temp TMPDIR "${TMPDIR:-/tmp}"
fi
preflight_user=${HOME:-}
if [ -n "$preflight_windows" ]; then
	[ -z "${TMP:-}" ] || preflight_temp TMP "$TMP"
	[ -z "${TEMP:-}" ] || preflight_temp TEMP "$TEMP"
	preflight_user=${USERPROFILE:-}
fi
[ -n "${HOME:-}" ] || preflight_report 'HOME is not set, so personal settings cannot be found. Set it to your home folder'
if [ -n "$preflight_windows" ] && [ -z "$preflight_user" ]; then
	preflight_report 'USERPROFILE is not set, so personal settings cannot be found. Set it to your home folder'
fi

if [ -n "${CARGO_HOME:-}" ]; then
	preflight_form "$CARGO_HOME"
	preflight_cargo "$preflight_path"
elif [ -n "$preflight_user" ]; then
	preflight_form "$preflight_user"
	preflight_cargo "$preflight_path/.cargo"
fi

preflight_climb deny "$preflight_root"
[ -z "$preflight_windows" ] || preflight_climb deny "$PWD"

if [ -n "${XDG_CONFIG_HOME:-}" ]; then
	preflight_form "$XDG_CONFIG_HOME"
	preflight_nextest "$preflight_path"
fi
if [ -n "${HOME:-}" ]; then
	preflight_form "$HOME"
	preflight_nextest "$preflight_path/.config"
fi
if [ -n "$preflight_windows" ]; then
	if [ -n "${APPDATA:-}" ]; then
		preflight_form "$APPDATA"
		preflight_nextest "$preflight_path"
	fi
	if [ -n "$preflight_user" ]; then
		preflight_form "$preflight_user"
		preflight_nextest "$preflight_path/.config"
	fi
fi

if ! preflight_said=$(RUSTUP_AUTO_INSTALL=0 rustup show active-toolchain 2>/dev/null); then
	preflight_said=
fi
toolchain_read "$preflight_said"
[ -n "$toolchain_line" ] || preflight_fail "'rustup show active-toolchain' failed. Run sh scripts/setup.sh and add the folder that it prints to PATH"
toolchain_check preflight
[ -z "$preflight_bad" ] || exit 1
printf 'pass preflight: %s paths\n' "$preflight_paths"
