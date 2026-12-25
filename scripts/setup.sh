set -eu
# EXTERNAL: https://rust-lang.github.io/rustup/environment-variables.html Prevent implicit toolchain installs during version checks.
RUSTUP_AUTO_INSTALL=0
export RUSTUP_AUTO_INSTALL
case $0 in
*/*) setup_dir=${0%/*} ;;
*) setup_dir=. ;;
esac
. "$setup_dir/pins.sh"
. "$setup_dir/git-env.sh"

setup_tab=$(printf '\t')
setup_cr=$(printf '\r')
setup_log=target/setup/setup.log

setup_fail() {
	printf 'setup: %s\n' "$1" >&2
	exit 1
}

setup_failed() {
	printf "setup: '%s' failed: last 40 lines of %s\n" "$*" "$setup_log" >&2
	tail -n 40 "$setup_log" >&2
	exit 1
}

setup_run() {
	"$@" >>"$setup_log" 2>&1 || setup_failed "$@"
}

setup_capture() {
	"$@" >"$setup_tmp/out" 2>>"$setup_log" || setup_failed "$@"
}

setup_version() {
	setup_label=$1
	setup_rule=$2
	setup_want=$3
	shift 3
	setup_capture "$@"
	setup_lines=0
	setup_line=
	setup_line2=
	while IFS= read -r setup_l || [ -n "$setup_l" ]; do
		setup_lines=$((setup_lines + 1))
		setup_l=${setup_l%"$setup_cr"}
		[ "$setup_lines" -ne 1 ] || setup_line=$setup_l
		[ "$setup_lines" -ne 2 ] || setup_line2=$setup_l
	done <"$setup_tmp/out"
	case $setup_rule in
	word)
		case " $setup_line " in
		*" $setup_want "*) return 0 ;;
		*) ;;
		esac
		;;
	prefix)
		case $setup_line in
		"$setup_want"*) return 0 ;;
		*) setup_want="$setup_want*" ;;
		esac
		;;
	line2)
		[ "$setup_line2" != "$setup_want" ] || return 0
		setup_line=$setup_line2
		;;
	whole)
		[ "$setup_lines" -le 1 ] || setup_fail "$setup_label: '$*' printed more than one line, expected '$setup_want'"
		[ "$setup_line" != "$setup_want" ] || return 0
		;;
	*) setup_fail "unknown version rule '$setup_rule'" ;;
	esac
	setup_fail "$setup_label: '$*' printed '$setup_line', expected '$setup_want'"
}

setup_field() {
	setup_value=
	while IFS= read -r setup_l || [ -n "$setup_l" ]; do
		setup_l=${setup_l%"$setup_cr"}
		case $setup_l in
		"$1: "*) setup_value=${setup_l#"$1: "} ;;
		*) ;;
		esac
	done <"$setup_tmp/out"
}

setup_asset() {
	setup_v=$(pins_version "$1" "$setup_triple")
	setup_sha=$(pins_sha256 "$1" "$setup_triple")
	setup_inside=$1$setup_exe
	setup_rule=word
	setup_want=$setup_v
	setup_sub=
	case $1 in
	rustup)
		setup_url=https://static.rust-lang.org/rustup/archive/$setup_v/$setup_triple/rustup-init$setup_exe
		setup_rule=prefix
		setup_want="rustup $setup_v ("
		;;
	just) setup_url=$setup_gh/casey/just/releases/download/$setup_v/just-$setup_v-$setup_just ;;
	cargo-nextest)
		setup_url=$setup_gh/nextest-rs/nextest/releases/download/cargo-nextest-$setup_v/cargo-nextest-$setup_v-$setup_nextest.tar.gz
		setup_sub=nextest
		;;
	cargo-deny)
		setup_url=$setup_gh/EmbarkStudios/cargo-deny/releases/download/$setup_v/cargo-deny-$setup_v-$setup_deny.tar.gz
		setup_inside=cargo-deny-$setup_v-$setup_deny/cargo-deny$setup_exe
		;;
	shellcheck)
		setup_url=$setup_gh/koalaman/shellcheck/releases/download/v$setup_v/shellcheck-v$setup_v.$setup_sc
		[ -n "$setup_exe" ] || setup_inside=shellcheck-v$setup_v/shellcheck
		setup_rule=line2
		setup_want="version: $setup_v"
		;;
	shfmt)
		setup_url=$setup_gh/mvdan/sh/releases/download/v$setup_v/shfmt_v${setup_v}_$setup_shfmt
		setup_rule=whole
		setup_want=v$setup_v
		;;
	actionlint) setup_url=$setup_gh/rhysd/actionlint/releases/download/v$setup_v/actionlint_${setup_v}_$setup_al ;;
	cargo-mutants)
		setup_url=$setup_gh/sourcefrog/cargo-mutants/releases/download/v$setup_v/cargo-mutants-$setup_triple.$setup_cm
		setup_sub=mutants
		;;
	*) setup_fail "unknown tool '$1'" ;;
	esac
	setup_file=$setup_tmp/${setup_url##*/}
}

setup_os=$(uname -s)
setup_arch=$(uname -m)
setup_exe=
setup_cm=
case $setup_os-$setup_arch in
Linux-x86_64)
	setup_triple=x86_64-unknown-linux-gnu
	setup_just=x86_64-unknown-linux-musl.tar.gz setup_nextest=x86_64-unknown-linux-gnu
	setup_deny=x86_64-unknown-linux-musl setup_sc=linux.x86_64.tar.gz setup_shfmt=linux_amd64
	setup_al=linux_amd64.tar.gz setup_cm=tar.gz
	;;
Darwin-arm64)
	setup_triple=aarch64-apple-darwin
	setup_just=aarch64-apple-darwin.tar.gz setup_nextest=universal-apple-darwin
	setup_deny=aarch64-apple-darwin setup_sc=darwin.aarch64.tar.gz setup_shfmt=darwin_arm64
	setup_al=darwin_arm64.tar.gz
	;;
MINGW*-x86_64 | MSYS*-x86_64 | CYGWIN*-x86_64)
	setup_triple=x86_64-pc-windows-msvc setup_exe=.exe
	setup_just=x86_64-pc-windows-msvc.zip setup_nextest=x86_64-pc-windows-msvc
	setup_deny=x86_64-pc-windows-msvc setup_sc=zip setup_shfmt=windows_amd64.exe
	setup_al=windows_amd64.zip setup_cm=zip
	;;
*) setup_fail "unsupported platform $setup_os-$setup_arch" ;;
esac
mkdir -p target/setup 2>/dev/null || setup_fail "'mkdir -p target/setup' failed: no log could be written"
true 2>/dev/null >"$setup_log" || setup_fail "'create $setup_log' failed: no log could be written"

pins_load .config/pins.txt

setup_override=$(awk 'BEGIN {
	for (name in ENVIRON)
		if (toupper(name) == "RUSTUP_TOOLCHAIN") print name
}') || setup_fail "cannot inspect environment"
if [ -n "$setup_override" ]; then
	setup_fail "RUSTUP_TOOLCHAIN is set; unset it so rust-toolchain.toml chooses the toolchain"
fi

if [ -n "${CARGO_HOME:-}" ]; then
	setup_bin=$CARGO_HOME/bin
elif [ -z "$setup_exe" ]; then
	setup_bin=$HOME/.cargo/bin
elif [ -n "${USERPROFILE:-}" ]; then
	setup_bin=$USERPROFILE/.cargo/bin
else
	setup_fail "CARGO_HOME and USERPROFILE are both unset"
fi
if [ -n "$setup_exe" ]; then
	setup_win=$setup_bin
	setup_bin=$(cygpath -u "$setup_win" 2>>"$setup_log") || setup_failed cygpath -u "$setup_win"
fi

# EXTERNAL: https://github.com/apple-oss-distributions/shell_cmds/blob/main/mktemp/mktemp.c macOS can prefer its system temp directory over TMPDIR without a template.
setup_tmp=$(mktemp -d "${TMPDIR:-/tmp}/setup.XXXXXXXXXX")
trap 'rm -rf "$setup_tmp"' EXIT

setup_gh=https://github.com
setup_tools='just cargo-nextest cargo-deny shellcheck shfmt actionlint'
[ -z "$setup_cm" ] || setup_tools="$setup_tools cargo-mutants"
for setup_tool in rustup $setup_tools; do
	setup_asset "$setup_tool"
	# EXTERNAL: https://curl.se/docs/manpage.html#-q Only a leading -q keeps user curl settings out of downloads.
	curl -q --proto =https --tlsv1.2 --fail --silent --show-error --location --output "$setup_file" "$setup_url" 2>>"$setup_log" ||
		setup_fail "download failed: $setup_url"
	if [ "$setup_os" = Darwin ]; then
		setup_capture shasum -a 256 "$setup_file"
	else
		setup_capture sha256sum "$setup_file"
	fi
	setup_got=
	IFS=' ' read -r setup_got _ <"$setup_tmp/out" || :
	[ "$setup_got" = "$setup_sha" ] || setup_fail "sha256 mismatch for $setup_url"
done

setup_asset rustup
setup_run chmod +x "$setup_file"
setup_run "$setup_file" -y --no-modify-path --default-toolchain none
setup_rustup=$setup_bin/rustup$setup_exe
setup_version rustup "$setup_rule" "$setup_want" "$setup_rustup" --version
setup_run "$setup_rustup" set auto-self-update disable
setup_capture "$setup_rustup" override list
while IFS= read -r setup_l || [ -n "$setup_l" ]; do
	setup_l=${setup_l%"$setup_cr"}
	[ "$setup_l" != "no overrides" ] || continue
	setup_o=${setup_l%"$setup_tab"*}
	if [ "${setup_o% }" != "$setup_o" ]; then
		# EXTERNAL: https://github.com/rust-lang/rustup/blob/1.29.3/src/cli/common.rs#L381 Only a 40-character field can contain padding. Exclude UTF-8 continuation bytes from the count.
		setup_chars=$(tr -d '\200-\277' <<EOF
$setup_o
EOF
		)
		if [ "${#setup_chars}" -eq 40 ]; then
			while [ "${setup_o% }" != "$setup_o" ] && [ ! "$setup_o" -ef . ]; do
				setup_o=${setup_o% }
			done
		fi
	fi
	if [ -n "$setup_exe" ]; then
		setup_win=$setup_o
		setup_o=$(cygpath -u "$setup_win" 2>>"$setup_log") || setup_failed cygpath -u "$setup_win"
	fi
	if [ "$setup_o" -ef . ]; then
		setup_fail "a rustup directory override is set for this project; remove it with: rustup override unset"
	fi
done <"$setup_tmp/out"
setup_run "$setup_rustup" toolchain install
setup_capture "$setup_bin/rustc$setup_exe" -vV
setup_field host
[ "$setup_value" = "$setup_triple" ] || setup_fail "rustc host is '$setup_value', expected '$setup_triple'"
setup_capture "$setup_rustup" show active-toolchain
setup_name=
IFS=' ' read -r setup_name _ <"$setup_tmp/out" || :
setup_name=${setup_name%"$setup_cr"}
setup_capture "$setup_bin/cargo$setup_exe" -vV
setup_field release
[ "$setup_name" = "$setup_value-$setup_triple" ] ||
	setup_fail "cargo release '$setup_value' does not match the active toolchain '$setup_name'"

for setup_tool in $setup_tools; do
	setup_asset "$setup_tool"
	case ${setup_file##*/} in
	*.zip)
		setup_run mkdir "$setup_tmp/$setup_tool"
		# EXTERNAL: https://learn.microsoft.com/en-us/windows/tar/ Windows system tar supports ZIP even when Git Bash's tar does not.
		setup_sysdir=$(cygpath -u -S 2>>"$setup_log") || setup_failed cygpath -u -S
		setup_run "$setup_sysdir/tar.exe" -xf "$setup_file" -C "$setup_tmp/$setup_tool"
		setup_src=$setup_tmp/$setup_tool/$setup_inside
		;;
	*.tar.gz)
		setup_run mkdir "$setup_tmp/$setup_tool"
		setup_run tar -xzf "$setup_file" -C "$setup_tmp/$setup_tool"
		setup_src=$setup_tmp/$setup_tool/$setup_inside
		;;
	"shfmt_v${setup_v}_$setup_shfmt") setup_src=$setup_file ;;
	*) setup_fail "unknown asset type '$setup_file'" ;;
	esac
	[ -d "$setup_bin" ] || setup_run mkdir -p "$setup_bin"
	setup_dest=$setup_bin/$setup_tool$setup_exe
	setup_run cp "$setup_src" "$setup_dest"
	setup_run chmod +x "$setup_dest"
	setup_version "$setup_tool" "$setup_rule" "$setup_want" "$setup_dest" ${setup_sub:+"$setup_sub"} --version
done

setup_run git config --local core.hooksPath .githooks
printf 'setup ok: add %s to PATH\n' "$setup_bin"

[ "$setup_os" = Linux ] || exit 0
if { /usr/bin/bwrap --unshare-user --unshare-pid --unshare-net --as-pid-1 --die-with-parent --cap-drop ALL --bind / / --dev /dev --proc /proc -- /usr/bin/true; } >"$setup_tmp/out" 2>&1; then
	printf 'sandbox: ok\n' >&2
	exit 0
fi
printf 'sandbox: not available\n' >&2
head -n 1 "$setup_tmp/out" >&2
cat >&2 <<'EOF'
Ubuntu 25.04 and later: sudo apt install bubblewrap
Ubuntu 24.04: sudo apt install bubblewrap apparmor-profiles; then look: grep -rn 'bin/bwrap' /etc/apparmor.d; cmp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/bwrap-userns-restrict; if another file has a profile for /usr/bin/bwrap, or if the two files differ, stop and ask who changed it, and overwrite neither ("No such file" is expected the first time); otherwise: sudo install -m 0644 /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/; sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
Ubuntu 22.04, Debian, WSL2: sudo apt install bubblewrap; WSL1 is refused
Fedora, RHEL: sudo dnf install bubblewrap
Arch: sudo pacman -S bubblewrap; the kernel linux-hardened blocks it by default: use another kernel or a VM
Containers: if the Harness refuses there, use the host or a VM
EOF
