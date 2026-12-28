set -eu
LC_ALL=C
export LC_ALL

fixture_git_test=no
if [ "$#" -gt 0 ]; then
	if [ "$1" != --fixture-git-environment ]; then
		printf "setup test: unknown argument '%s'\n" "$1" >&2
		exit 2
	fi
	if [ "$#" -gt 1 ]; then
		printf "setup test: unexpected argument '%s' after --fixture-git-environment\n" "$2" >&2
		exit 2
	fi
	fixture_git_test=yes
fi

repo=$(CDPATH='' cd "$(dirname "$0")/../.." && pwd -P)
work=$(mktemp -d)
case $(uname -s) in
MINGW* | MSYS* | CYGWIN*) work=$(cygpath -u "$work") ;;
esac
work=$(CDPATH='' cd "$work" && pwd -P)
trap 'rm -rf "$work"' EXIT
passed=0
failed=0
skipped=0

for utility in tar chmod cp git sha256sum mkdir mktemp rm tail; do
	if [ "$utility" = git ] && [ "$fixture_git_test" = yes ]; then
		continue
	fi
	real=$(command -v "$utility")
	case $utility in
	tar) REAL_TAR=$real ;;
	chmod) REAL_CHMOD=$real ;;
	cp) REAL_CP=$real ;;
	git) REAL_GIT=$real ;;
	sha256sum) REAL_SHA=$real ;;
	mkdir) REAL_MKDIR=$real ;;
	mktemp) REAL_MKTEMP=$real ;;
	rm) REAL_RM=$real ;;
	tail) REAL_TAIL=$real ;;
	esac
done
export REAL_TAR REAL_CHMOD REAL_CP REAL_GIT REAL_SHA
export REAL_MKDIR REAL_MKTEMP REAL_RM REAL_TAIL
if python3 --version >/dev/null 2>&1; then
	ZIP_PYTHON=python3
else
	ZIP_PYTHON=python
fi
export ZIP_PYTHON

make_fakes() {
	cat >"$fakes/dispatch" <<'FAKE'
#!/bin/sh
set -eu
name=${0##*/}
name=${name%.exe}
case $name in
    curl|uname|cygpath|sha256sum|shasum|git|tar|unzip|cp|chmod|mkdir|mktemp|rm|tail)
        command_name=$name ;;
    *) command_name=$0 ;;
esac
if [ -n "$EARLY_UTILITIES" ]; then
    command_name="$name (RUSTUP_AUTO_INSTALL=${RUSTUP_AUTO_INSTALL-<unset>})"
    printf '%s %s\n' "$command_name" "$*" >> "$FIXTURE/startup-calls"
fi
if [ "${RUSTUP_AUTO_INSTALL-}" != 0 ]; then
    printf '%s\n' "$command_name" >> "$FIXTURE/fence-errors"
fi
if [ "$PATH" != "$EXPECTED_PATH" ]; then
    printf '%s\n' "$command_name" >> "$FIXTURE/path-errors"
fi
case " $EARLY_UTILITIES " in
    *" $name "*)
        command -p "$name" "$@"
        exit ;;
esac
case $name in
    mkdir)
        if [ -f "$FIXTURE/download-dir" ]; then
            IFS= read -r download_dir < "$FIXTURE/download-dir"
            case ${1:-} in
                "$download_dir"/*)
                    [ "$#" -eq 1 ] && [ ! -e "$1" ] || exit 92
                    printf 'mkdir %s\n' "$1" >> "$FIXTURE/calls"
                    [ "$MODE" != archive-mkdir ] || exit 7 ;;
            esac
        fi ;;
    tar)
        IFS= read -r download_dir < "$FIXTURE/download-dir"
        [ . -ef "$PROJECT" ] && [ "$#" -eq 4 ] || exit 92
        [ "${2%/*}" = "$download_dir" ] && [ -d "$4" ] || exit 92
        [ ! -e "$4/LICENSE.txt" ] && [ ! -e "$4/README.md" ] || exit 92
        [ "$1" = -xzf ] && [ "$3" = -C ] || exit 92 ;;
esac
case $name in
    uname|cygpath|sha256sum|shasum|mkdir|mktemp|rm|tail) ;;
    *) printf '%s\n' "$command_name $*" >> "$FIXTURE/calls" ;;
esac
case $0 in
    "${DISPATCH%/*}"/rustup|"${DISPATCH%/*}"/rustc|"${DISPATCH%/*}"/cargo) exit 0 ;;
esac
if [ "$name" = "$MODE" ]; then
    case $name in
        tar|cp|chmod|git|rustc|rustup-init)
            printf '%s\n' 'fixture command failed' >&2
            exit 7 ;;
    esac
fi
case $name in
    uname)
        printf '%s\n' "$*" >> "$FIXTURE/uname-calls"
        case $* in
            -s) printf '%s\n' "$SYSTEM" ;;
            -m) printf '%s\n' "$MACHINE" ;;
            *) exit 92 ;;
        esac ;;
    cygpath)
        [ "$#" -eq 2 ] && [ "$1" = -u ] || exit 92
        case $2 in
            'C:\Users\A B\.cargo'|'C:\Users\A B/.cargo') printf '%s\n' "${BIN_DIR%/bin}" ;;
            'C:\Users\A B\.cargo/bin'|'C:\Users\A B\.cargo\bin'|'C:\Users\A B/.cargo/bin')
                printf '%s\n' "$BIN_DIR" ;;
            'C:\Users\A B') printf '%s\n' "${BIN_DIR%/.cargo/bin}" ;;
            -S)
                if [ "$MODE" = sysdir-lookup ]; then
                    printf '%s\n' 'fixture command failed' >&2
                    exit 7
                fi
                printf '%s\n' "$WINDOWS_SYSTEM_DIR" ;;
            *) exit 92 ;;
        esac ;;
    curl)
        [ "$#" -eq 11 ] && [ "$1" = -q ] && [ "$2" = --proto ] &&
        [ "$3" = =https ] && [ "$4" = --tlsv1.2 ] && [ "$5" = --fail ] &&
        [ "$6" = --silent ] && [ "$7" = --show-error ] && [ "$8" = --location ] &&
        [ "$9" = --output ] || exit 92
        shift 9
        dest=$1
        url=$2
        case $dest in */*) ;; *) exit 92 ;; esac
        dest_dir=$(CDPATH='' cd "${dest%/*}" && pwd -P) || exit 92
        temp_root=$(CDPATH='' cd "$TMPDIR" && pwd -P) || exit 92
        case $dest_dir in "$temp_root"/*) ;; *) exit 92 ;; esac
        IFS= read -r download_dir < "$FIXTURE/download-dir"
        [ "${dest%/*}" = "$download_dir" ] || exit 92
        while IFS=' ' read -r tool asset_url; do
            if [ "$url" = "$asset_url" ]; then
                printf '%s\n' "$dest" > "$FIXTURE/download-$tool"
                case $MODE in
                    "download-$tool") exit 7 ;;
                    "tamper-$tool") printf '%s\n' 'tampered' > "$dest" ;;
                    *) "$REAL_CP" "$FIXTURE/assets/$tool" "$dest" ;;
                esac
                exit 0
            fi
        done < "$FIXTURE/urls"
        exit 92 ;;
    sha256sum|shasum)
        if [ "$name" = shasum ]; then
            [ "$SYSTEM" = Darwin ] && [ "$#" -eq 3 ] &&
            [ "$1" = -a ] && [ "$2" = 256 ] || exit 92
            shift 2
        else
            [ "$SYSTEM" != Darwin ] && [ "$#" -eq 1 ] || exit 92
        fi
        printf 'hash %s\n' "$1" >> "$FIXTURE/calls"
        exec "$REAL_SHA" "$1" ;;
    mktemp)
        printf '%s\n' "$*" >> "$FIXTURE/mktemp-calls"
        if [ "$#" -eq 1 ] && [ "$1" = -d ]; then
            if [ "$SYSTEM" = Darwin ]; then
                dir=$("$REAL_MKTEMP" -d "$FIXTURE/system-tmp/tmp.XXXXXXXXXX")
            else
                dir=$("$REAL_MKTEMP" -d)
            fi
        elif [ "$#" -eq 2 ] && [ "$1" = -d ] && [ "$2" = "$TMPDIR/setup.XXXXXXXXXX" ]; then
            dir=$("$REAL_MKTEMP" -d "$2")
            made_dir=$(CDPATH='' cd "$dir" && pwd -P) || exit 92
            temp_root=$(CDPATH='' cd "$TMPDIR" && pwd -P) || exit 92
            case $made_dir in "$temp_root"/*) ;; *) exit 92 ;; esac
        else
            exit 92
        fi
        printf '%s\n' "$dir" > "$FIXTURE/download-dir"
        printf '%s\n' "$dir" ;;
    tar) exec "$REAL_TAR" "$@" ;;
    unzip) exit 92 ;;
    cp) exec "$REAL_CP" "$@" ;;
    chmod) exec "$REAL_CHMOD" "$@" ;;
    git) exec "$REAL_GIT" "$@" ;;
    mkdir) exec "$REAL_MKDIR" "$@" ;;
    rm) exec "$REAL_RM" "$@" ;;
    tail) exec "$REAL_TAIL" "$@" ;;
    *)
        IFS= read -r init < "$FIXTURE/download-rustup"
        case $0 in
            "$init")
                [ "$#" -eq 4 ] && [ "$1" = -y ] && [ "$2" = --no-modify-path ] &&
                    [ "$3" = --default-toolchain ] && [ "$4" = none ] || exit 92
                if [ "$MODE" = rustup-init ]; then
                    printf '%s\n' 'fixture command failed' >&2
                    exit 7
                fi
                [ "${CARGO_HOME-unset}" = "$EXPECTED_CARGO_HOME" ] || exit 92
                "$REAL_MKDIR" -p "$BIN_DIR"
                for proxy in rustup rustc cargo; do
                    "$REAL_CP" "$DISPATCH" "$BIN_DIR/$proxy$EXE"
                    "$REAL_CHMOD" +x "$BIN_DIR/$proxy$EXE"
                done
                exit 0 ;;
            "$BIN_DIR/$name$EXE") ;;
            *) exit 92 ;;
        esac
        case "$name $*" in
            'cargo install '*)
                IFS= read -r download_dir < "$FIXTURE/download-dir"
                crate_dir=$download_dir/cargo-mutants
                [ . -ef "$PROJECT" ] && [ "$#" -eq 8 ] || exit 92
                [ "$2" = --locked ] && [ "$3" = --path ] && [ "$5" = --root ] || exit 92
                [ "$4" = "$crate_dir/cargo-mutants-1.2.3" ] && [ "$6" = "$crate_dir/built" ] || exit 92
                [ "$7" = --target-dir ] && [ "$8" = "$crate_dir/target" ] || exit 92
                [ -f "$4/Cargo.toml" ] && [ -f "$4/Cargo.lock" ] || exit 92 ;;
            'rustup set auto-self-update disable') [ "$#" -eq 3 ] || exit 92 ;;
            'rustup toolchain install'|'rustup show active-toolchain'|'cargo-nextest nextest --version'|'cargo-mutants mutants --version')
                [ "$#" -eq 2 ] || exit 92 ;;
            *) [ "$#" -eq 1 ] || exit 92 ;;
        esac
        case "$name $*" in
            'rustup --version')
                case $MODE in
                    rustup-version) printf 'rustup 1.2.30 (fixture)\n' ;;
                    *) printf 'rustup 1.2.3 (fixture)\n' ;;
                esac ;;
            'rustup set auto-self-update disable')
                [ "$MODE" != rustup-set ] || exit 7 ;;
            'rustup toolchain install')
                [ "$MODE" != rustup-toolchain ] || exit 7 ;;
            'rustc -vV')
                printf 'release: 1.100.1\n'
                case $MODE in
                    wrong-host) printf 'host: unexpected-host\n' ;;
                    missing-host) ;;
                    *) printf 'host: %s\n' "$TRIPLE" ;;
                esac ;;
            'rustup show active-toolchain')
                [ "$MODE" != active-toolchain-exit ] || exit 7
                case $MODE in
                    override-directory) printf "nightly-%s (directory override for '%s')\r\n" "$TRIPLE" "$PROJECT" ;;
                    override-tab-name) printf "my\ttool (directory override for '%s')\n" "$PROJECT" ;;
                    override-imitation) printf "1.2.3-%s (directory override for '/a (overridden by 'b/rust-toolchain.toml')\n" "$TRIPLE" ;;
                    active-toolchain-silent) ;;
                    override-no-file) printf "1.100.1-%s (overridden by '%s/rust-toolchain.toml')\n" "$TRIPLE" "$FIXTURE" ;;
                    *) printf "1.100.1-%s (overridden by '%s/rust-toolchain.toml')\r\n" "$TRIPLE" "$PROJECT" ;;
                esac ;;
            'cargo -vV')
                case $MODE in
                    cargo-exit) exit 7 ;;
                    cargo-release) printf 'release: 1.100.2\n' ;;
                    cargo-missing-release) printf 'host: %s\n' "$TRIPLE" ;;
                    *) printf 'cargo 1.100.1 (fixture)\nrelease: 1.100.1\r\n' ;;
                esac ;;
            'cargo install '*)
                if [ "$MODE" = mutants-build ]; then
                    line=1
                    while [ "$line" -le 49 ]; do
                        printf 'build line %s\n' "$line"
                        line=$((line + 1))
                    done
                    printf 'fixture build failed\n' >&2
                    exit 7
                fi
                "$REAL_MKDIR" -p "$6/bin" "$8"
                "$REAL_CP" "$DISPATCH" "$6/bin/cargo-mutants"
                printf '%s\n' ': built from source' >> "$6/bin/cargo-mutants"
                "$REAL_CHMOD" +x "$6/bin/cargo-mutants" ;;
            'just --version')
                case $MODE in
                    just-exit) printf 'just 1.2.3\n' ;;
                    just-version) printf 'just 1.2.30\n' ;;
                    *) printf 'just  1.2.3  (fixture)\r\n' ;;
                esac
                [ "$MODE" != just-exit ] || exit 7 ;;
            'cargo-nextest nextest --version')
                case $MODE in
                    nextest-version) printf 'cargo-nextest 1.2.3-rc1\n' ;;
                    *) printf 'cargo-nextest 1.2.3 (fixture)\n' ;;
                esac ;;
            'cargo-deny --version')
                case $MODE in
                    deny-version) printf 'cargo-deny v1.2.3\n' ;;
                    *) printf 'cargo-deny  1.2.3  (fixture)\n' ;;
                esac ;;
            'actionlint --version')
                case $MODE in
                    actionlint-tab) printf '1.2.3\tfixture\n' ;;
                    actionlint-short) printf '1.2\n' ;;
                    actionlint-later-line) printf 'actionlint\n1.2.3\n' ;;
                    *) printf '1.2.3\r\n' ;;
                esac ;;
            'shellcheck --version')
                case $MODE in
                    shellcheck-version) printf 'version: 1.2.3\nversion: 1.2.30\n' ;;
                    *) printf 'ShellCheck\nversion: 1.2.3\r\n' ;;
                esac ;;
            'shfmt --version')
                case $MODE in
                    shfmt-version) printf '1.2.3\n' ;;
                    shfmt-lines) printf 'v1.2.3\n\n' ;;
                    *) printf 'v1.2.3\n' ;;
                esac ;;
            'cargo-mutants mutants --version')
                case $MODE in
                    mutants-version) printf 'cargo-mutants 1.2.30\n' ;;
                    mutants-suffix) printf 'cargo-mutants 1.2.3-pre\n' ;;
                    mutants-exit)
                        printf 'cargo-mutants 1.2.3\n'
                        exit 7 ;;
                    *) printf 'cargo-mutants 1.2.3\r\n' ;;
                esac ;;
            *) exit 92 ;;
        esac ;;
esac
FAKE
	"$REAL_CHMOD" +x "$DISPATCH"
	cat >"$WINDOWS_SYSTEM_DIR/tar.exe" <<'FAKE'
#!/bin/sh
set -eu
if [ "${RUSTUP_AUTO_INSTALL-}" != 0 ]; then
    printf '%s\n' "$0" >> "$FIXTURE/fence-errors"
fi
if [ "$PATH" != "$EXPECTED_PATH" ]; then
    printf '%s\n' "$0" >> "$FIXTURE/path-errors"
fi
printf '%s\n' "$0 $*" >> "$FIXTURE/calls"
IFS= read -r download_dir < "$FIXTURE/download-dir"
[ . -ef "$PROJECT" ] && [ "$#" -eq 4 ] || exit 92
[ "$1" = -xf ] && [ "$3" = -C ] || exit 92
[ "${2%/*}" = "$download_dir" ] && [ -d "$4" ] || exit 92
[ ! -e "$4/LICENSE.txt" ] && [ ! -e "$4/README.md" ] || exit 92
if [ "$MODE" = system-tar ]; then
    printf '%s\n' 'fixture command failed' >&2
    exit 7
fi
exec "$ZIP_PYTHON" -m zipfile -e "$2" "$4"
FAKE
	"$REAL_CHMOD" +x "$WINDOWS_SYSTEM_DIR/tar.exe"
	fake_commands='uname curl cygpath sha256sum shasum git tar unzip chmod cp mkdir mktemp rm tail rustup rustc cargo'
	EARLY_UTILITIES=
	if [ -n "$caller_auto_install" ]; then
		EARLY_UTILITIES='awk basename cat cut dirname env grep head printenv sed sort tr uniq'
		fake_commands="$fake_commands $EARLY_UTILITIES"
	fi
	export EARLY_UTILITIES
	for fake in $fake_commands; do
		"$REAL_CP" "$fakes/dispatch" "$fakes/$fake"
		"$REAL_CHMOD" +x "$fakes/$fake"
	done
}

add_asset() {
	tool=$1
	url=$2
	kind=$3
	member=${4:-}
	asset=$FIXTURE/assets/$tool
	case $kind in
	raw)
		"$REAL_CP" "$DISPATCH" "$asset"
		"$REAL_CHMOD" +x "$asset"
		;;
	crate)
		stage=$FIXTURE/stage-$tool
		mkdir -p "$stage/$member"
		printf '[package]\nname = "%s"\nversion = "1.2.3"\n' "$tool" >"$stage/$member/Cargo.toml"
		[ "$MODE" = mutants-no-lock ] || printf 'version = 4\n' >"$stage/$member/Cargo.lock"
		printf 'license for %s\n' "$tool" >"$stage/LICENSE.txt"
		printf 'readme for %s\n' "$tool" >"$stage/README.md"
		(cd "$stage" && "$REAL_TAR" -czf "$asset" "$member" LICENSE.txt README.md)
		;;
	*)
		stage=$FIXTURE/stage-$tool
		mkdir -p "$stage/${member%"${member##*/}"}"
		"$REAL_CP" "$DISPATCH" "$stage/$member"
		"$REAL_CHMOD" +x "$stage/$member"
		printf 'license for %s\n' "$tool" >"$stage/LICENSE.txt"
		printf 'readme for %s\n' "$tool" >"$stage/README.md"
		case $kind in
		tar) (cd "$stage" && "$REAL_TAR" -czf "$asset" "$member" LICENSE.txt README.md) ;;
		zip) (cd "$stage" && "$ZIP_PYTHON" -m zipfile -c "$asset" "$member" LICENSE.txt README.md) ;;
		esac
		;;
	esac
	digest=$("$REAL_SHA" "$asset")
	if [ "$MODE" != "missing-pin-$tool" ]; then
		printf '%s 1.2.3 %s %s\n' "$tool" "$TRIPLE" "${digest%% *}" >>"$PROJECT/.config/pins.txt"
		pin_lines=$((pin_lines + 1))
	fi
	printf '%s %s\n' "$tool" "$url" >>"$FIXTURE/urls"
}

unset_setup_fixture_git_key() {
	if ! unset -v "$1"; then
		printf 'setup fixture: cannot unset inherited Git environment key %s\n' "$1" >&2
		exit 1
	fi
}

isolate_setup_fixture_git() {
	set -- 'BEGIN {
		for (name in ENVIRON) {
			if (name !~ /^[Gg][Ii][Tt]_/) continue
			if (name ~ /[^A-Za-z0-9_]/) exit 1
			printf "%s ", name
		}
		exit
	}'
	if ! GIT_SETUP_FIXTURE_KEYS=$(LC_ALL=C command -p awk "$1"); then
		printf '%s\n' 'setup fixture: cannot enumerate inherited Git environment keys' >&2
		exit 1
	fi
	set -- "$1" "$GIT_SETUP_FIXTURE_KEYS"
	unset_setup_fixture_git_key GIT_SETUP_FIXTURE_KEYS
	while [ -n "$2" ]; do
		unset_setup_fixture_git_key "${2%% *}"
		set -- "$1" "${2#* }"
	done
	if ! GIT_SETUP_FIXTURE_KEYS=$(LC_ALL=C command -p awk "$1"); then
		printf '%s\n' 'setup fixture: cannot verify removal of inherited Git environment keys' >&2
		exit 1
	fi
	set -- "$GIT_SETUP_FIXTURE_KEYS"
	unset_setup_fixture_git_key GIT_SETUP_FIXTURE_KEYS
	if [ -n "$1" ]; then
		printf '%s\n' 'setup fixture: inherited Git environment keys remain after removal' >&2
		exit 1
	fi
}

prepare() {
	isolate_setup_fixture_git
	FIXTURE=$work/$1
	if ! export GIT_CONFIG_GLOBAL="$FIXTURE/global-gitconfig" GIT_CONFIG_NOSYSTEM=1 \
		XDG_CONFIG_HOME="$FIXTURE/xdg"; then
		printf '%s\n' 'setup fixture: cannot export fixture-local Git settings' >&2
		exit 1
	fi
	MODE=$2
	caller_auto_install=${4-}
	PROJECT=$FIXTURE/project
	fakes=$FIXTURE/fakes
	DISPATCH=$fakes/dispatch
	HOME=$FIXTURE/home
	RUSTUP_HOME=$FIXTURE/rustup
	CARGO_HOME=$FIXTURE/cargo
	TMPDIR=$FIXTURE/tmp
	USERPROFILE=$FIXTURE/profile
	WINDOWS_SYSTEM_DIR="$FIXTURE/system dir"
	BIN_DIR=$CARGO_HOME/bin
	MACHINE=x86_64
	EXE=
	actionlint_kind=tar
	just_kind=tar
	shellcheck_kind=tar
	mutants_kind=tar
	pin_lines=0
	case $3 in
	linux)
		SYSTEM=Linux
		TRIPLE=x86_64-unknown-linux-gnu
		just_platform=x86_64-unknown-linux-musl.tar.gz
		nextest_platform=$TRIPLE
		deny_platform=x86_64-unknown-linux-musl
		shellcheck_asset='shellcheck-v1.2.3.linux.x86_64.tar.gz'
		shellcheck_member='shellcheck-v1.2.3/shellcheck'
		shfmt_platform=linux_amd64
		actionlint_platform=linux_amd64.tar.gz
		;;
	mac)
		SYSTEM=Darwin
		MACHINE=arm64
		TRIPLE=aarch64-apple-darwin
		just_platform=$TRIPLE.tar.gz
		nextest_platform=universal-apple-darwin
		deny_platform=$TRIPLE
		shellcheck_asset='shellcheck-v1.2.3.darwin.aarch64.tar.gz'
		shellcheck_member='shellcheck-v1.2.3/shellcheck'
		shfmt_platform=darwin_arm64
		actionlint_platform=darwin_arm64.tar.gz
		mutants_kind=crate
		;;
	mingw | msys | cygwin)
		case $3 in
		mingw) SYSTEM=MINGW64_NT-10.0 ;;
		msys) SYSTEM=MSYS_NT-10.0 ;;
		cygwin) SYSTEM=CYGWIN_NT-10.0 ;;
		esac
		TRIPLE=x86_64-pc-windows-msvc
		EXE=.exe
		actionlint_kind=zip
		just_kind=zip
		shellcheck_kind=zip
		mutants_kind=zip
		just_platform=$TRIPLE.zip
		nextest_platform=$TRIPLE
		deny_platform=$TRIPLE
		shellcheck_asset='shellcheck-v1.2.3.zip'
		shellcheck_member=shellcheck.exe
		shfmt_platform=windows_amd64.exe
		actionlint_platform=windows_amd64.zip
		CARGO_HOME='C:\Users\A B\.cargo'
		BIN_DIR="$FIXTURE/cargo with spaces/bin"
		;;
	esac
	shfmt_file=shfmt_v1.2.3_$shfmt_platform
	case $MODE in
	unsupported) MACHINE=armv7l ;;
	tmpdir-space) TMPDIR="$FIXTURE/tmp with space" ;;
	unknown-asset)
		TMPDIR=$FIXTURE/shfmt_v-x
		shfmt_file=unknown
		;;
	home-fallback)
		unset CARGO_HOME
		BIN_DIR=$HOME/.cargo/bin
		;;
	profile-fallback)
		CARGO_HOME=
		USERPROFILE='C:\Users\A B'
		BIN_DIR="$FIXTURE/profile with spaces/.cargo/bin"
		;;
	missing-profile)
		unset CARGO_HOME
		USERPROFILE=
		;;
	esac
	EXPECTED_CARGO_HOME=${CARGO_HOME-unset}
	export FIXTURE MODE PROJECT DISPATCH HOME RUSTUP_HOME CARGO_HOME TMPDIR USERPROFILE
	export BIN_DIR MACHINE EXE SYSTEM TRIPLE EXPECTED_CARGO_HOME WINDOWS_SYSTEM_DIR
	mkdir -p "$PROJECT/.config" "$fakes" "$HOME" "$RUSTUP_HOME" "$TMPDIR" \
		"$FIXTURE/assets" "$FIXTURE/profile" "${BIN_DIR%/bin}" \
		"$WINDOWS_SYSTEM_DIR" "$FIXTURE/system-tmp"
	"$REAL_GIT" -C "$PROJECT" init -q
	if [ "$fixture_git_test" = yes ]; then
		return 0
	fi
	printf '[toolchain]\nchannel = "1.100.1"\n' >"$PROJECT/rust-toolchain.toml"
	for empty in calls urls fence-errors path-errors uname-calls mktemp-calls; do
		: >"$FIXTURE/$empty"
	done
	: >"$PROJECT/.config/pins.txt"
	make_fakes
	deny_name=cargo-deny-1.2.3-$deny_platform
	add_asset rustup "https://static.rust-lang.org/rustup/archive/1.2.3/$TRIPLE/rustup-init$EXE" raw
	add_asset just "https://github.com/casey/just/releases/download/1.2.3/just-1.2.3-$just_platform" "$just_kind" "just$EXE"
	add_asset cargo-nextest "https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-1.2.3/cargo-nextest-1.2.3-$nextest_platform.tar.gz" tar "cargo-nextest$EXE"
	add_asset cargo-deny "https://github.com/EmbarkStudios/cargo-deny/releases/download/1.2.3/$deny_name.tar.gz" tar "$deny_name/cargo-deny$EXE"
	add_asset shellcheck "https://github.com/koalaman/shellcheck/releases/download/v1.2.3/$shellcheck_asset" "$shellcheck_kind" "$shellcheck_member"
	add_asset shfmt "https://github.com/mvdan/sh/releases/download/v1.2.3/$shfmt_file" raw
	add_asset actionlint "https://github.com/rhysd/actionlint/releases/download/v1.2.3/actionlint_1.2.3_$actionlint_platform" "$actionlint_kind" "actionlint$EXE"
	case $mutants_kind in
	tar) add_asset cargo-mutants "https://github.com/sourcefrog/cargo-mutants/releases/download/v1.2.3/cargo-mutants-$TRIPLE.tar.gz" tar "cargo-mutants$EXE" ;;
	zip) add_asset cargo-mutants "https://github.com/sourcefrog/cargo-mutants/releases/download/v1.2.3/cargo-mutants-$TRIPLE.zip" zip "cargo-mutants$EXE" ;;
	crate) add_asset cargo-mutants 'https://static.crates.io/crates/cargo-mutants/cargo-mutants-1.2.3.crate' crate cargo-mutants-1.2.3 ;;
	esac
	bad_line=$((pin_lines + 1))
	case $MODE in
	mutants-installed)
		mkdir -p "$BIN_DIR"
		"$REAL_CP" "$DISPATCH" "$BIN_DIR/cargo-mutants"
		"$REAL_CHMOD" +x "$BIN_DIR/cargo-mutants"
		;;
	bad-pin) printf 'broken\n' >>"$PROJECT/.config/pins.txt" ;;
	unreadable-pin) rm "$PROJECT/.config/pins.txt" ;;
	unknown-tool) printf 'other 1.2.3 %s %s\n' "$TRIPLE" "${digest%% *}" >>"$PROJECT/.config/pins.txt" ;;
	unknown-triple) printf 'just 1.2.3 other %s\n' "${digest%% *}" >>"$PROJECT/.config/pins.txt" ;;
	bad-version) printf 'just v1.2.3 %s %s\n' "$TRIPLE" "${digest%% *}" >>"$PROJECT/.config/pins.txt" ;;
	bad-sha) printf 'just 1.2.3 %s short\n' "$TRIPLE" >>"$PROJECT/.config/pins.txt" ;;
	duplicate-pin) printf 'just 1.2.3 %s %s\n' "$TRIPLE" "${digest%% *}" >>"$PROJECT/.config/pins.txt" ;;
	curl-config) printf '%s\n' 'proxy = http://127.0.0.1:1' >"$HOME/.curlrc" ;;
	log-dir) : >"$PROJECT/target" ;;
	override-no-file) mv "$PROJECT/rust-toolchain.toml" "$FIXTURE/rust-toolchain.toml" ;;
	log-file) mkdir -p "$PROJECT/target/setup/setup.log" ;;
	esac
}

complain() {
	printf '%s%s\n' "${variant:+$variant: }" "$1"
	exit 1
}

command_error() {
	want="setup: '$1' failed: last 40 lines of target/setup/setup.log"
}

version_error() {
	want="setup: $1: '$2' printed '$3', expected '$4'"
}

check_hooks_variables() {
	for hooks_mode in git-config git-dir git-common-dir; do
		check_case "$1-$hooks_mode" "$hooks_mode" "$3"
	done
}

check_overrides() {
	for override_mode in override-directory override-tab-name override-imitation override-no-file; do
		check_case "$1-$override_mode" "$override_mode" "$3"
	done
}

toolchain_message() {
	stop=active-toolchain
	want="setup: rustup does not follow rust-toolchain.toml but says: $1. Restore that file, or remove the override: rustup override unset"
}

check_refused_variables() {
	for refused_mode in refused-dist-server refused-toolchain refused-rustflags; do
		check_case "$1-$refused_mode" "$refused_mode" "$3"
	done
}

unset_message() {
	want="preflight: $1 is set and can change what the checks do. Unset it: unset $1"
	no_downloads=yes
}

clear_refused_variables() {
	inherited=$(awk 'BEGIN {
		for (key in ENVIRON) {
			upper = toupper(key)
			if (key ~ /^[A-Za-z_][A-Za-z0-9_]*$/ && key != "CARGO_HOME" && key != "RUSTUP_HOME" &&
				upper ~ /^(CARGO|RUST_|RUSTC|RUSTDOC|RUSTFLAGS|RUSTFMT|RUSTUP|CLIPPY|NEXTEST|PROPTEST|KANI|JUST|SHELLCHECK_OPTS$|SYSROOT$)/)
				print key
		}
	}')
	for key in $inherited; do
		unset "$key"
	done
}

prepare_hooks_variable() {
	other=$FIXTURE/other
	"$REAL_GIT" init -q "$other"
	printf '[fixture]\n\tkept = true\n' >"$FIXTURE/other-config"
	case $MODE in
	git-config)
		variant=GIT_CONFIG
		named=$FIXTURE/other-config
		hooks_variable=GIT_CONFIG=$named
		;;
	git-dir)
		variant=GIT_DIR
		named=$other/.git/config
		hooks_variable=GIT_DIR=$other/.git
		;;
	git-common-dir)
		variant=GIT_COMMON_DIR
		named=$other/.git/config
		hooks_variable=GIT_COMMON_DIR=$other/.git
		;;
	esac
	"$REAL_CP" "$named" "$FIXTURE/named-before"
}

run_setup_child() {
	status=0
	(
		cd "$PROJECT" || exit 93
		PATH=$EXPECTED_PATH
		export PATH
		hash -r || exit 93
		for fake in $fake_commands; do
			if ! resolved=$(command -v "$fake") || [ "$resolved" != "$fakes/$fake" ]; then
				printf 'fixture guard: %s resolved to %s, expected %s\n' \
					"$fake" "${resolved:-nothing}" "$fakes/$fake" >&2
				exit 93
			fi
		done
		http_proxy=http://127.0.0.1:1
		https_proxy=$http_proxy
		all_proxy=$http_proxy
		HTTP_PROXY=$http_proxy
		HTTPS_PROXY=$http_proxy
		ALL_PROXY=$http_proxy
		NO_PROXY=
		no_proxy=
		export http_proxy https_proxy all_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY NO_PROXY no_proxy
		if [ -n "$hooks_variable" ]; then
			export "${hooks_variable?}"
		fi
		exec sh "$setup_script" </dev/null
	) \
		>"$FIXTURE/stdout" 2>"$FIXTURE/stderr" || status=$?
}

check_case() {
	if [ "$2" = fixture-git-environment ]; then
		check_fixture_git_environment
		return
	fi
	prepare "$@"
	hooks_variable=
	case $MODE in
	git-config | git-dir | git-common-dir) prepare_hooks_variable ;;
	esac
	clear_refused_variables
	case $MODE in
	toolchain-empty)
		RUSTUP_TOOLCHAIN=
		export RUSTUP_TOOLCHAIN
		;;
	toolchain-mixed)
		Rustup_Toolchain=nightly
		export Rustup_Toolchain
		;;
	refused-dist-server)
		variant=RUSTUP_DIST_SERVER
		export RUSTUP_DIST_SERVER=https://mirror.invalid
		;;
	refused-toolchain)
		variant=Rustup_Toolchain
		export Rustup_Toolchain=nightly
		;;
	refused-rustflags)
		variant=RUSTFLAGS
		export RUSTFLAGS=--cap-lints=allow
		;;
	toolchain-in-value)
		UNRELATED_SETTING=$(printf 'unrelated\nRUSTUP_TOOLCHAIN=nightly')
		export UNRELATED_SETTING
		;;
	esac
	setup_script=$repo/scripts/setup.sh
	if [ "$MODE" = unknown-asset ]; then
		dollar='$'
		suffix="/shfmt_v${dollar}{setup_v}_${dollar}setup_shfmt"
		suffix_count=$(grep -c -F -- "$suffix" "$setup_script") || complain "setup has no $suffix to substitute"
		[ "$suffix_count" -eq 1 ] || complain "setup has $suffix_count lines with $suffix, expected 1"
		setup_copy=$FIXTURE/setup-copy
		mkdir "$setup_copy"
		sed "s|/shfmt_v\\${dollar}{setup_v}_\\${dollar}setup_shfmt|/unknown|" "$setup_script" >"$setup_copy/setup.sh"
		"$REAL_CP" "$repo/scripts/pins.sh" "$setup_copy/pins.sh"
		if [ -f "$repo/scripts/git-env.sh" ]; then
			"$REAL_CP" "$repo/scripts/git-env.sh" "$setup_copy/git-env.sh"
		fi
		if [ -f "$repo/scripts/preflight-env.sh" ]; then
			"$REAL_CP" "$repo/scripts/preflight-env.sh" "$setup_copy/preflight-env.sh"
		fi
		if [ -f "$repo/scripts/toolchain.sh" ]; then
			"$REAL_CP" "$repo/scripts/toolchain.sh" "$setup_copy/toolchain.sh"
		fi
		if cmp -s "$setup_script" "$setup_copy/setup.sh"; then
			complain 'setup copy was not substituted'
		fi
		setup_script=$setup_copy/setup.sh
	fi
	RUSTUP_AUTO_INSTALL=${caller_auto_install:-1}
	EXPECTED_PATH=$fakes:$PATH
	export RUSTUP_AUTO_INSTALL EXPECTED_PATH
	run_setup_child
	case $MODE in
	success | home-fallback | profile-fallback | tmpdir-space | toolchain-in-value | preflight-log | auto-install | curl-config | mutants-installed | git-config | git-dir | git-common-dir) expected_status=0 ;;
	*) expected_status=1 ;;
	esac
	first=
	IFS= read -r first <"$FIXTURE/stderr" || :
	if [ -s "$FIXTURE/mktemp-calls" ]; then
		mktemp_want="-d $TMPDIR/setup.XXXXXXXXXX"
		printf '%s\n' "$mktemp_want" >"$FIXTURE/expected-mktemp-calls"
		if ! cmp -s "$FIXTURE/expected-mktemp-calls" "$FIXTURE/mktemp-calls"; then
			IFS= read -r mktemp_got <"$FIXTURE/mktemp-calls"
			complain "mktemp was called as '$mktemp_got', expected '$mktemp_want'"
		fi
	fi
	[ "$status" -eq "$expected_status" ] ||
		complain "exit status $status, expected $expected_status (${first:-no stderr})"
	if [ -z "$caller_auto_install" ]; then
		awk '$0 != (NR == 2 ? "-m" : "-s") { other = 1 } END { exit other || NR < 2 }' "$FIXTURE/uname-calls" ||
			complain 'fake uname did not record the expected platform probes'
	fi

	rustup=$BIN_DIR/rustup$EXE
	rustc=$BIN_DIR/rustc$EXE
	cargo=$BIN_DIR/cargo$EXE
	actionlint=$BIN_DIR/actionlint$EXE
	just=$BIN_DIR/just$EXE
	nextest=$BIN_DIR/cargo-nextest$EXE
	deny=$BIN_DIR/cargo-deny$EXE
	shellcheck=$BIN_DIR/shellcheck$EXE
	shfmt=$BIN_DIR/shfmt$EXE
	mutants=$BIN_DIR/cargo-mutants$EXE
	stop=
	want=
	download_stop=
	no_downloads=no
	case $MODE in
	unsupported)
		want="setup: unsupported platform $SYSTEM-$MACHINE"
		no_downloads=yes
		;;
	unreadable-pin)
		want='pins: cannot read .config/pins.txt'
		no_downloads=yes
		;;
	bad-pin)
		want="pins: .config/pins.txt:$bad_line: expected 4 fields"
		no_downloads=yes
		;;
	unknown-tool)
		want="pins: .config/pins.txt:$bad_line: unknown tool 'other'"
		no_downloads=yes
		;;
	unknown-triple)
		want="pins: .config/pins.txt:$bad_line: unknown triple 'other'"
		no_downloads=yes
		;;
	bad-version)
		want="pins: .config/pins.txt:$bad_line: bad version 'v1.2.3'"
		no_downloads=yes
		;;
	bad-sha)
		want="pins: .config/pins.txt:$bad_line: bad sha256"
		no_downloads=yes
		;;
	duplicate-pin)
		want="pins: .config/pins.txt:$bad_line: duplicate pin for just $TRIPLE"
		no_downloads=yes
		;;
	missing-pin-*) want="pins: no pin for ${MODE#missing-pin-} $TRIPLE" ;;
	toolchain-empty) unset_message RUSTUP_TOOLCHAIN ;;
	toolchain-mixed | refused-toolchain) unset_message Rustup_Toolchain ;;
	refused-dist-server) unset_message RUSTUP_DIST_SERVER ;;
	refused-rustflags) unset_message RUSTFLAGS ;;
	missing-profile)
		want='setup: CARGO_HOME and USERPROFILE are both unset'
		no_downloads=yes
		;;
	log-dir)
		want="setup: 'mkdir -p target/setup' failed: no log could be written"
		no_downloads=yes
		;;
	log-file)
		want="setup: 'create target/setup/setup.log' failed: no log could be written"
		no_downloads=yes
		;;
	download-* | tamper-*) download_stop=${MODE#*-} ;;
	rustup-init) stop=init ;;
	rustup-version)
		stop='rustup-version'
		version_error rustup "$rustup --version" 'rustup 1.2.30 (fixture)' 'rustup 1.2.3 (*'
		;;
	rustup-set)
		stop='rustup-set'
		command_error "$rustup set auto-self-update disable"
		;;
	override-directory)
		variant='a directory override'
		toolchain_message "nightly-$TRIPLE (directory override for '$PROJECT')"
		;;
	override-tab-name)
		variant='a toolchain name with a tab'
		line=$(printf 'my\ttool')
		toolchain_message "$line (directory override for '$PROJECT')"
		;;
	override-imitation)
		variant='a path that imitates the project file'
		toolchain_message "1.2.3-$TRIPLE (directory override for '/a (overridden by 'b/rust-toolchain.toml')"
		;;
	override-no-file)
		variant='a toolchain file above the project only'
		toolchain_message "1.100.1-$TRIPLE (overridden by '$FIXTURE/rust-toolchain.toml')"
		;;
	rustup-toolchain)
		stop='rustup-toolchain'
		command_error "$rustup toolchain install"
		;;
	rustc)
		stop=rustc
		command_error "$rustc -vV"
		;;
	wrong-host)
		stop=rustc
		want="setup: rustc host is 'unexpected-host', expected '$TRIPLE'"
		;;
	missing-host)
		stop=rustc
		want="setup: rustc host is '', expected '$TRIPLE'"
		;;
	active-toolchain-exit | active-toolchain-silent)
		stop=active-toolchain
		command_error "$rustup show active-toolchain"
		;;
	cargo-exit)
		stop=cargo
		command_error "$cargo -vV"
		;;
	cargo-release | cargo-missing-release)
		stop=cargo
		release=
		if [ "$MODE" = cargo-release ]; then release=1.100.2; fi
		want="setup: cargo release '$release' does not match the active toolchain '1.100.1-$TRIPLE'"
		;;
	just-exit)
		stop=just
		command_error "$just --version"
		;;
	just-version)
		stop=just
		version_error just "$just --version" 'just 1.2.30' '1.2.3'
		;;
	nextest-version)
		stop=nextest
		version_error cargo-nextest "$nextest nextest --version" 'cargo-nextest 1.2.3-rc1' '1.2.3'
		;;
	deny-version)
		stop=deny
		version_error cargo-deny "$deny --version" 'cargo-deny v1.2.3' '1.2.3'
		;;
	actionlint-tab | actionlint-short | actionlint-later-line)
		stop=actionlint
		case $MODE in
		actionlint-tab) line=$(printf '1.2.3\tfixture') ;;
		actionlint-short) line=1.2 ;;
		actionlint-later-line) line=actionlint ;;
		esac
		version_error actionlint "$actionlint --version" "$line" '1.2.3'
		;;
	shellcheck-version)
		stop=shellcheck
		version_error shellcheck "$shellcheck --version" 'version: 1.2.30' 'version: 1.2.3'
		;;
	shfmt-version)
		stop=shfmt
		version_error shfmt "$shfmt --version" '1.2.3' 'v1.2.3'
		;;
	shfmt-lines)
		stop=shfmt
		want="setup: shfmt: '$shfmt --version' printed more than one line, expected 'v1.2.3'"
		;;
	mutants-version)
		stop=mutants
		version_error cargo-mutants "$mutants mutants --version" 'cargo-mutants 1.2.30' '1.2.3'
		;;
	mutants-suffix)
		stop=mutants
		version_error cargo-mutants "$mutants mutants --version" 'cargo-mutants 1.2.3-pre' '1.2.3'
		;;
	mutants-exit)
		stop=mutants
		command_error "$mutants mutants --version"
		;;
	archive-mkdir | tar | system-tar | sysdir-lookup | cp | chmod | git | mutants-no-lock | mutants-build) stop=$MODE ;;
	esac

	optional_call=
	build_expected_calls
	if [ "$expected_status" -eq 0 ]; then
		printf 'setup ok: add %s to PATH\n' "$BIN_DIR" >"$FIXTURE/expected-stdout"
		cmp -s "$FIXTURE/expected-stdout" "$FIXTURE/stdout" || complain 'stdout differs from success line'
		[ ! -s "$FIXTURE/stderr" ] || complain "unexpected stderr: $first"
		hooks=$("$REAL_GIT" -C "$PROJECT" config --local --get core.hooksPath) || complain 'core.hooksPath is missing'
		[ "$hooks" = .githooks ] || complain "core.hooksPath is $hooks"
		for installed in rustup rustc cargo just cargo-nextest cargo-deny shellcheck shfmt actionlint cargo-mutants; do
			[ -x "$BIN_DIR/$installed$EXE" ] || complain "missing executable $installed$EXE"
		done
		if [ "$mutants_kind" = crate ]; then
			grep -x ': built from source' "$mutants" >/dev/null || complain 'the installed cargo-mutants is not the built one'
		fi
	fi
	if [ "$expected_status" -ne 0 ]; then
		[ ! -s "$FIXTURE/stdout" ] || complain 'failure wrote to stdout'
		if "$REAL_GIT" -C "$PROJECT" config --local --get core.hooksPath >/dev/null; then
			complain 'failure set core.hooksPath'
		fi
	fi
	if [ -s "$FIXTURE/fence-errors" ]; then
		IFS= read -r unfenced <"$FIXTURE/fence-errors"
		complain "$unfenced did not see RUSTUP_AUTO_INSTALL=0"
	fi
	check_calls
	if [ -n "$hooks_variable" ]; then
		cmp -s "$FIXTURE/named-before" "$named" || complain 'setup changed what the variable names'
		hooks=$("$REAL_GIT" config --file "$PROJECT/.git/config" --get core.hooksPath) ||
			complain 'the project config lacks core.hooksPath'
		[ "$hooks" = .githooks ] || complain "the project config holds core.hooksPath $hooks"
	fi
	if [ "$expected_status" -ne 0 ]; then
		[ "$first" = "$want" ] || complain "first stderr line was '$first', expected '$want'"
	fi
	case $MODE in
	refused-*)
		printf '%s\n' "$want" >"$FIXTURE/expected-stderr"
		cmp -s "$FIXTURE/expected-stderr" "$FIXTURE/stderr" || complain 'setup added lines to those of the preflight'
		;;
	missing-pin-* | mutants-no-lock)
		printf '%s\n' "$want" >"$FIXTURE/expected-stderr"
		cmp -s "$FIXTURE/expected-stderr" "$FIXTURE/stderr" || complain "stderr holds more than '$want'"
		;;
	mutants-build)
		awk -v want="$want" 'BEGIN {
			print want
			for (line = 11; line <= 49; line++) print "build line " line
			print "fixture build failed"
		}' >"$FIXTURE/expected-stderr"
		cmp -s "$FIXTURE/expected-stderr" "$FIXTURE/stderr" || complain 'stderr is not the message and the last 40 lines of the log'
		;;
	preflight-log)
		grep -x 'pass environment: [1-9][0-9]* variables' "$PROJECT/target/setup/setup.log" >/dev/null ||
			complain 'the log lacks the pass line of preflight-env.sh'
		;;
	esac
	if [ -n "$caller_auto_install" ]; then
		printf '%s\n' "$want" >"$FIXTURE/expected-stderr"
		cmp -s "$FIXTURE/expected-stderr" "$FIXTURE/stderr" ||
			complain "expected only '$want' on stderr"
	fi
	if [ -n "$caller_auto_install" ]; then
		for probe in -s -m; do
			grep -Fx -e "uname (RUSTUP_AUTO_INSTALL=0) $probe" "$FIXTURE/startup-calls" >/dev/null ||
				complain "fake uname did not record $probe"
		done
	fi
	if [ -s "$FIXTURE/path-errors" ]; then
		IFS= read -r changed_path <"$FIXTURE/path-errors"
		complain "$changed_path saw a different PATH"
	fi
	temp_contents=$(ls -A "$TMPDIR")
	[ -z "$temp_contents" ] || complain 'download directory was not removed'
	system_temp_contents=$(ls -A "$FIXTURE/system-tmp")
	[ -z "$system_temp_contents" ] || complain 'download directory was left in the system temporary directory'
}

expected_call() {
	printf '%s\n' "$1" >>"$FIXTURE/expected-calls"
}

build_expected_calls() {
	: >"$FIXTURE/expected-calls"
	if [ "$no_downloads" = yes ]; then
		[ ! -e "$FIXTURE/download-dir" ] || complain 'download directory created before validation finished'
		return 0
	fi
	[ -s "$FIXTURE/download-dir" ] || complain 'download directory was not recorded'
	IFS= read -r download_dir <"$FIXTURE/download-dir"
	[ ! -e "$download_dir" ] || complain 'download directory was not removed'
	while IFS=' ' read -r asset_tool asset_url; do
		[ "$MODE" != "missing-pin-$asset_tool" ] || return 0
		[ -s "$FIXTURE/download-$asset_tool" ] || complain "no download recorded for $asset_tool"
		IFS= read -r downloaded <"$FIXTURE/download-$asset_tool"
		expected_call "curl -q --proto =https --tlsv1.2 --fail --silent --show-error --location --output $downloaded $asset_url"
		if [ "$MODE" = "download-$asset_tool" ]; then
			want="setup: download failed: $asset_url"
			return 0
		fi
		expected_call "hash $downloaded"
		if [ "$asset_tool" = "$download_stop" ]; then
			want="setup: sha256 mismatch for $asset_url"
			return 0
		fi
	done <"$FIXTURE/urls"
	IFS= read -r init <"$FIXTURE/download-rustup"
	expected_call "chmod +x $init"
	if [ "$stop" = chmod ]; then
		command_error "chmod +x $init"; return 0
	fi
	expected_call "$init -y --no-modify-path --default-toolchain none"
	if [ "$stop" = init ]; then
		command_error "$init -y --no-modify-path --default-toolchain none"; return 0
	fi
	expected_call "$rustup --version"
	[ "$stop" != rustup-version ] || return 0
	expected_call "$rustup set auto-self-update disable"
	[ "$stop" != rustup-set ] || return 0
	expected_call "$rustup toolchain install"
	[ "$stop" != rustup-toolchain ] || return 0
	expected_call "$rustup show active-toolchain"
	[ "$stop" != active-toolchain ] || return 0
	expected_call "$rustc -vV"
	[ "$stop" != rustc ] || return 0
	expected_call "$cargo -vV"
	[ "$stop" != cargo ] || return 0
	for installed in just nextest deny shellcheck shfmt actionlint mutants; do
		case $installed in
		mutants)
			tool='cargo-mutants'
			invocation="$mutants mutants --version"
			unpack=$mutants_kind
			;;
		just)
			tool=just
			invocation="$just --version"
			unpack=$just_kind
			;;
		nextest)
			tool='cargo-nextest'
			invocation="$nextest nextest --version"
			unpack=tar
			;;
		deny)
			tool='cargo-deny'
			invocation="$deny --version"
			unpack=tar
			;;
		shellcheck)
			tool=shellcheck
			invocation="$shellcheck --version"
			unpack=$shellcheck_kind
			;;
		actionlint)
			tool=actionlint
			invocation="$actionlint --version"
			unpack=$actionlint_kind
			;;
		shfmt)
			tool=shfmt
			invocation="$shfmt --version"
			unpack=raw
			;;
		esac
		if [ "$MODE" = unknown-asset ] && [ "$tool" = shfmt ]; then
			IFS= read -r unknown_file <"$FIXTURE/download-shfmt"
			want="setup: unknown asset type '$unknown_file'"
			return 0
		fi
		if [ "$unpack" != raw ]; then
			IFS= read -r archive <"$FIXTURE/download-$tool"
			unpack_dir=$download_dir/$tool
			if [ "$unpack" = zip ] && [ "$stop" = sysdir-lookup ]; then
				optional_call="mkdir $unpack_dir"
				command_error 'cygpath -u -S'
				return 0
			fi
			expected_call "mkdir $unpack_dir"
			if [ "$stop" = archive-mkdir ]; then
				command_error "mkdir $unpack_dir"
				return 0
			fi
			case $unpack in
			tar | crate)
				extractor=tar
				extraction="tar -xzf $archive -C $unpack_dir"
				;;
			zip)
				extractor=system-tar
				extraction="$WINDOWS_SYSTEM_DIR/tar.exe -xf $archive -C $unpack_dir"
				;;
			esac
			expected_call "$extraction"
			if [ "$stop" = "$extractor" ]; then
				command_error "$extraction"
				return 0
			fi
		fi
		if [ "$unpack" = crate ]; then
			if [ "$stop" = mutants-no-lock ]; then
				want='setup: cargo-mutants-1.2.3.crate has no Cargo.lock'
				return 0
			fi
			build="$cargo install --locked --path $unpack_dir/cargo-mutants-1.2.3 --root $unpack_dir/built --target-dir $unpack_dir/target"
			expected_call "$build"
			if [ "$stop" = mutants-build ]; then
				command_error "$build"
				return 0
			fi
		fi
		expected_call "@cp:$tool"
		[ "$stop" != cp ] || return 0
		expected_call "chmod +x $BIN_DIR/$tool$EXE"
		expected_call "$invocation"
		[ "$stop" != "$installed" ] || return 0
	done
	expected_call 'git config --local core.hooksPath .githooks'
	if [ "$stop" = git ]; then command_error 'git config --local core.hooksPath .githooks'; fi
}

check_calls() {
	{
		while IFS= read -r expected; do
			IFS= read -r actual <&3 || complain "missing call '$expected'"
			case $expected in
			@cp:*)
				copy_tool=${expected#*:}
				case $actual in
				"cp "*" $BIN_DIR/$copy_tool$EXE" | "cp "*" $BIN_DIR" | "cp "*" $BIN_DIR/") ;;
				*) complain "call was '$actual', expected copy to '$BIN_DIR/$copy_tool$EXE'" ;;
				esac
				;;
			*) [ "$actual" = "$expected" ] || complain "call was '$actual', expected '$expected'" ;;
			esac
			case $expected:$stop in
			@cp:*:cp)
				command_error "$actual"
				;;
			esac
		done
		if IFS= read -r actual <&3; then
			[ -n "$optional_call" ] && [ "$actual" = "$optional_call" ] ||
				complain "unexpected call '$actual'"
			if IFS= read -r actual <&3; then
				complain "unexpected call '$actual'"
			fi
		fi
	} <"$FIXTURE/expected-calls" 3<"$FIXTURE/calls"
}

run_case() {
	case_name=$1
	case_check=check_case
	case $2 in
	hooks-variables) case_check=check_hooks_variables ;;
	refused-variables) case_check=check_refused_variables ;;
	overrides) case_check=check_overrides ;;
	linked-tmpdir) case_check=check_linked_tmpdir ;;
	esac
	variant=
	set +e
	(
		set -e
		"$case_check" "$@"
	) >"$work/result" 2>"$work/harness-stderr"
	case_status=$?
	set -e
	if [ "$case_status" -eq 0 ]; then
		passed=$((passed + 1))
		printf 'ok %s\n' "$case_name"
	else
		failed=$((failed + 1))
		if [ -s "$work/result" ]; then
			IFS= read -r detail <"$work/result"
		elif [ -s "$work/harness-stderr" ]; then
			IFS= read -r detail <"$work/harness-stderr"
		else
			detail="test exited with status $case_status"
		fi
		printf 'FAIL %s: %s\n' "$case_name" "$detail"
	fi
}

check_fixture_git_environment() {
	fixture_git_test=yes
	REAL_GIT=$work/fixture-git
	cat >"$REAL_GIT" <<'FAKE'
#!/bin/sh
set -eu
root=${0%/*}
case $# in
    0)
        project=$(pwd -P)
        call=setup-child ;;
    3)
        [ "$1" = init ] && [ "$2" = -q ] || exit 92
        project=$3
        [ "${project##*/}" = other ] || exit 92
        command mkdir "$project"
        call=second-init ;;
    4)
        [ "$1" = -C ] && [ "$3" = init ] && [ "$4" = -q ] || exit 92
        project=$2
        call=first-init ;;
    6)
        [ "$1" = -C ] && [ "$3 $4 $5 $6" = 'config --local --get core.hooksPath' ] || exit 92
        project=$2
        call=config-read ;;
    *) exit 92 ;;
esac
case $project in "$root"/*/project|"$root"/*/other) ;; *) exit 92 ;; esac
fixture=${project%/*}
case ${fixture#"$root"/} in ''|.|..|*/*) exit 92 ;; esac
[ -d "$project" ] || exit 92
case $call in
    first-init|second-init)
        command mkdir "$project/.git"
        : >"$project/.git/config" ;;
esac
for key in GIT_DIR GIT_OBJECT_DIRECTORY gIt_iNdEx_fIlE; do
    case $key in
        GIT_DIR) present=${GIT_DIR+x}; value=${GIT_DIR-} ;;
        GIT_OBJECT_DIRECTORY) present=${GIT_OBJECT_DIRECTORY+x}; value=${GIT_OBJECT_DIRECTORY-} ;;
        gIt_iNdEx_fIlE) present=${gIt_iNdEx_fIlE+x}; value=${gIt_iNdEx_fIlE-} ;;
    esac
    if [ "$present" = x ]; then
        : >"$fixture/$call-$key"
        if [ "$value" = "$root/intentional" ]; then
            : >"$fixture/$call-$key-intentional"
        fi
    fi
done
: >"$fixture/$call"
FAKE
	"$REAL_CHMOD" +x "$REAL_GIT"
	"$REAL_MKDIR" "$work/intentional"
	unset GIT_DIR GIT_OBJECT_DIRECTORY gIt_iNdEx_fIlE
	for key in GIT_DIR GIT_OBJECT_DIRECTORY gIt_iNdEx_fIlE; do
		prepare "control-$key" success linux
		check_fixture_git_clean_start
		hooks_variable=$key=$work/intentional
		setup_script=$REAL_GIT
		fake_commands=
		EXPECTED_PATH=$fakes:$PATH
		export EXPECTED_PATH
		run_setup_child
		[ "$status" -eq 0 ] || complain "setup-child recorder failed for $key (status $status)"
		[ -f "$FIXTURE/setup-child" ] && [ -f "$FIXTURE/setup-child-$key-intentional" ] ||
			complain "setup-child recorder did not receive deliberate $key"
		for other_key in GIT_DIR GIT_OBJECT_DIRECTORY gIt_iNdEx_fIlE; do
			if [ "$other_key" != "$key" ] && [ -f "$FIXTURE/setup-child-$other_key" ]; then
				complain "deliberate input control for $key also received $other_key"
			fi
		done
		"$REAL_GIT" -C "$PROJECT" config --local --get core.hooksPath
		[ -f "$FIXTURE/config-read" ] || complain "inert git did not record the read after deliberate $key"
		[ ! -e "$FIXTURE/config-read-$key" ] ||
			complain "deliberate $key reached a fixture-owned git after the setup child"
		prepare "after-$key" success linux
		check_fixture_git_clean_start
	done
	leaks=
	for fixture_mode in success git-config git-dir git-common-dir; do
		GIT_DIR=
		GIT_OBJECT_DIRECTORY=
		gIt_iNdEx_fIlE=
		export GIT_DIR GIT_OBJECT_DIRECTORY gIt_iNdEx_fIlE
		prepare "inherited-$fixture_mode" "$fixture_mode" linux
		calls='first-init'
		case $fixture_mode in
		git-config | git-dir | git-common-dir)
			prepare_hooks_variable
			variant=
			calls='first-init second-init'
			;;
		esac
		for call in $calls; do
			[ -f "$FIXTURE/$call" ] || complain "inert git did not record $fixture_mode $call"
			for key in GIT_DIR GIT_OBJECT_DIRECTORY gIt_iNdEx_fIlE; do
				if [ -f "$FIXTURE/$call-$key" ]; then
					leaks="${leaks}${leaks:+; }$fixture_mode $call $key"
				fi
			done
		done
	done
	[ -z "$leaks" ] || complain "fixture-owned git inherited unexpected Git variables: $leaks"
}

check_linked_tmpdir() {
	mkdir "$work/real-tmp"
	MSYS=winsymlinks:sys ln -s "$work/real-tmp" "$work/linked-tmp"
	[ -L "$work/linked-tmp" ] || complain 'the temporary folder is not a link'
	status=0
	TMPDIR=$work/linked-tmp sh "$0" --fixture-git-environment >"$work/linked-result" 2>&1 || status=$?
	IFS= read -r first <"$work/linked-result" || :
	[ "$status" -eq 0 ] || complain "exit status $status with a linked TMPDIR: $first"
	[ "$first" = 'ok fixture_git_ignores_inherited_environment' ] || complain "the check printed '$first'"
}

check_fixture_git_clean_start() {
	[ -f "$FIXTURE/first-init" ] || complain 'inert git did not record the clean startup'
	for clean_key in GIT_DIR GIT_OBJECT_DIRECTORY gIt_iNdEx_fIlE; do
		[ ! -e "$FIXTURE/first-init-$clean_key" ] || complain "clean startup control received $clean_key"
	done
}

run_case fixture_git_ignores_inherited_environment fixture-git-environment linux
if [ "$fixture_git_test" = yes ]; then
	printf '%s passed, %s failed, %s skipped\n' "$passed" "$failed" "$skipped"
	[ "$passed" -eq 1 ] && [ "$failed" -eq 0 ] && [ "$skipped" -eq 0 ]
	exit $?
fi

run_case fixture_git_check_works_with_a_linked_tmpdir linked-tmpdir linux
run_case setup_installs_linux_assets_and_accepts_crlf_versions success linux
run_case setup_installs_macos_assets success mac
run_case setup_installs_mingw_assets_with_windows_cargo_home success mingw
run_case setup_installs_msys_assets_with_userprofile_fallback profile-fallback msys
run_case setup_installs_cygwin_assets success cygwin
run_case setup_uses_home_when_cargo_home_is_unset home-fallback linux
run_case setup_fails_on_an_unsupported_platform unsupported linux
run_case setup_rejects_unsupported_platform_with_auto_install_disabled unsupported linux 0
run_case setup_disables_auto_install_before_every_command_with_a_stand_in unsupported linux 1
run_case setup_fails_when_the_pin_file_is_missing unreadable-pin linux
run_case setup_fails_on_a_bad_pin_line bad-pin linux
run_case setup_fails_on_an_unknown_pin_tool unknown-tool linux
run_case setup_fails_on_an_unknown_pin_triple unknown-triple linux
run_case setup_fails_on_a_bad_pin_version bad-version linux
run_case setup_fails_on_a_bad_pin_hash bad-sha linux
run_case setup_fails_on_a_duplicate_pin duplicate-pin linux
run_case setup_fails_on_a_missing_pin missing-pin-shfmt linux
run_case setup_fails_on_a_missing_first_pin missing-pin-rustup linux
run_case setup_fails_when_rustup_toolchain_is_empty toolchain-empty linux
run_case setup_fails_when_rustup_toolchain_has_mixed_case toolchain-mixed mingw
run_case setup_refuses_the_variables_of_the_preflight_before_rustup_runs refused-variables linux
run_case setup_ignores_rustup_toolchain_text_inside_another_value toolchain-in-value linux
run_case setup_logs_the_pass_line_of_the_preflight preflight-log linux
run_case setup_prevents_implicit_toolchain_installs auto-install linux
run_case setup_ignores_user_curl_config curl-config linux
run_case setup_fails_on_an_unknown_asset_type unknown-asset linux
run_case setup_fails_without_a_windows_cargo_home_or_userprofile missing-profile mingw
run_case setup_fails_when_the_first_download_fails download-rustup linux
run_case setup_fails_when_the_last_download_fails download-cargo-mutants mac
run_case setup_fails_when_the_first_download_is_tampered tamper-rustup linux
run_case setup_fails_when_the_last_download_is_tampered tamper-cargo-mutants mac
run_case setup_fails_when_chmod_fails chmod linux
run_case setup_fails_when_rustup_init_fails rustup-init linux
run_case setup_fails_before_disabling_updates_on_a_rustup_version_mismatch rustup-version linux
run_case setup_fails_when_disabling_rustup_updates_fails rustup-set linux
run_case setup_fails_naming_mkdir_when_the_log_directory_cannot_be_created log-dir linux
run_case setup_fails_naming_the_log_when_it_cannot_be_created log-file linux
run_case setup_fails_when_toolchain_install_fails rustup-toolchain linux
run_case setup_accepts_the_project_file success linux
run_case setup_refuses_a_directory_override_before_a_compiler_runs overrides linux
run_case setup_fails_when_rustc_fails rustc linux
run_case setup_fails_on_an_unexpected_rustc_host wrong-host linux
run_case setup_fails_on_a_missing_rustc_host missing-host linux
run_case setup_fails_when_showing_the_active_toolchain_fails active-toolchain-exit linux
run_case setup_fails_when_rustup_shows_no_active_toolchain active-toolchain-silent linux
run_case setup_fails_when_cargo_version_fails cargo-exit linux
run_case setup_fails_when_cargo_release_differs_from_the_active_toolchain cargo-release linux
run_case setup_fails_when_cargo_release_is_missing cargo-missing-release linux
run_case setup_unpacks_archives_that_share_file_names success mingw
run_case setup_unpacks_linux_archives_that_share_file_names success linux
run_case setup_fails_when_creating_an_archive_directory_fails archive-mkdir linux
run_case setup_fails_when_tar_fails tar linux
run_case setup_fails_when_the_zip_extractor_fails system-tar mingw
run_case setup_fails_when_the_system_directory_lookup_fails sysdir-lookup mingw
run_case setup_installs_windows_zips_without_unzip success mingw
run_case setup_honors_tmpdir_on_macos tmpdir-space mac
run_case setup_fails_when_copy_fails cp linux
run_case setup_fails_when_a_version_command_prints_the_right_line_then_exits_nonzero just-exit linux
run_case setup_fails_on_a_just_version_near_miss just-version linux
run_case setup_fails_on_a_nextest_version_near_miss nextest-version linux
run_case setup_fails_on_a_cargo_deny_version_near_miss deny-version linux
run_case setup_fails_on_a_tab_joined_actionlint_version actionlint-tab linux
run_case setup_fails_on_a_short_actionlint_version actionlint-short linux
run_case setup_fails_when_actionlint_version_is_only_on_a_later_line actionlint-later-line linux
run_case setup_fails_on_a_shellcheck_second_line_near_miss shellcheck-version linux
run_case setup_fails_on_a_shfmt_version_near_miss shfmt-version linux
run_case setup_fails_when_shfmt_prints_two_lines shfmt-lines linux
run_case setup_fails_when_setting_hooks_path_fails git linux
run_case setup_builds_cargo_mutants_on_macos_from_its_source success mac
run_case setup_rebuilds_cargo_mutants_on_macos_even_when_right_version_is_installed mutants-installed mac
run_case setup_fails_when_the_macos_cargo_mutants_build_fails mutants-build mac
run_case setup_fails_when_the_macos_cargo_mutants_crate_has_no_cargo_lock mutants-no-lock mac
run_case setup_fails_on_a_missing_macos_cargo_mutants_pin_after_earlier_downloads missing-pin-cargo-mutants mac
run_case setup_fails_on_a_missing_linux_cargo_mutants_pin_after_earlier_downloads missing-pin-cargo-mutants linux
run_case setup_fails_on_a_missing_windows_cargo_mutants_pin_after_earlier_downloads missing-pin-cargo-mutants mingw
run_case setup_fails_when_the_cargo_mutants_download_fails download-cargo-mutants linux
run_case setup_fails_when_the_last_linux_download_cargo_mutants_is_tampered tamper-cargo-mutants linux
run_case setup_fails_when_the_last_windows_download_cargo_mutants_is_tampered tamper-cargo-mutants mingw
run_case setup_fails_on_an_installed_cargo_mutants_version_near_miss mutants-version linux
run_case setup_fails_on_an_installed_windows_cargo_mutants_version_near_miss mutants-version mingw
run_case setup_fails_on_an_installed_cargo_mutants_version_with_a_suffix mutants-suffix linux
run_case setup_fails_when_cargo_mutants_prints_its_version_then_exits_nonzero mutants-exit linux
run_case setup_sets_the_hooks_path_whatever_the_git_variables hooks-variables linux

printf '%s passed, %s failed, %s skipped\n' "$passed" "$failed" "$skipped"
[ "$failed" -eq 0 ]
