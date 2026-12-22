set -eu
LC_ALL=C
export LC_ALL

case $#-${1:-} in
1-kani | 1-tlc | 2-kani | 2-tlc) ;;
*)
	printf 'proof-tools: expected kani or tlc, and at most one folder\n' >&2
	exit 2
	;;
esac

proof_fail() {
	printf 'proof-tools: %s\n' "$1" >&2
	exit 1
}

proof_run() {
	"$@" >>"$proof_log" 2>&1 || proof_fail "'$*' failed: see $proof_log"
}

. "${0%/*}/proof-lib.sh"
proof_os=$(uname -s)
proof_arch=$(uname -m)
proof_triple=$(proof_platform "$proof_os-$proof_arch")
[ -n "$proof_triple" ] || proof_fail "unsupported platform $proof_os-$proof_arch"
[ "$1-$proof_triple" != kani-x86_64-pc-windows-msvc ] || proof_fail 'Kani does not run on Windows itself'
. "${0%/*}/pins.sh"
pins_load .config/pins.txt

proof_root=${2:-target/proof-tools}
mkdir -p "$proof_root"
proof_root=$(CDPATH='' cd -- "$proof_root" && pwd -P)
proof_log=$proof_root/install.log
: >"$proof_log"
proof_tmp=$(mktemp -d "${TMPDIR:-/tmp}/proof-tools.XXXXXXXXXX")
trap 'rm -rf "$proof_tmp"' EXIT
proof_gh=https://github.com

proof_install() {
	proof_v=$(pins_version "$1" "$proof_triple")
	proof_sha=$(pins_sha256 "$1" "$proof_triple")
	proof_dir=$proof_root/$1-$proof_v
	proof_has=
	if [ -f "$proof_dir/.sha256" ]; then
		proof_has=$(cat "$proof_dir/.sha256")
	fi
	[ "$proof_has" != "$proof_sha" ] || return 0
	case $1 in
	kani) proof_url=$proof_gh/model-checking/kani/releases/download/kani-$proof_v/kani-$proof_v-$proof_triple.tar.gz ;;
	tlc) proof_url=$proof_gh/tlaplus/tlaplus/releases/download/v$proof_v/tla2tools.jar ;;
	temurin-jre)
		proof_n=${proof_v%+*}
		proof_b=${proof_v#*+}
		case $proof_triple in
		*-linux-gnu) proof_asset=x64_linux proof_type=tar.gz ;;
		*-apple-darwin) proof_asset=aarch64_mac proof_type=tar.gz ;;
		*) proof_asset=x64_windows proof_type=zip ;;
		esac
		proof_url=$proof_gh/adoptium/temurin21-binaries/releases/download/jdk-$proof_n%2B$proof_b/OpenJDK21U-jre_${proof_asset}_hotspot_${proof_n}_$proof_b.$proof_type
		;;
	*) proof_fail "unknown tool '$1'" ;;
	esac
	proof_file=$proof_tmp/${proof_url##*/}
	# EXTERNAL: https://curl.se/docs/manpage.html#-q Only a leading -q keeps user curl settings out of downloads.
	curl -q --proto =https --tlsv1.2 --fail --silent --show-error --location --output "$proof_file" "$proof_url" 2>>"$proof_log" ||
		proof_fail "download failed: $proof_url"
	case $proof_triple in
	*-apple-darwin) proof_got=$(shasum -a 256 "$proof_file") ;;
	*) proof_got=$(sha256sum "$proof_file") ;;
	esac
	[ "${proof_got%% *}" = "$proof_sha" ] || proof_fail "sha256 mismatch for $proof_url"
	proof_run rm -rf "$proof_dir"
	proof_run mkdir "$proof_dir"
	case $proof_file in
	*.tar.gz) proof_run tar -xzf "$proof_file" -C "$proof_dir" --strip-components=1 ;;
	*.zip)
		proof_run mkdir "$proof_tmp/zip"
		# EXTERNAL: https://learn.microsoft.com/en-us/windows/tar/ Windows system tar supports ZIP even when Git Bash's tar does not.
		proof_system=$(cygpath -u -S 2>>"$proof_log") || proof_fail "'cygpath -u -S' failed: see $proof_log"
		proof_run "$proof_system/tar.exe" -xf "$proof_file" -C "$proof_tmp/zip"
		proof_run mv "$proof_tmp"/zip/*/* "$proof_dir/"
		;;
	*.jar) proof_run cp "$proof_file" "$proof_dir/" ;;
	*) proof_fail "unknown asset type '${proof_file##*/}'" ;;
	esac
	printf '%s\n' "$proof_sha" >"$proof_dir/.sha256"
}

if [ "$1" = tlc ]; then
	proof_install tlc
	proof_install temurin-jre
	exit 0
fi

proof_install kani
read -r proof_channel <"$proof_dir/rust-toolchain-version" || [ -n "$proof_channel" ]
proof_run rustup toolchain install "$proof_channel" --profile minimal --component rust-src,llvm-tools,rustc-dev
proof_home=$(rustup show home 2>>"$proof_log") || proof_fail "'rustup show home' failed: see $proof_log"
proof_run ln -sfn "$proof_home/toolchains/$proof_channel" "$proof_dir/toolchain"
# EXTERNAL: https://github.com/model-checking/kani/blob/kani-0.68.0/src/lib.rs Kani's own launcher starts kani-driver under the name cargo-kani to choose its Cargo mode.
proof_run ln -sfn kani-driver "$proof_dir/bin/cargo-kani"
proof_want=$(cat "$proof_dir/rustc-version")
proof_got=$("$proof_dir/toolchain/bin/rustc" --version 2>>"$proof_log") || proof_fail "Kani's compiler does not start: see $proof_log"
[ "$proof_got" = "$proof_want" ] || proof_fail "Kani's compiler is '$proof_got', expected '$proof_want'"
