set -eu
LC_ALL=C
export LC_ALL
gate_index=${GIT_INDEX_FILE:-}
. "${0%/*}/git-env.sh"
if [ -n "$gate_index" ]; then
	GIT_INDEX_FILE=$gate_index
	export GIT_INDEX_FILE
fi

if [ "$#" -ne 1 ]; then
	printf 'gate: expected one check name\n' >&2
	exit 2
fi
gate_name=$1
gate_main=
case $gate_name in
packages) set -- cargo metadata --locked --no-deps --format-version 1 ;;
shellcheck) set -- shellcheck --norc -s sh -P SCRIPTDIR -o check-set-e-suppressed,check-extra-masked-returns,deprecate-which ;;
shfmt)
	set -- shfmt -ln posix -i 0
	gate_main=-d
	;;
actionlint) set -- actionlint -no-color ;;
deny) set -- cargo deny --locked check -D warnings ;;
fmt) set -- cargo fmt --all --check ;;
clippy) set -- cargo clippy --locked --workspace --all-targets -- -D warnings ;;
nextest) set -- cargo nextest run --locked --workspace ;;
*)
	printf "gate: unknown check '%s'\n" "$gate_name" >&2
	exit 2
	;;
esac

gate_ls() {
	gate_listed=1
	gate_files=
	gate_list=${gate_out%.log}.files
	if git ls-files -z -- "$@" >"$gate_list" 2>>"$gate_out"; then
		gate_files=$(tr '\0' '\n' <"$gate_list")
	else
		gate_listed=
		printf 'git ls-files failed\n' >>"$gate_out"
	fi
}

gate_with_files() {
	while IFS= read -r gate_file; do
		[ -z "$gate_file" ] || set -- "$@" "$gate_file"
	done <<EOF
$gate_files
EOF
	gate_status=0
	"$@" >>"$gate_out" 2>&1 || gate_status=$?
}

gate_packages() {
	gate_status=0
	"$@" >target/gate/packages.json 2>>"$gate_out" || gate_status=$?
	cat target/gate/packages.json >>"$gate_out"
	[ "$gate_status" -eq 0 ] || return 0
	gate_said=$(
		awk '
			function fail(message) { print "FAIL packages: " message; bad = 1 }
			function text(name, found) {
				if (!match(rest, "\"" name "\":\"([^\"\\\\]|\\\\.)*\"")) return ""
				found = substr(rest, RSTART + length(name) + 4, RLENGTH - length(name) - 5)
				rest = substr(rest, RSTART + RLENGTH)
				return found
			}
			listed && $0 != "" && $0 != "Cargo.toml" { tracked[++files] = $0 }
			listed { next }
			/"kind":\["(custom-build|proc-macro)"\]/ { runs = 1 }
			{
				rest = $0
				while ((path = text("manifest_path")) != "") manifest[++count] = path
				rest = $0
				if ((path = text("workspace_root")) != "") root = path
				gsub(/"metadata":null/, "")
				if (/"metadata":/) unreadable = 1
			}
			END {
				for (i = 1; i <= count; i++) {
					if (index(manifest[i], root) != 1) continue
					path = substr(manifest[i], length(root) + 1)
					if (root !~ /^\//) gsub(/\\\\/, "/", path)
					member[path] = 1
				}
				if (runs) fail("a package of ours runs code during the build. Remove its build script (build.rs, or build = in Cargo.toml) or its proc-macro")
				for (i = 1; i <= files; i++) {
					path = "/" tracked[i]
					gsub(/[\\"]/, "\\\\&", path)
					gsub(/\t/, "\\t", path)
					if (!(path in member)) fail(tracked[i] " is not in the workspace, so no check sees it. Add its folder to members in Cargo.toml")
				}
				if (!count) fail("0 packages checked. See target/gate/packages.log for what hides them")
				if (unreadable) fail("cannot read how much was checked. Compare the pinned tool\047s output with this spec: last 40 lines of target/gate/packages.log")
				if (bad) exit 1
				print count
			}
		' listed=0 target/gate/packages.json listed=1 - <<EOF
$gate_files
EOF
	) || gate_status=$?
	if [ "$gate_status" -eq 0 ]; then
		printf 'pass packages: %s packages\n' "$gate_said"
		exit 0
	fi
	printf '%s\n' "$gate_said" >&2
	case $gate_said in
	*"last 40 lines of $gate_log") tail -n 40 "$gate_log" >&2 ;;
	*) ;;
	esac
	exit 1
}

gate_log=target/gate/$gate_name.log
gate_out=$gate_log
mkdir -p target/gate
: >"$gate_out"
gate_listed=1
gate_files=
gate_none=
case $gate_name in
packages) gate_ls ':(icase,glob)**/Cargo.toml' ;;
shellcheck | shfmt)
	gate_ls scripts .githooks
	gate_none='no shell files'
	;;
actionlint)
	gate_ls .github/workflows
	gate_none='no workflow files'
	;;
*) ;;
esac
gate_ok=
if [ -n "$gate_listed" ] && [ -n "$gate_none" ] && [ -z "$gate_files" ]; then
	printf '%s\n' "$gate_none" >>"$gate_out"
elif [ -n "$gate_listed" ] && [ "$gate_name" = packages ]; then
	gate_packages "$@"
elif [ -n "$gate_listed" ]; then
	gate_with_files "$@" ${gate_main:+"$gate_main"}
	[ "$gate_status" -ne 0 ] || gate_ok=1
fi

gate_tests_ok=1
gate_count=0
if [ "$gate_name" = shellcheck ] || [ "$gate_name" = shfmt ]; then
	gate_out=target/gate/$gate_name-tests.log
	: >"$gate_out"
	gate_ls 'tests/shell/*.sh' 'tests/proof/*.sh'
	gate_status=0
	if [ -z "$gate_listed" ]; then
		gate_status=1
	elif [ -n "$gate_files" ] && [ "$gate_name" = shellcheck ]; then
		gate_with_files "$@" -f gcc
	elif [ -n "$gate_files" ]; then
		gate_with_files "$@" -l
	fi
	while IFS= read -r gate_line || [ -n "$gate_line" ]; do
		[ -z "$gate_line" ] || gate_count=$((gate_count + 1))
	done <"$gate_out"
	if [ "$gate_status" -ne 0 ] || [ "$gate_count" -ne 0 ]; then
		gate_tests_ok=
	fi
fi

if [ -n "$gate_ok" ] && [ -n "$gate_tests_ok" ]; then
	printf 'pass %s\n' "$gate_name"
	exit 0
fi
if [ -z "$gate_ok" ]; then
	printf 'FAIL %s: last 40 lines of %s\n' "$gate_name" "$gate_log" >&2
	tail -n 40 "$gate_log" >&2
fi
if [ -z "$gate_tests_ok" ]; then
	printf 'FAIL %s: tests lint: %s findings (for the Tester)\n' "$gate_name" "$gate_count" >&2
fi
exit 1
