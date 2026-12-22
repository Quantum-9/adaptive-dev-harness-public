set -eu
LC_ALL=C
export LC_ALL
coordinator_names=$(awk 'BEGIN {
	for (name in ENVIRON)
		if (toupper(name) ~ /^(ADH_BUILD_ENGINE_PIN|ADH_M0_[A-Z0-9_]*)$/) print name
}')
for coordinator_name in $coordinator_names; do
	unset "$coordinator_name"
done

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

receipt_error() {
	printf 'nextest: %s\n' "$1" >&2
	exit 1
}

receipt_identity() {
	[ -d "$receipts" ] && [ ! -L "$receipts" ] || receipt_error 'lost receipt directory'
	case $platform in
	Darwin) stat -f '%d:%i:%u:%Lp' "$receipts" ;;
	*) stat -c '%d:%i:%u:%a' "$receipts" ;;
	esac
}

check_receipt_directory() {
	current=$(receipt_identity)
	[ "$current" = "$identity" ] || receipt_error 'receipt directory changed'
}

require_receipt() {
	file=$receipts/$1
	verified=$(find "$file" -prune -type f -user "$owner" -links 1 -print)
	[ "$verified" = "$file" ] || receipt_error "missing or linked $1"
	printf 'ok\n' | cmp -s - "$file" || receipt_error "invalid $1"
}

gate_nextest() (
	set -e
	platform=$(uname -s)
	owner=$(id -u)
	case $platform in
	MINGW* | MSYS* | CYGWIN*)
		native=$(pwsh.exe -NoProfile -NonInteractive -File "${0%/*}/../tests/proof/native/m0-acceptance-native.ps1" -Mode receipts)
		receipts=$(cygpath -au "$native")
		native_parent=$(cygpath -alw "${TMP:-$TEMP}")
		parent=$(cygpath -au "$native_parent")
		if [ "${receipts%/*}" != "${parent%/}" ]; then
			expected_folded_parent=$(printf '%s' "${parent%/}" | tr '[:upper:]' '[:lower:]')
			actual_folded_parent=$(printf '%s' "${receipts%/*}" | tr '[:upper:]' '[:lower:]')
			[ "$actual_folded_parent" = "$expected_folded_parent" ] || receipt_error 'unexpected native receipt parent'
			expected_id=$(stat -c '%d:%i' "${parent%/}")
			actual_id=$(stat -c '%d:%i' "${receipts%/*}")
			[ "$actual_id" = "$expected_id" ] || receipt_error 'different native receipt parent'
		fi
		name=${receipts##*/}
		suffix=${name#adh-results-}
		;;
	Linux | Darwin)
		if [ "$platform" = Darwin ]; then
			parent=${TMPDIR-$(getconf DARWIN_USER_TEMP_DIR)}
		else
			parent=${TMPDIR-/tmp}
		fi
		lf='
'
		cr=$(printf '\r')
		case $parent in
		*"$lf"* | *"$cr"*) receipt_error 'scratch parent must be one line' ;;
		/*) ;;
		*) receipt_error 'scratch parent must be absolute' ;;
		esac
		parent=$(CDPATH='' cd -P "$parent" && pwd -P)
		[ "$parent" != / ] || receipt_error 'invalid scratch parent'
		df -Pl "$parent" >/dev/null || receipt_error 'scratch parent must be local'
		ancestor=$parent
		while :; do
			trusted=$(find "$ancestor" -prune -type d \( -user "$owner" -o -user 0 \) \
				! \( \( -perm -0020 -o -perm -0002 \) ! -perm -1000 \) -print)
			[ "$trusted" = "$ancestor" ] || receipt_error 'unsafe scratch parent'
			[ "$ancestor" != / ] || break
			ancestor=${ancestor%/*}
			ancestor=${ancestor:-/}
		done
		random=$(od -An -N8 -tx1 /dev/urandom)
		suffix=$(printf '%s' "$random" | tr -d ' ')
		name=adh-results-$suffix
		receipts=$parent/$name
		;;
	*) receipt_error 'unsupported platform' ;;
	esac
	case $suffix in
	*[!0-9a-f]*) receipt_error 'invalid receipt suffix' ;;
	esac
	[ "${#suffix}" -eq 16 ] && [ "$name" = "adh-results-$suffix" ] || receipt_error 'invalid receipt name'
	case $platform in
	Linux | Darwin) mkdir -m 700 "$receipts" ;;
	esac
	trap 'rmdir "$receipts" || receipt_error "cannot remove empty receipt directory"' EXIT
	trap 'exit 129' HUP
	trap 'exit 130' INT
	trap 'exit 143' TERM
	identity=$(receipt_identity)
	trap 'check_receipt_directory; rm -rf "$receipts" || receipt_error "cannot clean receipt directory"' EXIT
	case $platform in
	Linux | Darwin)
		[ "${identity#*:*:}" = "$owner:700" ] || receipt_error 'receipt directory is not private'
		;;
	esac
	for file in "$receipts/task.ok" "$receipts/refusal.ok"; do
		[ ! -e "$file" ] && [ ! -L "$file" ] || receipt_error 'stale receipt'
	done
	ADH_M0_RECEIPTS=$name "$@" || exit "$?"
	check_receipt_directory
	require_receipt task.ok
	require_receipt refusal.ok
)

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
				if (/"metadata":/) metadata = 1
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
				if (metadata) fail("a Cargo.toml of ours has a metadata table, which can imitate the list of packages. Remove [package.metadata] and [workspace.metadata]")
				if (!count) fail("0 packages checked. See target/gate/packages.log for what hides them")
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
elif [ "$gate_name" = nextest ]; then
	set +e
	gate_nextest "$@" >>"$gate_out" 2>&1
	gate_status=$?
	set -e
	[ "$gate_status" -ne 0 ] || gate_ok=1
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
