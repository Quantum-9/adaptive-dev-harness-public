set -eu
LC_ALL=C
export LC_ALL

st_mode=${1:-}
case $#-$st_mode in
1-run | 1-no-skips) ;;
*)
	printf 'shell-tests: expected run or no-skips\n' >&2
	exit 2
	;;
esac
set -- pins gate setup shell_tests
st_dead=http://127.0.0.1:9
st_bad=

if [ "$st_mode" = run ]; then
	mkdir -p target/shell
	for st_name; do
		st_log=target/shell/$st_name.out
		env -u NO_PROXY -u no_proxy http_proxy=$st_dead https_proxy=$st_dead HTTP_PROXY=$st_dead HTTPS_PROXY=$st_dead \
			ALL_PROXY=$st_dead all_proxy=$st_dead sh "tests/shell/${st_name}_test.sh" >"$st_log" 2>&1 || st_bad="$st_bad $st_name"
		cat "$st_log"
	done
	if [ -n "$st_bad" ]; then
		printf 'shell-tests: failed:%s\n' "$st_bad" >&2
		exit 1
	fi
	exit 0
fi

for st_name; do
	st_log=target/shell/$st_name.out
	st_status=0
	st_skips=$(grep '^skip ' "$st_log" 2>/dev/null) || st_status=$?
	case $st_status in
	0)
		while IFS= read -r st_line; do
			printf '%s: %s\n' "$st_log" "$st_line" >&2
		done <<EOF
$st_skips
EOF
		st_bad=1
		;;
	1) ;;
	*)
		printf 'shell-tests: cannot read %s\n' "$st_log" >&2
		st_bad=1
		;;
	esac
done
[ -z "$st_bad" ] || exit 1
