toolchain_cr=$(printf '\r')
toolchain_lf='
'

toolchain_read() {
	toolchain_said=$1
	toolchain_line=${toolchain_said%%"$toolchain_lf"*}
	toolchain_line=${toolchain_line%"$toolchain_cr"}
}

toolchain_check() {
	if [ -f rust-toolchain.toml ]; then
		case $toolchain_said in
		*" (directory override for '"*) ;;
		*)
			case $toolchain_line in
			*" (overridden by '"*"rust-toolchain.toml')") return 0 ;;
			*) ;;
			esac
			;;
		esac
	fi
	printf '%s: rustup does not follow rust-toolchain.toml but says: %s. Restore that file, or remove the override: rustup override unset\n' "$1" "$toolchain_line" >&2
	exit 1
}
