set -eu
LC_ALL=C
export LC_ALL
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_NAMESPACE
dir=$(dirname "$0")
root=$(cd "$dir/../.." && pwd -P)
script="$root/scripts/audit.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/bin"
GIT_CONFIG_NOSYSTEM=1
GIT_CONFIG_GLOBAL="$tmp/gitconfig"
export GIT_CONFIG_NOSYSTEM GIT_CONFIG_GLOBAL
printf '[user]\n\tname = Audit Test\n\temail = audit@example.invalid\n[init]\n\tdefaultBranch = main\n[core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n' >"$GIT_CONFIG_GLOBAL"
printf '%s' '"rust-build-meta":{"target-directory":"/w/target","build-directory":"/w/target","base-output-directories":["debug"],"non-test-binaries":{},"build-script-out-dirs":{},"build-script-info":{},"linked-paths":[],"target-platforms":[],"target-platform":null}' >"$tmp/meta"
meta=$(cat "$tmp/meta")

cat >"$tmp/bin/cargo" <<'EOF'
#!/bin/sh
set -eu
[ "$#" -ge 2 ] || exit 97
[ "$1" = nextest ] || exit 97
[ "$2" = list ] || exit 97
shift 2
locked= ws= fmt= idf= ri=
while [ "$#" -gt 0 ]; do
	case $1 in
	--locked) locked=1 ;;
	--workspace) ws=1 ;;
	--message-format)
		[ "${2:-}" = json ] || exit 97
		fmt=1
		shift
		;;
	--ignore-default-filter) idf=1 ;;
	--run-ignored)
		[ "${2:-}" = all ] || exit 97
		ri=1
		shift
		;;
	*)
		printf 'fake cargo: unexpected argument %s\n' "$1" >&2
		exit 97
		;;
	esac
	shift
done
[ -n "$locked" ] || exit 97
[ -n "$ws" ] || exit 97
[ -n "$fmt" ] || exit 97
if [ -n "$idf" ] && [ -n "$ri" ]; then
	mode=full
elif [ -n "$idf$ri" ]; then
	exit 97
else
	mode=default
fi
rev=$(git rev-parse HEAD)
here=$(pwd -P)
printf '%s\t%s\t%s\t%s\n' "$mode" "$rev" "$here" "${CARGO_TARGET_DIR:-}" >>"${FAKE_CARGO_LOG:-/dev/null}"
printf '    Finished `test` profile [unoptimized + debuginfo] target(s)\n' >&2
if [ -f listing/fail ]; then
	printf 'error: could not compile `harness` (test "smoke")\n' >&2
	exit 101
fi
if [ -f "listing/$mode.json" ]; then
	exec cat "listing/$mode.json"
fi
src=listing/tests.txt
[ -f "$src" ] || src=/dev/null
meta=$(cat "$FAKE_META")
exec awk -v mode="$mode" -v meta="$meta" '
NF >= 4 {
	b = $1
	if (!(b in seen)) { seen[b] = 1; order[++n] = b }
	k = ++cnt[b]
	name[b, k] = $2
	ign[b, k] = $3 == "yes" ? "true" : "false"
	vis[b, k] = $4
	if ($4 == "hide") hid[b] = 1
}
END {
	total = 0
	for (i = 1; i <= n; i++) if (!(mode == "default" && hid[order[i]])) total += cnt[order[i]]
	printf "{%s,\"test-count\":%d,\"rust-suites\":{", meta, total
	for (i = 1; i <= n; i++) {
		b = order[i]
		pkg = b; sub(/::.*/, "", pkg)
		bn = b; sub(/.*::/, "", bn)
		kind = index(b, "::") ? "test" : "lib"
		st = mode == "default" && hid[b] ? "skipped-default-filter" : "listed"
		printf "%s\"%s\":{\"package-name\":\"%s\",\"binary-id\":\"%s\",\"binary-name\":\"%s\",\"package-id\":\"path+file:///w/crates/%s#%s@0.1.0\",\"kind\":\"%s\",\"binary-path\":\"/w/target/debug/deps/%s-0123456789abcdef\",\"build-platform\":\"target\",\"cwd\":\"/w/crates/%s\",\"status\":\"%s\",\"testcases\":{", (i > 1 ? "," : ""), b, pkg, b, bn, pkg, pkg, kind, bn, pkg, st
		if (st == "listed") for (k = 1; k <= cnt[b]; k++) {
			fm = "{\"status\":\"matches\"}"
			if (mode == "default" && vis[b, k] == "filt") fm = "{\"status\":\"mismatch\",\"reason\":\"default-filter\"}"
			else if (mode == "default" && ign[b, k] == "true") fm = "{\"status\":\"mismatch\",\"reason\":\"ignored\"}"
			printf "%s\"%s\":{\"kind\":\"test\",\"ignored\":%s,\"filter-match\":%s}", (k > 1 ? "," : ""), name[b, k], ign[b, k], fm
		}
		printf "}}"
	}
	printf "}}\n"
}' "$src"
EOF
chmod +x "$tmp/bin/cargo"
FAKE_META="$tmp/meta"
export FAKE_META

fail_case() {
	printf '%s\n' "$*" >"$c/why"
	exit 1
}

skip_case() {
	printf '%s\n' "$*" >"$c/why"
	exit 77
}

put() {
	f="$r/$1"
	shift
	d=$(dirname "$f")
	mkdir -p "$d"
	printf '%s\n' "$@" >"$f"
}

commit() {
	printf '%s\n\n' "$1" >"$c/msg"
	shift
	printf '%s\n' "$@" >>"$c/msg"
	git -C "$r" add -A
	git -C "$r" commit -q --no-verify -F "$c/msg"
	head=$(git -C "$r" rev-parse HEAD)
}

owners() {
	put .github/CODEOWNERS '/scripts/ @owner' '**/Cargo.toml @owner' '/.github/ @owner' "$@"
}

fresh() {
	n=$((n + 1))
	r="$c/r$n"
	git init -q "$r"
	owners
	put .gitignore /target
	put docs/adr/0001-first.md '# First'
	put scripts/a.sh 'set -eu'
	commit Base 'Why: fixture base'
	base=$head
}

seed() {
	commit Seed 'Why: fixture seed'
	base=$head
}

short() {
	printf '%.7s' "$1"
}

run_audit() {
	p=$1
	shift
	FAKE_CARGO_LOG="$c/cargo.log"
	: >"$FAKE_CARGO_LOG"
	export FAKE_CARGO_LOG
	set +e
	(
		cd "$r" || exit 99
		PATH="$p" sh "$script" "$@"
	) >"$c/out" 2>"$c/err"
	status=$?
	set -e
	cat "$c/out" "$c/err" >"$c/all"
}

audit() {
	run_audit "$tmp/bin:$PATH" "$@"
}

count_lines() {
	awk '
	function has(s, t,   i, L, m, b, a) {
		if (substr(t, 1, 1) == "~") return index(s, substr(t, 2)) > 0
		L = length(t); m = length(s)
		for (i = 1; i + L - 1 <= m; i++) {
			if (substr(s, i, L) != t) continue
			b = i > 1 ? substr(s, i - 1, 1) : " "
			a = i + L <= m ? substr(s, i + L, 1) : " "
			if (b !~ /[A-Za-z0-9_.\/-]/ && a !~ /[A-Za-z0-9_\/-]/) return 1
		}
		return 0
	}
	BEGIN { k = ARGC - 2; for (i = 1; i <= k; i++) { tok[i] = ARGV[i]; ARGV[i] = "" } }
	{ for (i = 1; i <= k; i++) if (!has($0, tok[i])) next; n++ }
	END { print n + 0 }' "$@" "$c/all"
}

want_status() {
	[ "$status" -eq "$1" ] || fail_case "exit $status, want $1"
}

want_pass() {
	want_status 0
	grep -Fxq 'pass audit' "$c/all" || fail_case "no 'pass audit' line"
}

want_fail() {
	want_status 1
	grep -Fxq "FAIL audit: $1 undeclared findings" "$c/all" || fail_case "no 'FAIL audit: $1 undeclared findings' line"
}

want_n() {
	w=$1
	shift
	got=$(count_lines "$@")
	[ "$got" -eq "$w" ] || fail_case "$got output lines with [$*], want $w"
}

want() {
	got=$(count_lines "$@")
	[ "$got" -ge 1 ] || fail_case "no output line with [$*]"
}

want_none() {
	want_n 0 "$@"
}

has_text() {
	[ -f "$1" ] || fail_case "missing ${1#"$c"/}"
	grep -Fq -e "$2" "$1" || fail_case "${1#"$c"/} lacks '$2'"
}

no_text() {
	[ -f "$1" ] || fail_case "missing ${1#"$c"/}"
	if grep -Fq -e "$2" "$1"; then
		fail_case "${1#"$c"/} shows '$2'"
	fi
}

want_exit2_naming() {
	[ "$status" -eq 2 ] || fail_case "$1: exit $status, want 2"
	s=$(short "$2")
	has_text "$c/err" "$s"
}

tc() {
	printf '"%s":{"kind":"test","ignored":%s,"filter-match":{"status":"%s"}}' "$1" "$2" "$3"
}

suite_json() {
	printf '"%s":{"package-name":"harness","binary-id":"harness::smoke","binary-name":"smoke","package-id":"path+file:///w/crates/harness#harness@0.1.0","kind":"test","binary-path":"/w/target/debug/deps/smoke-0123456789abcdef","build-platform":"target","cwd":"/w/crates/harness","status":"%s","testcases":{%s}}' "$1" "$2" "$3"
}

list_json() {
	s=$(suite_json harness::smoke "$2" "$3")
	printf '{%s,"test-count":%s,"rust-suites":{%s}}\n' "$meta" "$1" "$s"
}

clean_diff_passes() {
	fresh
	put listing/tests.txt 'harness::smoke a no match' 'harness::smoke b yes match'
	seed
	put src/lib.rs 'pub fn f() -> u8 {' '    1' '}'
	put docs/guide.md '# Guide' '#[allow(x)]' '// prose'
	put Cargo.lock '# This file is automatically @generated by Cargo.' 'version = 4'
	put notes/plain.txt '# not a checked type'
	put target/audit/audit.log STALE
	put target/audit/tests.log STALE
	commit 'Add a library' 'Why: clean change'
	audit "$base"
	want_pass
	no_text "$c/all" FAIL
	no_text "$r/target/audit/audit.log" STALE
	no_text "$r/target/audit/tests.log" STALE
}

declarations_are_one_per_finding_in_the_introducing_commit() {
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}' '#[allow(dead_code)]' 'fn b() {}'
	commit 'Add a' 'Why: missing declarations'
	audit "$base"
	want_fail 2
	want_n 2 allow src/a.rs undeclared
	want allow src/a.rs 1 undeclared
	want allow src/a.rs 3 undeclared
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}' '#[allow(dead_code)]' 'fn b() {}'
	commit 'Add a' 'Audit: allow src/a.rs — first fixture item' 'Why: partial declaration'
	audit "$base"
	want_fail 1
	want_n 1 allow src/a.rs declared
	want_n 1 allow src/a.rs undeclared
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	commit 'Add a' 'Audit: expect src/a.rs — wrong kind' 'Audit: allow src/b.rs — wrong path' 'Audit: allow src/a.rs — ' 'Audit: allow src/a.rs —' 'Audit: allow src/a.rs - hyphen delimiter' 'Audit: allow src/*.rs — wildcard' 'Audit: allow a.rs — partial path' 'Why: malformed declarations'
	audit "$base"
	want_fail 1
	want allow src/a.rs undeclared
	want_none allow src/a.rs declared
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	commit 'Add a' 'Why: undeclared first'
	s1=$(short "$head")
	put src/c.rs 'pub fn c() {}'
	commit 'Add c' 'Audit: allow src/a.rs — declared too late' 'Why: later declaration'
	audit "$base"
	want_fail 1
	want allow src/a.rs undeclared "~$s1"
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	commit 'Add a' 'Why: undeclared then reverted'
	s1=$(short "$head")
	put src/a.rs 'fn a() {}'
	commit 'Revert a' 'Why: revert'
	audit "$base"
	want_fail 1
	want allow src/a.rs undeclared "~$s1"
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}' '#[allow(dead_code)]' 'fn b() {}'
	commit 'Add a' 'Audit: allow src/a.rs — first fixture item' 'Audit: allow src/a.rs — second fixture item' 'Why: all declared'
	audit "$base"
	want_pass
	want_n 2 allow src/a.rs declared
	want_none undeclared allow
}

protected_paths_include_markdown_modes_and_both_sides_of_renames() {
	fresh
	put scripts/run.sh 'set -eu'
	put scripts/notes.md 'Notes'
	put scripts/gone.sh 'set -eu'
	put misc/b.txt b
	seed
	put scripts/notes.md 'Notes' 'More notes'
	chmod +x "$r/scripts/run.sh"
	git -C "$r" add -A
	git -C "$r" update-index --chmod=+x scripts/run.sh
	mkdir "$r/tools"
	git -C "$r" mv scripts/a.sh tools/a.sh
	git -C "$r" mv misc/b.txt scripts/b.txt
	rm "$r/scripts/gone.sh"
	put 'scripts/with space.sh' 'set -eu'
	commit 'Move scripts' 'Why: protected path changes'
	audit "$base"
	want_fail 6
	want protected-path scripts/notes.md undeclared
	want protected-path scripts/run.sh undeclared
	want protected-path scripts/a.sh undeclared
	want protected-path scripts/b.txt undeclared
	want protected-path scripts/gone.sh undeclared
	want protected-path 'scripts/with space.sh' undeclared
	want_none protected-path tools/a.sh
	want_none protected-path misc/b.txt
}

removing_ownership_does_not_hide_a_protected_edit() {
	fresh
	put .github/CODEOWNERS '**/Cargo.toml @owner' '/.github/ @owner'
	put scripts/a.sh 'set -eu' true
	commit 'Drop script ownership' 'Why: ownership removal'
	audit "$base"
	want_fail 2
	want protected-path scripts/a.sh undeclared
	want protected-path .github/CODEOWNERS undeclared
	fresh
	put tools/x.sh 'set -eu'
	seed
	owners '/tools/ @owner'
	put tools/x.sh 'set -eu' true
	commit 'Own tools' 'Why: ownership addition'
	audit "$base"
	want_fail 2
	want protected-path tools/x.sh undeclared
	want protected-path .github/CODEOWNERS undeclared
}

edit_script() {
	fresh
	put scripts/a.sh 'set -eu' true
}

protected_path_requires_adr_in_base_or_pr() {
	edit_script
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — ADR-0001 covers this' 'Why: base ADR'
	audit "$base"
	want_pass
	want protected-path scripts/a.sh declared
	edit_script
	put docs/adr/0002-second.md '# Second'
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — ADR-0002 introduces this' 'Why: PR ADR'
	audit "$base"
	want_pass
	edit_script
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — ADR-0003 arrives later' 'Why: ADR later in the PR'
	put docs/adr/0003-third.md '# Third'
	commit 'Add ADR' 'Why: ADR for the edit'
	audit "$base"
	want_pass
	edit_script
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — owner approved' 'Why: no ADR'
	audit "$base"
	want_fail 1
	want protected-path scripts/a.sh undeclared
	edit_script
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — ADR-0009 covers this' 'Why: wrong ADR'
	audit "$base"
	want_fail 1
	edit_script
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — ADR-001 covers this' 'Why: short ADR number'
	audit "$base"
	want_fail 1
	edit_script
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — ADR-0005 is local only' 'Why: untracked ADR'
	put docs/adr/0005-local.md '# Local'
	audit "$base"
	want_fail 1
	edit_script
	put docs/adr/0006-dir.md/inner.md '# Not a file'
	commit 'Edit a' 'Audit: protected-path scripts/a.sh — ADR-0006 is a directory' 'Why: ADR path is a tree'
	audit "$base"
	want_fail 1
}

cfg_clippy_excludes_lint_paths() {
	fresh
	put src/select.rs 'fn s() {}' 'cfg_select! {' 'unix => {}' 'clippy => {}' '_ => {}' '}'
	put src/plain.rs 'cfg_select! {' 'unix => { clippy::f(); }' '_ => {}' '}'
	put src/c.rs '#[cfg(not(clippy))]' 'fn a() {}' '#[cfg_attr(clippy, allow(dead_code))]' 'fn b() {}' '#[cfg(test)]' 'fn c() {}' '#[cfg_attr(test, allow(clippy::unwrap_used))]' 'fn d() {}' '#[cfg(all(unix, any(test, not( clippy ))))]' 'fn e() {}' '#[cfg(' '    clippy' ')]' 'fn f() {}' '#[cfg_attr(test, allow(clippy :: x))]' 'fn g() {}' '#[cfg_attr(' '    clippy,' '    allow(dead_code)' ')]' 'fn h() {}'
	commit 'Add c' 'Why: cfg clippy forms'
	audit "$base"
	want_fail 11
	want_only src/select.rs "$head" undeclared cfg-clippy:4
	want_only src/plain.rs "$head" undeclared cfg-clippy:2
	want_n 5 cfg-clippy src/c.rs undeclared
	want cfg-clippy src/c.rs 1
	want cfg-clippy src/c.rs 3
	want cfg-clippy src/c.rs 9
	want cfg-clippy src/c.rs 12
	want cfg-clippy src/c.rs 18
	want_none cfg-clippy src/c.rs 5
	want_none cfg-clippy src/c.rs 7
	want_none cfg-clippy src/c.rs 15
	want_n 4 allow src/c.rs undeclared
	want allow src/c.rs 3
	want allow src/c.rs 7
	want allow src/c.rs 15
	want allow src/c.rs 19
}

lint_levels_mutants_skip_and_shellcheck_rc_are_reported() {
	fresh
	put Cargo.toml '[workspace]' 'members = []' '' '[workspace.lints.clippy]' 'todo = "deny"' 'pedantic = { level = "deny", priority = -1 }' 'dbg_macro = "forbid"' 'x = "allow"' '' '[workspace.lints.rust]' 'unsafe_code = "forbid"'
	seed
	put Cargo.toml '[workspace]' 'members = ["crates/m"]' '' '[workspace.lints.clippy]' 'pedantic = { level = "allow", priority = -1 }' 'dbg_macro = "forbid"' 'unwrap_used = "allow"' 'new_deny = "deny"' '' '[workspace.lints.rust]' 'unsafe_code = "forbid"'
	put crates/m/Cargo.toml '[package]' 'name = "m"' 'version = "0.1.0"' '' '[lints.clippy]' 'expect_used.level = "allow"' 'pedantic = "warn"' '' '[lints.clippy.panic]' 'level = "allow"' 'priority = 1'
	put src/m.rs '#[mutants::skip]' 'fn a() {}' '#[cfg_attr(test, mutants::skip)]' 'fn b() {}'
	put .shellcheckrc 'disable=SC2086'
	put lib/shellcheckrc 'disable=SC2086'
	commit 'Loosen lints' 'Why: suppression kinds'
	audit "$base"
	want_fail 11
	want_n 3 lint-level Cargo.toml undeclared
	want_n 2 lint-level crates/m/Cargo.toml undeclared
	want protected-path Cargo.toml undeclared
	want protected-path crates/m/Cargo.toml undeclared
	want_n 2 mutants-skip src/m.rs undeclared
	want mutants-skip src/m.rs 1
	want mutants-skip src/m.rs 3
	want shellcheck-rc .shellcheckrc undeclared
	want shellcheck-rc lib/shellcheckrc undeclared
	fresh
	put crates/n/Cargo.toml '[package]' 'name = "n"' 'version = "0.1.0"' '' '[lints.clippy]' 'unwrap_used = ["allow"]'
	commit 'Add n' 'Why: unsupported lint syntax'
	audit "$base"
	want_status 2
}

manifest_change() {
	fresh
	put tests/gone/Cargo.toml '[package]' 'name = "gone"' 'version = "0.1.0"' '' '[lints.clippy]' 'todo = "deny"'
	put tests/short/Cargo.toml '[package]' 'name = "short"' 'version = "0.1.0"' '' '[lints.rust]' 'unsafe_code = "forbid"'
	seed
	rm "$r/tests/gone/Cargo.toml"
	put tests/short/Cargo.toml '[package]' 'name = "short"' 'version = "0.1.0"' '' '[lints.rust]'
}

show_tests_log() {
	rc=$?
	[ "$rc" -ne 0 ] || return 0
	printf '\ntarget/audit/tests.log holds:\n' >>"$c/why"
	cat "$r/target/audit/tests.log" >>"$c/why" 2>&1
}

want_logged() {
	awk -v head=" $1 lint-level $2:$3" -v body="$4" '
	after && $0 == body { found = 1 }
	{ after = length($0) >= length(head) && substr($0, length($0) - length(head) + 1) == head }
	END { exit !found }' "$r/target/audit/tests.log" || fail_case "tests.log lacks '$1 lint-level $2:$3' followed by its source line"
}

hidden_from_the_builder() {
	for t in tests/gone tests/short; do
		no_text "$c/all" "$t"
		no_text "$r/target/audit/audit.log" "$t"
	done
}

deleted_or_shortened_test_manifest_can_be_declared() {
	trap show_tests_log EXIT
	manifest_change
	commit 'Drop lint levels' 'Why: lost levels'
	audit "$base"
	want_status 1
	want_logged undeclared tests/gone/Cargo.toml 6 'todo = "deny"'
	want_logged undeclared tests/short/Cargo.toml 6 'unsafe_code = "forbid"'
	hidden_from_the_builder
	manifest_change
	commit 'Drop lint levels' \
		'Audit: lint-level tests/gone/Cargo.toml — manifest removed with its test' \
		'Audit: lint-level tests/short/Cargo.toml — level moved elsewhere' \
		'Audit: protected-path tests/gone/Cargo.toml — ADR-0001' \
		'Audit: protected-path tests/short/Cargo.toml — ADR-0001' \
		'Audit: test-file-removed tests/gone/Cargo.toml — manifest removed with its test' \
		'Why: lost levels'
	audit "$base"
	want_pass
	want_logged declared tests/gone/Cargo.toml 6 'todo = "deny"'
	want_logged declared tests/short/Cargo.toml 6 'unsafe_code = "forbid"'
	hidden_from_the_builder
}

attached_comments_and_split_suppressions_are_reported() {
	fresh
	put src/z.rs '#[allow(' '    dead_code' ')]' 'fn z() {}'
	seed
	put src/z.rs '#[allow(' '    unused' ')]' 'fn z() {}'
	put src/d.rs 'fn a() { x();//note }' 'fn b() { x/*note*/; }' '#[allow' '(dead_code)]' 'fn c() {}' '#[cfg_attr(test, expect /* why */ (unused))]' 'fn d() {}'
	put bin/x.sh 'true;#note'
	put cfg/a.toml 'x=1#note'
	commit 'Attached forms' 'Why: attached and split forms'
	audit "$base"
	want_fail 8
	want comment src/d.rs 1 undeclared
	want comment src/d.rs 2 undeclared
	want comment src/d.rs 6 undeclared
	want allow src/d.rs 3 undeclared
	want_n 1 allow src/d.rs
	want expect src/d.rs 6 undeclared
	want comment bin/x.sh 1 undeclared
	want comment cfg/a.toml 1 undeclared
	want_n 1 allow src/z.rs undeclared
	want allow src/z.rs 1
}

default_filter_changes_remove_runnable_tests() {
	filter_change
	commit 'Filter slow tests' 'Why: default filter'
	audit "$base"
	want_fail 3
	want shadow-config .config/nextest.toml undeclared
	has_text "$r/target/audit/tests.log" 'harness::smoke'
	has_text "$r/target/audit/tests.log" 'harness::slow'
	no_text "$c/all" 'harness::slow'
	filter_change
	commit 'Filter slow tests' 'Audit: shadow-config .config/nextest.toml — default filter for slow suites' 'Audit: test-removed .config/nextest.toml — harness::smoke b — excluded by the default filter' 'Audit: test-removed .config/nextest.toml — harness::slow c — suite hidden by default' 'Why: default filter'
	audit "$base"
	want_pass
	want shadow-config .config/nextest.toml declared
	filter_change
	commit 'Filter slow tests' 'Audit: shadow-config .config/nextest.toml — default filter for slow suites' 'Audit: test-removed src/lib.rs — harness::smoke b — path did not change' 'Audit: test-removed .config/nextest.toml — harness::slow d — wrong pair' 'Why: default filter'
	audit "$base"
	want_fail 2
}

filter_change() {
	fresh
	put src/lib.rs 'pub fn f() {}'
	put .config/nextest.toml '[profile.default]'
	put listing/tests.txt 'harness::smoke a no match' 'harness::smoke b no match' 'harness::slow c no match'
	seed
	put .config/nextest.toml '[profile.default]' 'default-filter = "not test(b) and not binary(slow)"'
	put listing/tests.txt 'harness::smoke a no match' 'harness::smoke b no filt' 'harness::slow c no hide'
}

malformed_list_cannot_be_declared_away() {
	ok_a=$(tc a false matches)
	ign_a=$(tc a true matches)
	ok_b=$(tc b false matches)
	bad_a=$(tc a false maybe)
	v=1
	while [ "$v" -le 9 ]; do
		fresh
		put listing/tests.txt 'harness::smoke a no match'
		seed
		f="$r/listing/default.json"
		case $v in
		1) printf '{"rust-suites":{"harness::smoke":' >"$f" ;;
		2) : >"$f" ;;
		3) list_json 1 listed "$bad_a" >"$f" ;;
		4)
			f="$r/listing/full.json"
			list_json 2 listed "$ok_a,$ok_a" >"$f"
			;;
		5)
			f="$r/listing/full.json"
			list_json 1 listed "$ign_a" >"$f"
			;;
		6) list_json 2 listed "$ok_a,$ok_b" >"$f" ;;
		7) list_json 1 bogus "$ok_a" >"$f" ;;
		8) printf '{%s,"test-count":0}\n' "$meta" >"$f" ;;
		*)
			s=$(suite_json harness::smoke listed "$ok_a")
			t=$(suite_json harness::smoke2 listed "$ok_b")
			printf '{%s,"test-count":2,"rust-suites":{%s,%s}}\n' "$meta" "$s" "$t" >"$f"
			;;
		esac
		commit 'Break listing' "Audit: test-removed listing/${f##*/} — harness::smoke a — declared away" 'Why: malformed listing'
		audit "$base"
		want_exit2_naming "variant $v" "$head"
		no_text "$c/all" 'pass audit'
		v=$((v + 1))
	done
}

inner_allow_is_reported() {
	fresh
	put src/lib.rs '#![allow(dead_code)]' '#![expect(unused)]' 'fn a() {}'
	commit 'Inner attributes' 'Why: inner suppression'
	audit "$base"
	want_fail 2
	want allow src/lib.rs 1 undeclared
	want expect src/lib.rs 2 undeclared
}

allow_inside_a_multiline_cfg_attr_is_reported() {
	fresh
	put src/e.rs '#[cfg_attr(' '    test,' '    allow(clippy::panic, reason = "x")' ')]' 'fn t() {}'
	commit 'Multi-line cfg_attr' 'Why: nested allow'
	audit "$base"
	want_fail 1
	want allow src/e.rs 3 undeclared
	want_none cfg-clippy src/e.rs
}

method_named_allow_or_expect_is_not_reported() {
	fresh
	put src/p.rs 'fn p(perms: P, v: Option<u8>) {' '    perms.allow(x);' '    Policy::allow(x);' '    allowed(x);' '    v.expect("msg");' '    Option::expect(v, "m");' '    skip_whitespace();' '    let url = "https://x";' '    let s = "a // b";' '}' '#[allow(dead_code)]' 'fn q() {}'
	commit 'Method calls' 'Why: methods are not suppressions'
	audit "$base"
	want_fail 1
	want_n 1 allow src/p.rs
	want allow src/p.rs 11 undeclared
	want_none expect src/p.rs
	want_none comment src/p.rs
}

doc_comment_is_reported() {
	fresh
	put src/lib.rs '//! Crate docs.' '/// Returns the id.' 'pub fn id() -> u8 { 1 }'
	commit 'Doc comments' 'Why: doc comments'
	audit "$base"
	want_fail 2
	want comment src/lib.rs 1 undeclared
	want comment src/lib.rs 2 undeclared
}

safety_and_external_comments_are_not_reported() {
	fresh
	put crates/harness-os/src/job.rs '// SAFETY: the handle is owned by this struct' 'unsafe fn s() {}' '// EXTERNAL: https://github.com/rust-lang/rust/issues/1 vendor bug' 'fn e() {}'
	put bin/e.sh '# EXTERNAL: https://github.com/koalaman/shellcheck/issues/1 tar quirk' true
	commit 'Allowed comments' 'Why: allowed comment forms'
	audit "$base"
	want_pass
	fresh
	put .githooks/pre-commit '#!/bin/sh' true
	put .githooks/post-merge true '#!/bin/sh'
	commit 'Hooks' 'Why: hook shebang'
	audit "$base"
	want_fail 3
	want shadow-config .githooks/pre-commit undeclared
	want shadow-config .githooks/post-merge undeclared
	want_none comment .githooks/pre-commit
	want comment .githooks/post-merge 2 undeclared
	fresh
	put src/n.rs '// SAFETY: ' 'fn n() {}'
	put src/o.rs '// SAFETY: …' 'fn o() {}'
	put bin/b.sh '#!/bin/sh' true
	put bin/c.sh '# EXTERNAL: http://example.com/x plain http' true
	put .config/pins.txt '# pinned 2026-12-01'
	commit 'Near misses' 'Why: comment near misses'
	audit "$base"
	want_fail 6
	want comment src/n.rs 1 undeclared
	want comment src/o.rs 1 undeclared
	want comment bin/b.sh 1 undeclared
	want comment bin/c.sh 1 undeclared
	want comment .config/pins.txt 1 undeclared
	want shadow-config .config/pins.txt undeclared
}

hash_inside_shell_parameter_expansion_is_not_reported() {
	fresh
	put bin/h.sh "list='a b'" "n=\${#list}" "[ \"\$#\" -eq 1 ]" 'x=a#b' "printf '%s\\n' \"# shellcheck\"" "printf '%s\\n' '# quoted'"
	commit 'Hash forms' 'Why: hash in arguments'
	audit "$base"
	want_pass
	fresh
	put bin/s.sh 'set -eu # strict' '  #shellcheck source=pins.sh' '# shellcheck disable=SC2086'
	commit 'Directives' 'Why: directive and comment'
	audit "$base"
	want_fail 3
	want comment bin/s.sh 1 undeclared
	want shellcheck-directive bin/s.sh 2 undeclared
	want shellcheck-directive bin/s.sh 3 undeclared
	want_none comment bin/s.sh 2
	want_none comment bin/s.sh 3
}

gitattributes_binary_does_not_hide_lines() {
	fresh
	put src/a.rs 'fn a() {}'
	put cfg/b.toml 'x = 1'
	seed
	git -C "$r" config diff.external false
	git -C "$r" config diff.blank.textconv true
	put .gitattributes '*.rs binary' '*.toml diff=blank'
	put src/a.rs 'fn a() {}' '#[allow(x)]' 'fn b() {}'
	put cfg/b.toml 'x = 1' 'y = 2 # hidden'
	commit 'Binary attributes' 'Why: attributes cannot hide lines'
	audit "$base"
	want_fail 2
	want allow src/a.rs 2 undeclared
	want comment cfg/b.toml 2 undeclared
}

rustfmt_skip_variants_are_reported() {
	fresh
	put src/f.rs '#![rustfmt::skip]' '#[rustfmt::skip]' 'fn a() {}' '#[rustfmt::skip::macros(vec)]' 'fn b() {}' '#[cfg_attr(test, rustfmt_skip)]' 'fn c() {}' 'fn d() { skip_whitespace(); }'
	commit 'Rustfmt skips' 'Why: rustfmt skips'
	audit "$base"
	want_fail 4
	want rustfmt-skip src/f.rs 1 undeclared
	want rustfmt-skip src/f.rs 2 undeclared
	want rustfmt-skip src/f.rs 4 undeclared
	want rustfmt-skip src/f.rs 6 undeclared
}

renamed_test_is_reported_as_removed() {
	rename_test
	commit 'Rename smoke' 'Why: rename'
	audit "$base"
	want_fail 2
	want_none crates/h/tests/smoke.rs
	no_text "$c/all" 'h::smoke'
	has_text "$r/target/audit/tests.log" crates/h/tests/smoke.rs
	has_text "$r/target/audit/tests.log" 'h::smoke'
	rename_test
	commit 'Rename smoke' 'Audit: test-file-removed crates/h/tests/smoke.rs — renamed to basic' 'Audit: test-removed crates/h/tests/smoke.rs — h::smoke a — rename to h::basic a — clearer name' 'Why: rename'
	audit "$base"
	want_pass
}

rename_test() {
	fresh
	put crates/h/tests/smoke.rs '#[test]' 'fn a() {}'
	put listing/tests.txt 'h::smoke a no match'
	seed
	git -C "$r" mv crates/h/tests/smoke.rs crates/h/tests/basic.rs
	put listing/tests.txt 'h::basic a no match'
}

undeclared_removal_identity_is_tester_only() {
	fresh
	put crates/harness/tests/smoke.rs '#[test]' 'fn secret_alpha() {}' '#[test]' 'fn kept() {}'
	put crates/harness/src/lib.rs 'pub fn v() {}' '#[cfg(test)]' 'mod t {' '    #[test]' '    fn visible() {}' '}'
	put listing/tests.txt 'harness::smoke secret_alpha no match' 'harness::smoke kept no match' 'harness src/visible.rs no match'
	seed
	put crates/harness/tests/smoke.rs '#[test]' 'fn kept() {}'
	put crates/harness/src/lib.rs 'pub fn v() {}'
	put listing/tests.txt 'harness::smoke kept no match'
	commit 'Drop tests' 'Why: undeclared removal'
	audit "$base"
	want_fail 2
	for t in secret_alpha 'harness::smoke' src/visible.rs; do
		no_text "$c/all" "$t"
		no_text "$r/target/audit/audit.log" "$t"
		has_text "$r/target/audit/tests.log" "$t"
	done
}

renamed_filtered_test_has_no_removal_finding() {
	fresh
	put crates/h/tests/smoke.rs '#[test]' 'fn old_name() {}'
	put listing/tests.txt 'h::smoke old_name no filt'
	seed
	put crates/h/tests/smoke.rs '#[test]' 'fn new_name() {}'
	put listing/tests.txt 'h::smoke new_name no filt'
	commit 'Rename filtered' 'Audit: test-removed crates/h/tests/smoke.rs — h::smoke old_name — rename to h::smoke new_name — clearer name' 'Why: filtered rename'
	audit "$base"
	want_pass
	want_listed "$base" "$head"
}

new_ignored() {
	fresh
	put crates/h/tests/smoke.rs '#[test]' 'fn a() {}'
	put listing/tests.txt 'h::smoke a no match'
	seed
	put crates/h/tests/smoke.rs '#[test]' 'fn a() {}' '#[test]' '#[ignore]' 'fn b() {}'
	put crates/h/tests/slow.rs '#[test]' '#[ignore]' 'fn c() {}'
	put listing/tests.txt 'h::smoke a no match' 'h::smoke b yes match' 'h::slow c yes hide'
}

new_test_added_ignored_requires_a_declaration() {
	new_ignored
	commit 'Add ignored tests' 'Why: ignored additions'
	audit "$base"
	want_fail 2
	has_text "$r/target/audit/tests.log" 'h::slow'
	no_text "$c/all" 'h::slow'
	new_ignored
	commit 'Add ignored tests' 'Audit: test-ignored crates/h/tests/smoke.rs — h::smoke b — flaky on CI' 'Audit: test-ignored crates/h/tests/slow.rs — h::slow c — slow suite' 'Why: ignored additions'
	audit "$base"
	want_pass
}

to_ignored() {
	fresh
	put crates/h/tests/smoke.rs '#[test]' 'fn a() {}' '#[test]' 'fn b() {}'
	put listing/tests.txt 'h::smoke a no match' 'h::smoke b no match'
	seed
	put crates/h/tests/smoke.rs '#[test]' 'fn a() {}' '#[test]' '#[ignore]' 'fn b() {}'
	put listing/tests.txt 'h::smoke a no match' 'h::smoke b yes match'
}

runnable_to_ignored_reports_one_ignore_and_the_count_drop() {
	to_ignored
	commit 'Ignore b' 'Why: ignore'
	audit "$base"
	want_fail 1
	has_text "$r/target/audit/tests.log" 'h::smoke'
	to_ignored
	commit 'Ignore b' 'Audit: test-ignored crates/h/tests/smoke.rs — h::smoke b — flaky on CI' 'Why: ignore'
	audit "$base"
	want_pass
}

unchanged_ignored_test_is_not_reported_again() {
	fresh
	put crates/h/tests/smoke.rs '#[test]' 'fn a() {}' '#[test]' '#[ignore]' 'fn b() {}'
	put listing/tests.txt 'h::smoke a no match' 'h::smoke b yes match' 'h::hidden c yes hide'
	seed
	put crates/h/tests/smoke.rs '#[test]' 'fn a() {}' '#[test]' '#[ignore]' 'fn b() {}' 'fn helper() {}'
	commit 'Touch tests' 'Why: unchanged ignore'
	audit "$base"
	want_pass
	want_listed "$base" "$head"
}

test_list_failure_fails_the_audit() {
	fresh
	put listing/fail x
	commit 'Break build' 'Audit: test-removed listing/fail — harness::smoke a — declared away' 'Why: list failure'
	audit "$base"
	want_exit2_naming head "$head"
	has_text "$c/err" test-list-failed
	no_text "$c/all" 'pass audit'
	fresh
	put listing/fail x
	seed
	rm "$r/listing/fail"
	put src/lib.rs 'pub fn f() {}'
	commit 'Fix build' 'Why: base list failure'
	audit "$base"
	want_exit2_naming base "$base"
	has_text "$c/err" test-list-failed
}

test_file_findings_are_counted_not_shown() {
	fresh
	put crates/h/tests/t.rs '// MARKER_q7Zx' '#[allow(dead_code)]' 'fn t() {}'
	put tests/shell/x_test.sh 'true # MARKER_q7Zx_sh'
	put src/a.rs '// visible'
	commit 'Test comments' 'Why: private test findings'
	audit "$base"
	want_fail 4
	has_text "$c/all" '3 findings in test files'
	want comment src/a.rs undeclared
	no_text "$c/all" MARKER_q7Zx
	no_text "$c/all" crates/h/tests/t.rs
	no_text "$c/all" tests/shell/x_test.sh
	no_text "$r/target/audit/audit.log" MARKER_q7Zx
	has_text "$r/target/audit/tests.log" MARKER_q7Zx
	has_text "$r/target/audit/tests.log" MARKER_q7Zx_sh
}

shadow_config_match_ignores_case() {
	fresh
	put rustfmt.toml 'edition = "2021"'
	seed
	rm "$r/rustfmt.toml"
	put crates/x/.Cargo/config.toml '[build]'
	put CLIPPY.toml 'msrv = "1.80"'
	put sub/.RustFmt.toml 'edition = "2021"'
	put Rust-Toolchain stable
	put .Config/a.json '{}'
	put .GitHooks/x true
	put docs/clippy.toml.md Doc
	put my.cargo/x.toml '[a]'
	put sub/.config/y.json '{}'
	commit 'Shadow configs' 'Why: case-insensitive shadows'
	audit "$base"
	want_fail 7
	for p in rustfmt.toml crates/x/.Cargo/config.toml CLIPPY.toml sub/.RustFmt.toml Rust-Toolchain .Config/a.json .GitHooks/x; do
		want shadow-config "$p" undeclared
	done
	want_none shadow-config docs/clippy.toml.md
	want_none shadow-config my.cargo/x.toml
	want_none shadow-config sub/.config/y.json
}

want_listed() {
	[ -f "$c/cargo.log" ] || fail_case "cargo never ran"
	rp=$(cd "$r" && pwd -P)
	bad=$(awk -F '\t' -v rp="$rp" -v want="$*" '
	{ seen[$1 " " $2] = 1
	  if ($3 == rp) bad = "cargo ran in the source checkout"
	  if ($4 !~ /^(\/|[A-Za-z]:)/ || index($4, "target") == 0) bad = "CARGO_TARGET_DIR not an absolute target path: " $4
	  if (NR > 1 && $4 != t) bad = "CARGO_TARGET_DIR differs between listings"
	  t = $4 }
	END { k = split(want, w, " ")
	  for (i = 1; i <= k; i++) if (!(("default " w[i]) in seen) || !(("full " w[i]) in seen)) bad = "missing default or full listing at " w[i]
	  if (NR == 0) bad = "cargo never ran"
	  print bad }' "$c/cargo.log")
	[ -z "$bad" ] || fail_case "$bad"
}

snapshot() {
	git -C "$r" --no-optional-locks status --porcelain=v1 -z --untracked-files=all >"$c/$1.status"
	cp "$r/.git/index" "$c/$1.index"
	cp "$r/.git/config" "$c/$1.config"
	cp "$r/.git/HEAD" "$c/$1.head"
	git -C "$r" --no-optional-locks for-each-ref --format='%(refname) %(objectname)' >"$c/$1.refs"
	git -C "$r" --no-optional-locks worktree list --porcelain >"$c/$1.worktrees"
}

audit_leaves_the_repository_unchanged() {
	fresh
	put listing/tests.txt 'harness::smoke a no match'
	seed
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	put listing/tests.txt 'harness::smoke b no match'
	commit 'Add a' 'Why: finding'
	put scripts/a.sh 'set -eu' 'dirty'
	put staged.txt staged
	git -C "$r" add staged.txt
	put loose.txt loose
	snapshot before
	audit "$base"
	want_fail 2
	snapshot after
	for k in status index config head refs worktrees; do
		cmp -s "$c/before.$k" "$c/after.$k" || fail_case "$k changed"
	done
}

each_revision_is_listed_in_a_clone_with_one_target_dir() {
	fresh
	put listing/tests.txt 'harness::smoke a no match'
	seed
	put src/a.rs 'fn a() {}'
	commit 'Add a' 'Why: first'
	c1=$head
	put src/b.rs 'fn b() {}'
	commit 'Add b' 'Why: second'
	audit "$base"
	want_pass
	want_listed "$base" "$c1" "$head"
}

bad_arguments_exit_2_without_a_log() {
	fresh
	put src/x.rs 'fn x() {}'
	commit 'Add x' 'Why: arguments'
	tree=$(git -C "$r" rev-parse "HEAD^{tree}")
	for args in none extra nope tree empty; do
		case $args in
		none) audit ;;
		extra) audit "$base" "$base" ;;
		nope) audit nope ;;
		tree) audit "$tree" ;;
		*) audit '' ;;
		esac
		[ "$status" -eq 2 ] || fail_case "$args: exit $status, want 2"
		[ ! -e "$r/target/audit" ] || fail_case "$args: wrote target/audit"
	done
}

merge_in_range_is_rejected() {
	fresh
	git -C "$r" checkout -q -b side
	put side.txt side
	commit Side 'Why: side branch'
	git -C "$r" checkout -q main
	put main.txt main
	commit Main 'Why: main branch'
	git -C "$r" merge -q --no-ff --no-edit side
	audit "$base"
	want_status 2
}

real_nextest_list_reports_a_newly_ignored_test() {
	command -v cargo >/dev/null 2>&1 || skip_case 'cargo not on PATH'
	if [ -z "${RUSTUP_TOOLCHAIN:-}" ] && command -v rustup >/dev/null 2>&1; then
		active=$(cd "$root" && rustup show active-toolchain)
		RUSTUP_TOOLCHAIN=${active%% *}
		export RUSTUP_TOOLCHAIN
	fi
	fresh
	put Cargo.toml '[package]' 'name = "fixture"' 'version = "0.1.0"' 'edition = "2021"'
	put src/lib.rs 'pub fn one() -> u8 {' '    1' '}'
	put tests/smoke.rs '#[test]' 'fn a() {' '    assert_eq!(fixture::one(), 1);' '}' '#[test]' 'fn b() {' '    assert_eq!(fixture::one(), 1);' '}'
	(cd "$r" && cargo generate-lockfile --offline -q)
	seed
	put tests/smoke.rs '#[test]' 'fn a() {' '    assert_eq!(fixture::one(), 1);' '}' '#[test]' '#[ignore]' 'fn b() {' '    assert_eq!(fixture::one(), 1);' '}'
	commit 'Ignore b' 'Why: real listing'
	run_audit "$PATH" "$base"
	want_fail 1
	has_text "$r/target/audit/tests.log" 'fixture::smoke'
	no_text "$c/all" 'fixture::smoke'
}

totals_count_declared_and_undeclared_findings() {
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}' '#[allow(dead_code)]' 'fn b() {}' '// undeclared note'
	put tests/shell/x_test.sh 'true # declared note'
	put crates/h/tests/t.rs '#[allow(dead_code)]' 'fn t() {}'
	commit 'Mixed findings' 'Audit: allow src/a.rs — first fixture item' 'Audit: allow src/a.rs — second fixture item' 'Audit: comment tests/shell/x_test.sh — fixture note' 'Why: totals'
	audit "$base"
	want_fail 2
	grep -Fxq 'audit: 3 declared, 2 undeclared' "$c/all" || fail_case "no 'audit: 3 declared, 2 undeclared' line"
	has_text "$c/all" '2 findings in test files'
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	commit 'Source finding' 'Audit: allow src/a.rs — fixture item' 'Why: totals without test files'
	audit "$base"
	want_pass
	grep -Fxq 'audit: 1 declared, 0 undeclared' "$c/all" || fail_case "no 'audit: 1 declared, 0 undeclared' line"
	no_text "$c/all" 'findings in test files'
}

want_drop() {
	s=$(short "$head")
	for f in "$c/all" "$r/target/audit/audit.log"; do
		[ -f "$f" ] || fail_case "missing ${f#"$c"/}"
		grep -Eq "(^|[^0-9a-f])${s}[0-9a-f]* runnable test count dropped by $1\$" "$f" || fail_case "${f#"$c"/} lacks '$s runnable test count dropped by $1'"
	done
}

want_no_drop() {
	no_text "$c/all" 'runnable test count dropped'
	no_text "$r/target/audit/audit.log" 'runnable test count dropped'
}

count_change() {
	fresh
	put listing/tests.txt 'h::smoke a no match' 'h::smoke b no match' 'h::smoke c no match'
	seed
	put listing/tests.txt "$@"
	commit 'Change tests' 'Why: runnable count'
	audit "$base"
}

runnable_count_drop_is_reported_only_when_it_happens() {
	count_change 'h::smoke a no match' 'h::smoke c yes match'
	want_fail 2
	want_drop 2
	count_change 'h::smoke a no match' 'h::smoke b no match' 'h::smoke z no match'
	want_fail 1
	want_no_drop
	count_change 'h::smoke a no match' 'h::smoke b no match' 'h::smoke c no match' 'h::smoke d no match'
	want_pass
	want_no_drop
}

base_that_starts_with_a_dash_is_a_usage_error() {
	fresh
	put src/x.rs 'fn x() {}'
	commit 'Add x' 'Why: clean change'
	git -C "$r" update-ref refs/heads/-base "$base" || skip_case 'cannot create a ref that starts with a dash'
	got=$(git -C "$r" rev-parse --verify refs/heads/-base)
	[ "$got" = "$base" ] || fail_case 'the ref -base does not name the base commit'
	audit -base
	want_status 2
	no_text "$c/all" 'pass audit'
	[ ! -e "$r/target/audit" ] || fail_case 'wrote target/audit'
}

commit_script_by_plumbing() {
	name=$1
	shift
	printf '%s\n\n' 'Add a script' >"$c/msg"
	printf '%s\n' "$@" >>"$c/msg"
	printf 'set -eu\n' >"$c/blob"
	blob=$(git -C "$r" hash-object -w --no-filters "$c/blob")
	git -C "$r" ls-tree -z "$base:scripts" >"$c/sub"
	printf '100644 blob %s\t%s\0' "$blob" "$name" >>"$c/sub"
	sub=$(git -C "$r" mktree -z <"$c/sub") || skip_case 'git mktree cannot store this path'
	git -C "$r" ls-tree "$base" >"$c/listed"
	awk -F '\t' '$2 != "scripts"' "$c/listed" >"$c/top"
	printf '040000 tree %s\tscripts\n' "$sub" >>"$c/top"
	tree=$(git -C "$r" mktree <"$c/top")
	head=$(git -C "$r" commit-tree "$tree" -p "$base" -F "$c/msg")
	git -C "$r" update-ref HEAD "$head"
}

newline_path_cannot_be_declared_away() {
	fresh
	commit_script_by_plumbing ab.sh 'Audit: protected-path scripts/ab.sh — ADR-0001' 'Why: control without a newline'
	audit "$base"
	want_pass
	want protected-path scripts/ab.sh declared
	fresh
	nl=$(printf 'a\nb.sh_')
	nl=${nl%_}
	commit_script_by_plumbing "$nl" \
		"Audit: protected-path scripts/$nl — ADR-0001" \
		'Audit: protected-path scripts/a — ADR-0001' \
		'Audit: protected-path scripts/a\nb.sh — ADR-0001' \
		'Audit: protected-path "scripts/a\nb.sh" — ADR-0001' \
		'Why: newline path'
	git -C "$r" diff --name-only -z "$base" "$head" >"$c/names"
	got=$(wc -l <"$c/names")
	[ "$got" -eq 1 ] || fail_case 'the head commit holds no newline path'
	audit "$base"
	want_status 2
	no_text "$c/all" 'pass audit'
}

want_only() {
	p=$1
	s=$(short "$2")
	as=$3
	shift 3
	d=$(count_lines "$p" declared)
	u=$(count_lines "$p" undeclared)
	[ "$((d + u))" -eq "$#" ] || fail_case "$p: $((d + u)) finding lines, want $#"
	for item in "$@"; do
		case $item in
		*:*) want_n 1 "${item%:*}" "$p" "${item#*:}" "$as" "~$s" ;;
		*) want_n 1 "$item" "$p" "$as" "~$s" ;;
		esac
	done
}

becomes_active() {
	kind=$1
	path=$2
	line=$3
	fresh
	"$4"
	commit 'Add inactive lines' 'Why: inactive suppression'
	audit "$base"
	want_pass
	want_only "$path" "$head" undeclared
	activate "$5"
}

activate() {
	"$1"
	commit 'Activate' 'Why: active suppression'
	audit "$base"
	want_fail 1
	want_only "$path" "$head" undeclared "$kind:$line"
	git -C "$r" reset -q --soft HEAD~1
	commit 'Activate' "Audit: $kind $path — fixture suppression" 'Why: active suppression'
	audit "$base"
	want_pass
	want_only "$path" "$head" declared "$kind:$line"
}

commented_row() {
	put src/u.rs '/* EXTERNAL: https://example.com/x' '#![allow(clippy::unwrap_used, reason = "x")]' '*/'
}

uncommented_row() {
	put src/u.rs '#![allow(clippy::unwrap_used, reason = "x")]'
}

commented_lower() {
	put src/v.rs 'fn a() {}' 'fn gone_a() {}' 'fn gone_b() {}' 'fn b() {}' 'fn c() {}' '/* EXTERNAL: https://example.com/x' '#[allow(dead_code)]' '*/' 'fn d() {}'
}

uncommented_lower() {
	put src/v.rs 'fn a() {}' 'fn b() {}' 'fn add_a() {}' 'fn add_b() {}' 'fn add_c() {}' 'fn add_d() {}' 'fn c() {}' '#[allow(dead_code)]' 'fn d() {}'
}

uncommenting_a_rust_suppression_is_reported() {
	becomes_active allow src/u.rs 1 commented_row uncommented_row
	becomes_active allow src/v.rs 8 commented_lower uncommented_lower
}

quoted_row() {
	put lib/u.sh ": <<'X'" '# shellcheck disable=SC2086' X
}

unquoted_row() {
	put lib/u.sh '# shellcheck disable=SC2086'
}

quoted_lower() {
	put lib/v.sh 'echo a' 'echo gone_a' 'echo gone_b' 'echo b' 'echo c' ": <<'X'" '# shellcheck disable=SC2086' X 'echo d'
}

unquoted_lower() {
	put lib/v.sh 'echo a' 'echo b' 'echo add_a' 'echo add_b' 'echo add_c' 'echo add_d' 'echo c' '# shellcheck disable=SC2086' 'echo d'
}

unquoted_directive() {
	kind=shellcheck-directive
	path=$1
	line=$3
	fresh
	"$4"
	commit 'Add a quoted directive' "Audit: shellcheck-directive $path — quoted text" 'Why: the directive is not active yet'
	audit "$base"
	want_pass
	want_only "$path" "$head" declared "shellcheck-directive:$2"
	base=$head
	activate "$5"
}

unquoting_a_shellcheck_directive_is_reported() {
	unquoted_directive lib/u.sh 2 1 quoted_row unquoted_row
	unquoted_directive lib/v.sh 7 8 quoted_lower unquoted_lower
}

closing_a_string_that_held_an_allow_is_reported() {
	fresh
	put src/plain.rs 'pub const S: &str = "' x '#[allow(dead_code)]' 'fn inner() {}' '";'
	put src/raw.rs 'pub const S: &str = r#"' x '#[allow(dead_code)]' 'fn inner() {}' '"#;'
	commit 'Add strings' 'Why: attribute inside a literal'
	audit "$base"
	want_pass
	want_only src/plain.rs "$head" undeclared
	want_only src/raw.rs "$head" undeclared
	put src/plain.rs 'pub const S: &str = "' 'x";' '#[allow(dead_code)]' 'fn inner() {}'
	put src/raw.rs 'pub const S: &str = r#"' 'x"#;' '#[allow(dead_code)]' 'fn inner() {}'
	commit 'Close strings early' 'Why: attribute becomes code'
	audit "$base"
	want_fail 2
	want_only src/plain.rs "$head" undeclared allow:3
	want_only src/raw.rs "$head" undeclared allow:3
}

deleting_an_identical_suppression_does_not_hide_a_new_one() {
	fresh
	put src/above.rs '#[allow(dead_code)]' 'fn a() {}' 'fn b() {}' 'fn c() {}' 'fn d() {}' 'fn e() {}' '/* EXTERNAL: https://example.com/x' '#[allow(dead_code)]' '*/' 'fn f() {}'
	put src/below.rs 'fn a() {}' '/* EXTERNAL: https://example.com/x' '#[allow(dead_code)]' '*/' 'fn b() {}' 'fn c() {}' 'fn d() {}' 'fn e() {}' 'fn f() {}' '#[allow(dead_code)]' 'fn g() {}'
	seed
	put src/above.rs 'fn a() {}' 'fn b() {}' 'fn c() {}' 'fn d() {}' 'fn e() {}' '#[allow(dead_code)]' 'fn f() {}'
	put src/below.rs 'fn a() {}' '#[allow(dead_code)]' 'fn b() {}' 'fn c() {}' 'fn d() {}' 'fn e() {}' 'fn f() {}' 'fn g() {}'
	commit 'Move the suppressions' 'Why: identical suppression lines'
	audit "$base"
	want_fail 2
	want_only src/above.rs "$head" undeclared allow:6
	want_only src/below.rs "$head" undeclared allow:2
}

marked_rust() {
	put src/marks.rs "$@"
}

edit_marked_rust() {
	case $1 in
	body) marked_rust '#[allow(dead_code)]' 'fn a() {' 'one();' 'two();' '}' '#[expect(unused)]' '#[rustfmt::skip]' '#[mutants::skip]' '#[cfg(not(clippy))]' 'fn b() {}' '// note' 'fn c() {}' ;;
	above) marked_rust '' '#[allow(dead_code)]' 'fn a() {' 'one();' '}' '#[expect(unused)]' '#[rustfmt::skip]' '#[mutants::skip]' '#[cfg(not(clippy))]' 'fn b() {}' '// note' 'fn c() {}' ;;
	end) marked_rust '#[allow(dead_code)]' 'fn a() {' 'one();' '}' '#[expect(unused)]' '#[rustfmt::skip]' '#[mutants::skip]' '#[cfg(not(clippy))]' 'fn b() {}' '// note' 'fn c() {}' 'fn d() {}' ;;
	deleted) marked_rust '#[allow(dead_code)]' 'fn a() {' '}' '#[expect(unused)]' '#[rustfmt::skip]' '#[mutants::skip]' '#[cfg(not(clippy))]' 'fn b() {}' '// note' 'fn c() {}' ;;
	mode)
		chmod +x "$r/src/marks.rs"
		git -C "$r" update-index --chmod=+x src/marks.rs
		;;
	esac
}

any_edit_of_a_rust_file_reports_each_of_its_suppressions() {
	for edit in body above end deleted mode; do
		fresh
		marked_rust '#[allow(dead_code)]' 'fn a() {' 'one();' '}' '#[expect(unused)]' '#[rustfmt::skip]' '#[mutants::skip]' '#[cfg(not(clippy))]' 'fn b() {}' '// note' 'fn c() {}'
		seed
		edit_marked_rust "$edit"
		reports_after 6
		case $edit in
		body) set -- allow:1 expect:6 rustfmt-skip:7 mutants-skip:8 cfg-clippy:9 comment:11 ;;
		above) set -- allow:2 expect:6 rustfmt-skip:7 mutants-skip:8 cfg-clippy:9 comment:11 ;;
		deleted) set -- allow:1 expect:4 rustfmt-skip:5 mutants-skip:6 cfg-clippy:7 comment:9 ;;
		*) set -- allow:1 expect:5 rustfmt-skip:6 mutants-skip:7 cfg-clippy:8 comment:10 ;;
		esac
		want_only src/marks.rs "$head" undeclared "$@"
	done
}

two_suppressions_need_two_declarations_after_an_edit_elsewhere() {
	fresh
	put src/two.rs '#[allow(x)]' 'fn a() {}' '#[allow(x)]' 'fn b() {}'
	seed
	put src/two.rs '#[allow(x)]' 'fn a() {}' '#[allow(x)]' 'fn b() {}' ''
	commit 'Add a blank line' 'Audit: allow src/two.rs — first' 'Why: one declaration'
	audit "$base"
	want_fail 1
	want_n 1 allow src/two.rs 1
	want_n 1 allow src/two.rs 3
	want_n 1 allow src/two.rs declared
	want_n 1 allow src/two.rs undeclared
	git -C "$r" reset -q --soft HEAD~1
	commit 'Add a blank line' 'Audit: allow src/two.rs — first' 'Audit: allow src/two.rs — second' 'Why: two declarations'
	audit "$base"
	want_pass
	want_only src/two.rs "$head" declared allow:1 allow:3
}

older_marks() {
	put lib/o.sh 'set -eu' '# one' true '# two' '# shellcheck disable=SC2086' true '# shellcheck disable=SC2034' "echo $1"
	put justfile 'x := "1"' '# one' 'y := "1"' '# two' "z := \"$1\""
	put cfg/o.toml 'x = 1' '# one' 'y = 1' '# two' "z = $1"
	put ci/o.yml 'x: 1' '# one' 'y: 1' '# two' "z: $1"
}

older_marks_of_a_hash_file_give_one_finding_per_kind() {
	fresh
	older_marks 1
	seed
	older_marks 2
	reports_after 6
	want_only lib/o.sh "$head" undeclared comment:2 shellcheck-directive:5 shellcheck-directive:7
	for path in justfile cfg/o.toml ci/o.yml; do
		want_only "$path" "$head" undeclared comment:2
	done
	git -C "$r" reset -q --soft HEAD~1
	commit 'Change other lines' 'Audit: comment lib/o.sh — older' 'Audit: comment justfile — older' 'Audit: comment cfg/o.toml — older' 'Audit: comment ci/o.yml — older' 'Audit: shellcheck-directive lib/o.sh — older' 'Why: one directive is not declared'
	audit "$base"
	want_fail 1
	want_n 1 lib/o.sh shellcheck-directive declared
	want_n 1 lib/o.sh shellcheck-directive undeclared
	want_n 1 lib/o.sh comment declared
	git -C "$r" reset -q --soft HEAD~1
	commit 'Change other lines' 'Audit: comment lib/o.sh — older' 'Audit: comment justfile — older' 'Audit: comment cfg/o.toml — older' 'Audit: comment ci/o.yml — older' 'Audit: shellcheck-directive lib/o.sh — older' 'Audit: shellcheck-directive lib/o.sh — older' 'Why: all declared'
	audit "$base"
	want_pass
}

unchanged_file_is_not_reported_again() {
	fresh
	put src/kept.rs '#[allow(x)]' 'fn a() {}'
	put lib/kept.sh true '# one'
	seed
	put src/other.rs 'fn b() {}'
	commit 'Add another file' 'Why: the marked files stay as they are'
	audit "$base"
	want_pass
	want_only src/kept.rs "$head" undeclared
	want_only lib/kept.sh "$head" undeclared
}

added_mark_is_reported_beside_older_ones() {
	fresh
	put lib/o.sh true '# one' true '# two'
	seed
	put lib/o.sh true '# one' true '# two' '# new'
	commit 'Add a comment' 'Audit: comment lib/o.sh — older' 'Why: the new line is not declared'
	audit "$base"
	want_fail 1
	want_n 1 comment lib/o.sh 2
	want_n 1 comment lib/o.sh 5
	want_n 1 comment lib/o.sh declared
	want_n 1 comment lib/o.sh undeclared
	git -C "$r" reset -q --soft HEAD~1
	commit 'Add a comment' 'Audit: comment lib/o.sh — older' 'Audit: comment lib/o.sh — new' 'Why: both declared'
	audit "$base"
	want_pass
	want_only lib/o.sh "$head" declared comment:2 comment:5
}

reports_after() {
	commit 'Change other lines' 'Why: lines change'
	audit "$base"
	want_fail "$1"
}

uncommenting_a_lint_in_an_active_allow_is_reported() {
	fresh
	put src/row.rs '#![allow(' '    dead_code,' '/* EXTERNAL: https://example.com/x' '    clippy::unwrap_used,' '*/' ')]'
	put src/outer.rs '#[expect(' '    dead_code,' '    /* EXTERNAL: https://example.com/x' '    unused_mut,' '    */' ')]' 'fn f() {}'
	seed
	put src/row.rs '#![allow(' '    dead_code,' '    clippy::unwrap_used,' ')]'
	put src/outer.rs '#[expect(' '    dead_code,' '    unused_mut,' ')]' 'fn f() {}'
	reports_after 2
	want_only src/row.rs "$head" undeclared allow:1
	want_only src/outer.rs "$head" undeclared expect:1
}

changing_the_attribute_around_a_suppression_is_reported() {
	fresh
	put src/row.rs '#[cfg_attr(' '    any(),' '    allow(dead_code)' ')]' 'fn f() {}'
	put src/narrow.rs '#[cfg_attr(' '    all(),' '    allow(dead_code)' ')]' 'fn f() {}'
	put src/both.rs '#[cfg_attr(' '    all(),' '    allow(unused),' '    expect(dead_code),' '    doc = "x"' ')]' 'fn f() {}'
	put src/outer.rs '#[cfg_attr(' '    all(),' '    cfg_attr(all(), allow(dead_code))' ')]' 'fn f() {}'
	seed
	put src/row.rs '#[cfg_attr(' '    all(),' '    allow(dead_code)' ')]' 'fn f() {}'
	put src/narrow.rs '#[cfg_attr(' '    any(),' '    allow(dead_code)' ')]' 'fn f() {}'
	put src/both.rs '#[cfg_attr(' '    all(),' '    allow(unused),' '    expect(dead_code),' '    doc = "y"' ')]' 'fn f() {}'
	put src/outer.rs '#[cfg_attr(' '    any(),' '    cfg_attr(all(), allow(dead_code))' ')]' 'fn f() {}'
	reports_after 5
	want_only src/row.rs "$head" undeclared allow:3
	want_only src/narrow.rs "$head" undeclared allow:3
	want_only src/both.rs "$head" undeclared allow:3 expect:4
	want_only src/outer.rs "$head" undeclared allow:3
}

deleting_a_lint_line_from_an_allow_is_reported() {
	fresh
	put src/inner.rs '#![allow(' '    dead_code,' '    unused_variables,' ')]'
	put src/outer.rs '#[expect(' '    dead_code,' '    unused_mut' ')]' 'fn f() {}'
	seed
	put src/inner.rs '#![allow(' '    dead_code,' ')]'
	put src/outer.rs '#[expect(' '    dead_code,' ')]' 'fn f() {}'
	reports_after 2
	want_only src/inner.rs "$head" undeclared allow:1
	want_only src/outer.rs "$head" undeclared expect:1
}

swapping_two_suppressions_on_one_line_is_reported() {
	fresh
	string='#[allow(dead_code)] fn a() {} // EXTERNAL: https://example.com/x "; #[allow(dead_code)] fn b() {}'
	block='#[allow(dead_code)] fn a() {} // EXTERNAL: https://example.com/x */ #[allow(dead_code)] fn b() {}'
	put src/string.rs 'fn k() {}' "$string"
	put src/block.rs 'fn k() {}' "$block"
	put src/back.rs 'pub const S: &str = "' "$string"
	seed
	put src/string.rs 'pub const S: &str = "' "$string"
	put src/block.rs '/* EXTERNAL: https://example.com/x' "$block"
	put src/back.rs 'fn k() {}' "$string"
	reports_after 3
	for path in src/string.rs src/block.rs src/back.rs; do
		want_only "$path" "$head" undeclared allow:2
	done
}

adding_a_name_to_a_rustfmt_skip_list_is_reported() {
	fresh
	put src/list.rs '#[rustfmt::skip::macros(' '    vec,' ')]' 'fn f() {}'
	put src/wrapped.rs '#[cfg_attr(' '    all(),' '    rustfmt::skip::macros(' '        vec,' '    )' ')]' 'fn f() {}'
	seed
	put src/list.rs '#[rustfmt::skip::macros(' '    vec,' '    format,' ')]' 'fn f() {}'
	put src/wrapped.rs '#[cfg_attr(' '    all(),' '    rustfmt::skip::macros(' '        vec,' '        format,' '    )' ')]' 'fn f() {}'
	reports_after 2
	want_only src/list.rs "$head" undeclared rustfmt-skip:1
	want_only src/wrapped.rs "$head" undeclared rustfmt-skip:3
}

finding_of_another_kind_on_the_paired_line_hides_nothing() {
	fresh
	noted='fn a() {} // note */ #[allow(dead_code)] fn b() {}'
	expected='#[expect(dead_code)] fn a() {} // EXTERNAL: https://example.com/x */ #[allow(dead_code)] fn b() {}'
	put src/comment.rs 'fn k() {}' "$noted"
	put src/kind.rs 'fn k() {}' "$expected"
	put src/clippy.rs '#[cfg_attr(test, allow(clippy' '::x' '))]' 'fn f() {}'
	seed
	put src/comment.rs '/* EXTERNAL: https://example.com/x' "$noted"
	put src/kind.rs '/* EXTERNAL: https://example.com/x' "$expected"
	put src/clippy.rs '#[cfg_attr(test, allow(clippy' '))]' 'fn f() {}'
	reports_after 4
	want_only src/comment.rs "$head" undeclared allow:2
	want_only src/kind.rs "$head" undeclared allow:2
	want_only src/clippy.rs "$head" undeclared allow:1 cfg-clippy:1
}

hook_interpreter_line_that_moved_down_is_reported() {
	fresh
	put .githooks/pre-commit '#!/bin/sh' true
	put .githooks/post-merge '#!/bin/sh' true
	seed
	put .githooks/pre-commit 'set -eu' '#!/bin/sh' true
	put .githooks/post-merge '' '#!/bin/sh' true
	reports_after 4
	want_only .githooks/pre-commit "$head" undeclared comment:2 shadow-config
	want_only .githooks/post-merge "$head" undeclared comment:2 shadow-config
}

native() {
	if command -v cygpath >/dev/null 2>&1; then
		cygpath -m "$1"
	else
		printf '%s\n' "$1"
	fi
}

finding_lines() {
	awk '/declared|findings in test files|runnable test count dropped/' "$c/all" >"$c/unsorted"
	sort "$c/unsorted" >"$1"
}

keep_baseline() {
	base_status=$status
	finding_lines "$c/baseline"
}

same_as_baseline() {
	[ "$status" -eq "$base_status" ] || fail_case "$1: exit $status, want $base_status"
	finding_lines "$c/now"
	cmp -s "$c/baseline" "$c/now" || fail_case "$1: the finding lines differ"
}

in_repo_config() {
	git -C "$r" config "$1" "$2"
	audit "$base"
	git -C "$r" config --unset "$1"
	same_as_baseline "repository $1=$2"
}

new_home() {
	rm -rf "${c:?}/home"
	mkdir -p "$c/home/.config/git"
}

audit_as_user() {
	old_home=${HOME:-}
	HOME="$c/home"
	export HOME
	unset GIT_CONFIG_GLOBAL XDG_CONFIG_HOME
	audit "$base"
	HOME=$old_home
	GIT_CONFIG_GLOBAL="$tmp/gitconfig"
	export GIT_CONFIG_GLOBAL
}

in_user_config() {
	new_home
	git config -f "$c/home/.gitconfig" "$1" "$2"
	audit_as_user
	same_as_baseline "user $1=$2"
}

in_both_configs() {
	in_repo_config "$1" "$2"
	in_user_config "$1" "$2"
}

with_env() {
	for v in "$@"; do
		export "${v?}"
	done
	audit "$base"
	for v in "$@"; do
		unset "${v%%=*}"
	done
	same_as_baseline "$*"
}

ignore_submodule() {
	put .gitmodules '[submodule "sub"]' '	path = scripts/sub' '	url = ./sub' '	ignore = all'
}

hunks_and_a_submodule() {
	fresh
	"$@"
	put lib/hunk.sh '# top' true 'echo a' '# keep' 'echo b'
	put lib/algo.sh '# top' '# move' true true true
	git -C "$r" update-index --add --cacheinfo "160000,$base,scripts/sub"
	mkdir "$r/scripts/sub"
	seed
	put lib/hunk.sh '# top' true 'echo first' '# keep' '# added' 'echo b'
	put lib/algo.sh '# top' true true true '# move'
	git -C "$r" update-index --cacheinfo "160000,$base,scripts/sub"
	commit 'Change hunks' 'Why: two hunks and a submodule'
}

want_hunk_findings() {
	want_fail 5
	want_only scripts/sub "$head" undeclared protected-path
	want_only lib/hunk.sh "$head" undeclared comment:1 comment:5
	want_only lib/algo.sh "$head" undeclared comment:1 comment:5
}

git_settings_do_not_change_the_findings() {
	hunks_and_a_submodule :
	audit "$base"
	want_hunk_findings
	keep_baseline
	for setting in diff.interHunkContext=1 diff.algorithm=patience diff.ignoreSubmodules=all; do
		key=${setting%=*}
		value=${setting#*=}
		in_both_configs "$key" "$value"
		with_env GIT_CONFIG_COUNT=1 "GIT_CONFIG_KEY_0=$key" "GIT_CONFIG_VALUE_0=$value"
	done
	with_env GIT_DIFF_OPTS=-u3
	ignore_submodule
	audit "$base"
	same_as_baseline 'ignore = all in an untracked .gitmodules'
	hunks_and_a_submodule ignore_submodule
	audit "$base"
	want_hunk_findings
}

git_settings_do_not_change_the_commits_read() {
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	commit 'Add a' 'Why: first finding'
	first=$head
	rm "$r/src/a.rs"
	put src/b.rs '#[allow(dead_code)]' 'fn b() {}'
	commit 'Replace a with b' 'Why: second finding'
	audit "$base"
	want_fail 2
	want_only src/a.rs "$first" undeclared allow:1
	want_only src/b.rs "$head" undeclared allow:1
	keep_baseline

	git init -q "$c/decoy"
	git -C "$c/decoy" fetch -q "$r" HEAD
	git -C "$c/decoy" update-ref HEAD "$base"
	decoy=$(native "$c/decoy/.git")
	with_env "GIT_DIR=$decoy"

	git -C "$r" replace --graft "$head" "$base"
	audit "$base"
	same_as_baseline 'a replaced commit'
	git -C "$r" replace -d "$head"

	old=$(git -C "$r" rev-parse "$head:src/b.rs")
	printf 'fn b() {}\n' >"$c/clean"
	new=$(git -C "$r" hash-object -w --no-filters "$c/clean")
	git -C "$r" replace "$old" "$new"
	audit "$base"
	same_as_baseline 'a replaced file'
	git -C "$r" replace -d "$old"

	mkdir -p "$r/.git/info"
	printf '%s %s\n' "$head" "$base" >"$r/.git/info/grafts"
	audit "$base"
	same_as_baseline '.git/info/grafts'
	rm "$r/.git/info/grafts"

	printf '%s %s\n' "$head" "$base" >"$c/grafts"
	grafts=$(native "$c/grafts")
	with_env "GIT_GRAFT_FILE=$grafts"

	printf '%s\n' "$head" >"$c/shallow"
	shallow=$(native "$c/shallow")
	with_env "GIT_SHALLOW_FILE=$shallow"
}

git_settings_do_not_change_the_message_read() {
	cat >"$c/gpg" <<'EOT'
#!/bin/sh
for a in "$@"; do
	case $a in
	--verify)
		printf 'Audit: allow src/b.rs \342\200\224 printed by gpg\n' >&2
		printf '[GNUPG:] GOODSIG 0 fake\n'
		exit 0
		;;
	esac
done
cat >/dev/null
printf '[GNUPG:] SIG_CREATED fake\n' >&2
printf '%s\n' '-----BEGIN PGP SIGNATURE-----' '' fake '-----END PGP SIGNATURE-----'
EOT
	chmod +x "$c/gpg"
	gpg=$(native "$c/gpg")
	fresh
	git -C "$r" config gpg.program "$gpg"
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	commit 'Add a' 'Audit: allow src/a.rs — fixture item' 'Why: declared finding'
	first=$head
	put src/b.rs '#[allow(dead_code)]' 'fn b() {}'
	printf '%s\n' 'Add b' '' 'Why: undeclared finding' >"$c/msg"
	git -C "$r" add -A
	git -C "$r" commit -q -S --no-verify -F "$c/msg"
	head=$(git -C "$r" rev-parse HEAD)
	git -C "$r" -c log.showSignature=true log -1 --format=%B >"$c/shown" 2>&1
	has_text "$c/shown" 'printed by gpg'
	audit "$base"
	want_fail 1
	want_only src/a.rs "$first" declared allow:1
	want_only src/b.rs "$head" undeclared allow:1
	keep_baseline
	in_both_configs log.showSignature true
	in_both_configs i18n.logOutputEncoding CP1252
}

probe_lister() {
	mkdir "$c/probe-bin"
	cp "$tmp/bin/cargo" "$c/probe-bin/lister"
	cat >"$c/probe-bin/cargo" <<'EOT'
#!/bin/sh
set -eu
if [ -f listing/probe ]; then
	printf 'probe\n' | cmp -s - listing/probe || printf 'h::smoke a no match\n' >listing/tests.txt
fi
exec "${0%/*}/lister" "$@"
EOT
	chmod +x "$c/probe-bin/cargo" "$c/probe-bin/lister"
}

checkout_hook() {
	mkdir -p "$1"
	cat >"$1/post-checkout" <<'EOT'
#!/bin/sh
[ ! -f listing/probe ] || printf 'hooked\n' >listing/probe
EOT
	chmod +x "$1/post-checkout"
}

git_settings_do_not_change_the_scratch_clone() {
	probe_lister
	audit() {
		run_audit "$c/probe-bin:$PATH" "$@"
	}
	checkout_hook "$c/hooks"
	checkout_hook "$c/template/hooks"
	printf 'listing/probe text eol=crlf\n' >"$c/attributes"
	hooks=$(native "$c/hooks")
	template=$(native "$c/template")
	attributes=$(native "$c/attributes")
	fresh
	put listing/tests.txt 'h::smoke a no match' 'h::smoke b no match'
	seed
	put listing/probe probe
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	commit 'Add a probe' 'Why: clone bytes'
	audit "$base"
	want_fail 1
	want_only src/a.rs "$head" undeclared allow:1
	keep_baseline
	in_both_configs core.autocrlf true
	in_both_configs core.hooksPath "$hooks"
	in_both_configs init.templateDir "$template"
	in_both_configs core.attributesFile "$attributes"
	with_env "GIT_TEMPLATE_DIR=$template"
	new_home
	cp "$c/attributes" "$c/home/.config/git/attributes"
	audit_as_user
	same_as_baseline "the user's default attributes file"
}

message_that_is_not_utf8_is_still_read() {
	fresh
	put src/a.rs '#[allow(dead_code)]' 'fn a() {}'
	put src/b.rs '#[allow(dead_code)]' 'fn b() {}'
	{
		printf 'Add a and b\n\n'
		printf 'Audit: allow src/a.rs \342\200\224 caf\351 fixture\n'
		printf 'Audit: allow src/b\351.rs \342\200\224 damaged path\n'
		printf 'Why: a Latin-1 message\n'
	} >"$c/msg"
	git -C "$r" add -A
	git -C "$r" -c i18n.commitEncoding=ISO-8859-1 commit -q --no-verify -F "$c/msg"
	head=$(git -C "$r" rev-parse HEAD)
	git -C "$r" cat-file commit HEAD >"$c/raw"
	has_text "$c/raw" 'encoding ISO-8859-1'
	printf '\351\n' >"$c/byte"
	grep -Fq -f "$c/byte" "$c/raw" || fail_case 'the commit lacks the raw byte 0xE9'
	audit "$base"
	want_fail 1
	want_only src/a.rs "$head" declared allow:1
	want_only src/b.rs "$head" undeclared allow:1
	grep -Fxq 'audit: 1 declared, 1 undeclared' "$c/all" || fail_case "no 'audit: 1 declared, 1 undeclared' line"
}

changing_the_outer_attribute_around_an_inner_one_is_reported() {
	fresh
	put src/outer.rs '#[doc = concat!(' '    "a",' '    stringify!(#[allow(x)])' ')]' 'fn f() {}'
	seed
	put src/outer.rs '#[doc = concat!(' '    "b",' '    stringify!(#[allow(x)])' ')]' 'fn f() {}'
	reports_after 1
	want_only src/outer.rs "$head" undeclared allow:3
}

changing_a_token_after_a_nested_bracket_pair_is_reported() {
	fresh
	put src/nested.rs '#[cfg_attr(' '    any(),' '    foo([1]),' '    allow(x),' '    doc = "a"' ')]' 'fn f() {}'
	seed
	put src/nested.rs '#[cfg_attr(' '    any(),' '    foo([1]),' '    allow(x),' '    doc = "b"' ')]' 'fn f() {}'
	reports_after 1
	want_only src/nested.rs "$head" undeclared allow:4
}

invisible_mark_inside_a_suppression_hides_nothing() {
	fresh
	for direction in left right; do
		case $direction in
		left) mark=$(printf '\342\200\216') ;;
		right) mark=$(printf '\342\200\217') ;;
		esac
		put "src/$direction.rs" "#[allow${mark}(dead_code)]" 'fn a() {}' "#[expect${mark}(dead_code)]" 'fn b() {}' "#[rustfmt::${mark}skip]" 'fn c() {}'
	done
	reports_after 6
	for direction in left right; do
		want_only "src/$direction.rs" "$head" undeclared allow:1 expect:3 rustfmt-skip:5
	done
}

shellcheck_directive_beside_a_byte_order_mark_is_reported() {
	fresh
	mark=$(printf '\357\273\277')
	put lib/before.sh "$mark# shellcheck disable=all" 'true'
	put lib/after.sh 'true' "#${mark}shellcheck disable=all" 'true'
	reports_after 2
	want_only lib/before.sh "$head" undeclared shellcheck-directive:1
	want_only lib/after.sh "$head" undeclared shellcheck-directive:2
}

comment_after_quoted_text_over_several_lines_is_reported() {
	fresh
	put lib/quoted.sh 'x="one' 'two" # shellcheck disable=SC2034' "y='one" "two' # ordinary comment"
	reports_after 2
	want_only lib/quoted.sh "$head" undeclared shellcheck-directive:2 comment:4
}

comment_inside_quoted_text_over_several_lines_is_reported() {
	fresh
	put lib/quoted.sh 'x="one' '# shellcheck disable=SC2034' 'two"' "y='one" '# ordinary text' "two'"
	reports_after 2
	want_only lib/quoted.sh "$head" undeclared shellcheck-directive:2 comment:5
}

single_line_shell_quotes_leave_only_the_real_comments() {
	fresh
	put lib/quoted.sh 'x="# shellcheck disable=SC2034" # ordinary comment' "y='# ordinary text' # shellcheck disable=SC2034"
	reports_after 2
	want_only lib/quoted.sh "$head" undeclared comment:1 shellcheck-directive:2
}

lifetime_or_interpreter_line_before_a_quote_hides_nothing() {
	fresh
	put src/lifetime.rs 'm!('\''r"\"");' '#[allow(x)]' 'fn f() {}'
	put src/interpreter.rs '#!/usr/bin/env runner #[expect(y)] "' '#[allow(x)]' 'fn f() {}'
	commit 'Add Rust files' 'Why: the suppressions follow a literal or interpreter line'
	audit "$base"
	want_fail 3
	want_only src/lifetime.rs "$head" undeclared allow:2
	want_only src/interpreter.rs "$head" undeclared comment:1 allow:2
}

literal_suffix_or_raw_identifier_before_a_quote_hides_nothing() {
	fresh
	put src/suffix.rs 'm!("a"r"\"");' '#[allow(x)]' 'fn f() {}'
	put src/identifier.rs 'm!(r#r"\"");' '#[allow(x)]' 'fn f() {}'
	reports_after 2
	want_only src/suffix.rs "$head" undeclared allow:2
	want_only src/identifier.rs "$head" undeclared allow:2
}

item_inserted_under_an_unchanged_allow_is_reported() {
	fresh
	put src/allow.rs '#[allow(dead_code)]' '#[doc = "example"]' 'fn existing() {}'
	put src/expect.rs '#[expect(dead_code)]' 'fn existing() {}'
	put src/statement.rs 'fn f() {' '    #[rustfmt::skip]' '    let old = 0;' '}'
	put src/field.rs 'struct S {' '    #[mutants::skip]' '    old: u8,' '}'
	put src/arm.rs 'fn f(n: u8) {' '    match n {' '        #[cfg(not(clippy))]' '        0 => (),' '        _ => (),' '    }' '}'
	put src/impl.rs '#[allow(dead_code)]' 'impl X {' '    fn old() {}' '}'
	seed
	put src/allow.rs '#[allow(dead_code)]' '#[doc = "example"]' 'fn added() {}' 'fn existing() {}'
	put src/expect.rs '#[expect(dead_code)]' 'fn added() {}' 'fn existing() {}'
	put src/statement.rs 'fn f() {' '    #[rustfmt::skip]' '    let new = 0;' '    let old = 0;' '}'
	put src/field.rs 'struct S {' '    #[mutants::skip]' '    new: u8,' '    old: u8,' '}'
	put src/arm.rs 'fn f(n: u8) {' '    match n {' '        #[cfg(not(clippy))]' '        1 => (),' '        0 => (),' '        _ => (),' '    }' '}'
	put src/impl.rs '#[allow(dead_code)]' 'impl X {' '    fn added() {}' '}' 'impl X {' '    fn old() {}' '}'
	reports_after 6
	want_only src/allow.rs "$head" undeclared allow:1
	want_only src/expect.rs "$head" undeclared expect:1
	want_only src/statement.rs "$head" undeclared rustfmt-skip:2
	want_only src/field.rs "$head" undeclared mutants-skip:2
	want_only src/arm.rs "$head" undeclared cfg-clippy:3
	want_only src/impl.rs "$head" undeclared allow:1
}

item_enabled_by_a_deleted_line_above_an_unchanged_allow_is_reported() {
	fresh
	put src/allow.rs '#[cfg(any())]' '#[allow(dead_code)]' 'fn existing() {}'
	put src/expect.rs '#[expect(dead_code)]' '#[cfg(any())]' 'fn existing() {}'
	put src/module.rs '#[cfg_attr(all(), cfg(any()))]' 'mod m {' '    #[allow(dead_code)]' '    fn f() {}' '}'
	put src/nested.rs 'mod outer {' '    mod inner {' '        #![cfg(any())]' '        #[allow(dead_code)]' '        fn f() {}' '    }' '}'
	put src/file.rs '#![cfg(any())]' '#![allow(dead_code)]' 'fn f() {}'
	seed
	put src/allow.rs '#[allow(dead_code)]' 'fn existing() {}'
	put src/expect.rs '#[expect(dead_code)]' 'fn existing() {}'
	put src/module.rs 'mod m {' '    #[allow(dead_code)]' '    fn f() {}' '}'
	put src/nested.rs 'mod outer {' '    mod inner {' '        #![cfg(all())]' '        #[allow(dead_code)]' '        fn f() {}' '    }' '}'
	put src/file.rs '#![allow(dead_code)]' 'fn f() {}'
	reports_after 5
	want_only src/allow.rs "$head" undeclared allow:1
	want_only src/expect.rs "$head" undeclared expect:1
	want_only src/module.rs "$head" undeclared allow:2
	want_only src/nested.rs "$head" undeclared allow:4
	want_only src/file.rs "$head" undeclared allow:1
}

test_or_bench_conditions_are_part_of_the_suppression() {
	fresh
	for condition in test tokio::test bench; do
		case $condition in
		test) path=src/test_mode.rs ;;
		tokio::test) path=src/async_mode.rs ;;
		bench) path=src/bench_mode.rs ;;
		esac
		put "$path" "#[$condition]" '#[allow(dead_code)]' 'fn item() {}'
	done
	seed
	for path in src/test_mode.rs src/async_mode.rs src/bench_mode.rs; do
		put "$path" '#[allow(dead_code)]' 'fn item() {}'
	done
	reports_after 3
	for path in src/test_mode.rs src/async_mode.rs src/bench_mode.rs; do
		want_only "$path" "$head" undeclared allow:1
	done
}

swapping_two_items_with_equal_heads_reports_the_retargeted_allow() {
	fresh
	put src/item.rs '#[allow(dead_code)]' 'impl X {' '    fn first() {}' '}' 'impl X {' '    fn second() {}' '}'
	seed
	put src/item.rs '#[allow(dead_code)]' 'impl X {' '    fn second() {}' '}' 'impl X {' '    fn first() {}' '}'
	reports_after 1
	want_only src/item.rs "$head" undeclared allow:1
}

body_edit_of_an_item_with_a_duplicate_head_reports_its_allow() {
	fresh
	put src/item.rs '#[allow(dead_code)]' 'impl X {' '    fn first() -> u8 { 1 }' '}' 'impl X {' '    fn second() {}' '}'
	seed
	put src/item.rs '#[allow(dead_code)]' 'impl X {' '    fn first() -> u8 { 2 }' '}' 'impl X {' '    fn second() {}' '}'
	reports_after 1
	want_only src/item.rs "$head" undeclared allow:1
}

unchanged_allow_is_reported_after_each_reviewed_change() {
	fresh
	put src/let.rs 'fn h() {' '#[allow(unused_variables)]' 'let P { a } = one();' '}'
	put src/guard.rs 'fn h(p: P) {' 'match p {' '#[allow(unused)]' 'P { a } if x => (),' '_ => (),' '}' '}'
	put src/arm.rs 'fn h(p: P) {' 'match p {' '#[cfg(any())]' 'P { a: 1 } => {' '#[allow(dead_code)]' 'fn g() {}' '}' '_ => (),' '}' '}'
	put src/else.rs 'fn h() {' '#[cfg(any())]' 'if x {} else {' '#[allow(dead_code)]' 'fn g() {}' '}' '}'
	put src/inner.rs '#[allow(dead_code)]' 'mod m {' '#![cfg(any())]' 'fn f() {}' '}'
	put src/module.rs 'mod a {' '#![allow(dead_code)]' 'fn f() {}' '}'
	put src/where.rs '#[allow(dead_code)]' 'fn g<T>(x: T) -> u8' 'where T: Copy,' '{' 1 '}'
	put src/condition.rs 'fn h() {' '#[cfg(x)]' 'if y == 1 {}' '}' '#[allow(dead_code)]' 'fn g() {}'
	put src/next.rs 'fn h(n: u8) {' 'match n {' '#[allow(unused)]' 'n if n < 3 => (),' '_ => (),' '}' '}'
	seed
	put src/let.rs 'fn h() {' '#[allow(unused_variables)]' 'let P { a } = two();' 'let P { a } = one();' '}'
	put src/guard.rs 'fn h(p: P) {' 'match p {' '#[allow(unused)]' 'P { a } if y => (),' 'P { a } if x => (),' '_ => (),' '}' '}'
	put src/arm.rs 'fn h(p: P) {' 'match p {' 'P { a: 1 } => {' '#[allow(dead_code)]' 'fn g() {}' '}' '_ => (),' '}' '}'
	put src/else.rs 'fn h() {' 'if x {} else {' '#[allow(dead_code)]' 'fn g() {}' '}' '}'
	put src/inner.rs '#[allow(dead_code)]' 'mod m {' 'fn f() {}' '}'
	put src/module.rs 'mod b {' '#![allow(dead_code)]' 'fn g() {}' '}' 'mod a {' 'fn f() {}' '}'
	put src/where.rs '#[allow(dead_code)]' 'fn g<T>(x: T) -> u8' 'where T: Copy,' '{' 2 '}'
	put src/condition.rs 'fn h() {' '#[cfg(z)]' 'if y == 1 {}' '}' '#[allow(dead_code)]' 'fn g() {}'
	put src/next.rs 'fn h(n: u8) {' 'match n {' '#[allow(unused)]' 'n if n < 3 => (),' '_ => f(),' '}' '}'
	reports_after 9
	for item in let:2 guard:3 arm:4 else:3 inner:1 module:2 where:1 condition:5 next:3; do
		want_only "src/${item%:*}.rs" "$head" undeclared "allow:${item#*:}"
	done
}

raw_name_in_a_tool_attribute_is_reported() {
	fresh
	put src/tool.rs '#[rustfmt::r#skip]' '#[mutants::r#skip]' 'fn f() {}'
	reports_after 2
	want_only src/tool.rs "$head" undeclared rustfmt-skip:1 mutants-skip:2
}

file_named_tests_is_shown_like_any_other_file() {
	fresh
	owners '/docs/tests @owner'
	put docs/tests 'before'
	seed
	put docs/tests 'after'
	commit 'Edit a file named tests' 'Why: the path names an ordinary file' 'Audit: protected-path docs/tests — ADR-0001'
	edited=$head
	git -C "$r" rm -q -- docs/tests
	commit 'Delete the file named tests' 'Why: it is no longer needed' 'Audit: protected-path docs/tests — ADR-0001'
	audit "$base"
	edited_short=$(short "$edited")
	head_short=$(short "$head")
	want_n 1 docs/tests protected-path declared "~$edited_short"
	want_n 1 docs/tests protected-path declared "~$head_short"
	want_none test-file-removed
	no_text "$c/all" 'findings in test files'
	no_text "$r/target/audit/tests.log" docs/tests
	want_pass
}

deleted_file_inside_tests_is_still_private() {
	fresh
	put docs/tests/example.txt fixture
	seed
	git -C "$r" rm -q -- docs/tests/example.txt
	commit 'Delete a file under tests' 'Why: it is a test file'
	audit "$base"
	want_fail 1
	has_text "$c/all" '1 findings in test files'
	no_text "$c/all" docs/tests/example.txt
	no_text "$r/target/audit/audit.log" docs/tests/example.txt
	has_text "$r/target/audit/tests.log" docs/tests/example.txt
	has_text "$r/target/audit/tests.log" test-file-removed
}

lint_finding_names_the_line_of_the_changed_lint() {
	fresh
	put Cargo.toml '[package]' 'name = "fixture"' 'version = "0.0.0"' 'description = "Checks unwrap_used"' '[workspace.lints.clippy]' 'unwrap_used = "deny"' '[lints.clippy]' 'extra_unwrap_used = "deny"' 'todo = "deny"'
	seed
	put Cargo.toml '[package]' 'name = "fixture"' 'version = "0.0.0"' 'description = "Checks unwrap_used"' '[workspace.lints.clippy]' 'unwrap_used = "deny"' '[lints.clippy]' 'extra_unwrap_used = "deny"' '' 'unwrap_used = { level = "allow", priority = 0 }' 'expect_used.level = "allow"' '[lints.clippy.panic]' 'level = "allow"'
	commit 'Change a lint level' 'Why: check the finding source line' 'Audit: protected-path Cargo.toml — ADR-0001'
	audit "$base"
	want_fail 4
	head_short=$(short "$head")
	for line in 9 10 11 12; do
		want_n 1 Cargo.toml lint-level "$line" undeclared "~$head_short"
	done
	for line in 4 6 8 13; do
		want_none Cargo.toml lint-level "$line"
	done
}

lint_name_in_description_alone_is_not_a_lint_finding() {
	fresh
	put Cargo.toml '[package]' 'name = "fixture"' 'version = "0.0.0"' 'description = "Checks unwrap_used"' '[lints.clippy]' 'unwrap_used = "deny"'
	seed
	put Cargo.toml '[package]' 'name = "fixture"' 'version = "0.0.0"' 'description = "Mentions unwrap_used"' '[lints.clippy]' 'unwrap_used = "deny"'
	commit 'Edit the description' 'Why: the lint level did not change' 'Audit: protected-path Cargo.toml — ADR-0001'
	audit "$base"
	want_pass
	want_only Cargo.toml "$head" declared protected-path
}

put_utf16() {
	mkdir -p "$r/$1"
	printf '%s\n' "$3" >"$c/text"
	sed 's/./&Z/g' "$c/text" >"$c/little"
	sed 's/./Z&/g' "$c/text" >"$c/big"
	printf '\377\376' >"$r/$1/little.$2"
	printf '\376\377' >"$r/$1/big.$2"
	for order in little big; do
		tr -d '\n' <"$c/$order" >"$c/units"
		tr 'HNZ' '#\n\000' <"$c/units" >>"$r/$1/$order.$2"
	done
}

scanned_file_that_is_not_utf8_does_not_stop_the_audit() {
	fresh
	mkdir -p "$r/lib"
	printf 'x="caf\351"\ntrue # review note\n' >"$r/lib/word.sh"
	commit 'Add a Latin-1 shell file' 'Why: the comment remains visible' 'Audit: comment lib/word.sh — fixture comment'
	audit "$base"
	if [ "$status" -eq 2 ]; then
		diagnostic=$(cat "$c/err")
		fail_case "exit 2: $diagnostic"
	fi
	want_pass
	want_only lib/word.sh "$head" declared comment:2
	fresh
	put_utf16 ci yml 'k: 1 H oneNv: 2NH twoN'
	reports_after 4
	want_only ci/little.yml "$head" undeclared comment:1 comment:3
	want_only ci/big.yml "$head" undeclared comment:1 comment:3
	fresh
	put_utf16 lib sh 'true H oneNtrueNH twoN'
	reports_after 4
	want_only lib/little.sh "$head" undeclared comment:1 comment:3
	want_only lib/big.sh "$head" undeclared comment:1 comment:3
}

scanned_utf8_file_reports_its_comment() {
	fresh
	put lib/word.sh 'x="café"' 'true # review note'
	commit 'Add a UTF-8 shell file' 'Why: the comment remains visible' 'Audit: comment lib/word.sh — fixture comment'
	audit "$base"
	want_pass
	want_only lib/word.sh "$head" declared comment:2
}

unchanged_non_utf8_line_does_not_stop_the_audit() {
	fresh
	mkdir -p "$r/lib"
	printf 'x="caf\351"\n' >"$r/lib/word.sh"
	seed
	printf 'true # review note\n' >>"$r/lib/word.sh"
	commit 'Add a comment after a Latin-1 line' 'Why: the added line must still be scanned'
	audit "$base"
	want_fail 1
	want_only lib/word.sh "$head" undeclared comment:2
}

non_utf8_codeowners_is_rejected() {
	fresh
	printf '/docs/ @caf\351\n' >"$r/.github/CODEOWNERS"
	commit 'Write invalid CODEOWNERS encoding' 'Why: CODEOWNERS must be decoded strictly'
	audit "$base"
	want_status 2
	no_text "$c/all" 'pass audit'
}

invalid_bytes_in_test_source_are_logged_as_replacement_characters() {
	fresh
	mkdir -p "$r/tests"
	printf 'true # caf\351\n' >"$r/tests/word.sh"
	commit 'Add a Latin-1 test source line' 'Why: the Tester log keeps the decoded source'
	audit "$base"
	want_fail 1
	replacement=$(printf 'true # caf\357\277\275')
	has_text "$r/target/audit/tests.log" 'comment tests/word.sh:1'
	has_text "$r/target/audit/tests.log" "$replacement"
}

lose_a_commit() {
	lost=$(git -C "$r" commit-tree -p HEAD -m Lost 'HEAD^{tree}')
	git -C "$r" branch lost-branch "$lost"
	git -C "$r" tag -a -m Lost lost-tag "$lost"
	rest=${lost#??}
	rm -f "${r:?}/.git/objects/${lost%"$rest"}/$rest"
}

git_failure_is_not_named_as_a_wrong_base() {
	fresh
	put docs/file.md text
	commit 'Add documentation' 'Why: use a valid base and a nonempty range'
	audit "$base"
	want_pass
	git -C "$r" tag a-tree 'HEAD^{tree}'
	for wrong in no-such-revision a-tree; do
		audit "$wrong"
		want_status 2
		no_text "$c/all" 'git failed:'
	done
	lose_a_commit
	for missing in "$lost" lost-branch lost-tag; do
		audit "$missing"
		want_status 2
		has_text "$c/err" "git failed: rev-parse $missing"
		no_text "$c/all" 'expected one base revision'
	done
	printf '\n[broken\n' >>"$r/.git/config"
	audit "$base"
	want_status 2
	if ! grep -Fq -e "git failed: rev-parse $base" "$c/err"; then
		diagnostic=$(cat "$c/err")
		fail_case "no failing Git operation: $diagnostic"
	fi
	no_text "$c/all" 'expected one base revision'
}

want_missing() {
	git -C "$r" rev-list --objects --all --missing=print >"$c/objects"
	grep '^?' "$c/objects" >"$c/missing" || fail_case 'no object is missing'
	grep -Fxq "?$1" "$c/missing" || fail_case "the object $1 is not missing"
}

want_git_failure_while_listing() {
	want_exit2_naming "$1" "$2"
	has_text "$c/err" 'git failed: '
	no_text "$c/all" 'pass audit'
	no_text "$c/all" 'FAIL audit'
	no_text "$c/err" 'git failed: -'
}

dropped_test() {
	fresh
	put listing/tests.txt 'harness::smoke kept no match' 'harness::smoke dropped no match'
	seed
	put listing/tests.txt 'harness::smoke kept no match'
	commit 'Drop a test' 'Why: the removal is not declared'
	audit "$base"
	want_fail 1
	no_text "$c/all" 'git failed:'
}

missing_file_object_is_a_git_failure() {
	dropped_test
	for revision in "$base" "$head"; do
		lost=$(git -C "$r" rev-parse "$revision:listing/tests.txt")
		rest=${lost#??}
		object="$r/.git/objects/${lost%"$rest"}/$rest"
		mv "$object" "$c/object"
		want_missing "$lost"
		count=$(grep -c '^?' "$c/missing")
		[ "$count" -eq 1 ] || fail_case "$count objects are missing, want 1"
		audit "$base"
		want_git_failure_while_listing 'a missing file' "$revision"
		mv "$c/object" "$object"
	done
	audit "$base"
	want_fail 1
}

partial_clone_without_the_files_of_a_revision_is_a_git_failure() {
	dropped_test
	git -C "$r" config uploadpack.allowFilter true
	git clone -q --no-local --filter=blob:none "$r" "$c/partial"
	lost=$(git -C "$r" rev-parse "$base:listing/tests.txt")
	r="$c/partial"
	want_missing "$lost"
	audit "$base"
	want_git_failure_while_listing 'a partial clone' "$base"
}

passed=0
failed=0
skipped=0

for name in \
	invisible_mark_inside_a_suppression_hides_nothing \
	shellcheck_directive_beside_a_byte_order_mark_is_reported \
	comment_after_quoted_text_over_several_lines_is_reported \
	comment_inside_quoted_text_over_several_lines_is_reported \
	single_line_shell_quotes_leave_only_the_real_comments \
	lifetime_or_interpreter_line_before_a_quote_hides_nothing \
	literal_suffix_or_raw_identifier_before_a_quote_hides_nothing \
	item_inserted_under_an_unchanged_allow_is_reported \
	item_enabled_by_a_deleted_line_above_an_unchanged_allow_is_reported \
	test_or_bench_conditions_are_part_of_the_suppression \
	swapping_two_items_with_equal_heads_reports_the_retargeted_allow \
	body_edit_of_an_item_with_a_duplicate_head_reports_its_allow \
	raw_name_in_a_tool_attribute_is_reported \
	file_named_tests_is_shown_like_any_other_file \
	deleted_file_inside_tests_is_still_private \
	lint_finding_names_the_line_of_the_changed_lint \
	lint_name_in_description_alone_is_not_a_lint_finding \
	scanned_file_that_is_not_utf8_does_not_stop_the_audit \
	scanned_utf8_file_reports_its_comment \
	unchanged_non_utf8_line_does_not_stop_the_audit \
	non_utf8_codeowners_is_rejected \
	invalid_bytes_in_test_source_are_logged_as_replacement_characters \
	git_failure_is_not_named_as_a_wrong_base \
	missing_file_object_is_a_git_failure \
	partial_clone_without_the_files_of_a_revision_is_a_git_failure \
	clean_diff_passes \
	declarations_are_one_per_finding_in_the_introducing_commit \
	protected_paths_include_markdown_modes_and_both_sides_of_renames \
	removing_ownership_does_not_hide_a_protected_edit \
	protected_path_requires_adr_in_base_or_pr \
	cfg_clippy_excludes_lint_paths \
	lint_levels_mutants_skip_and_shellcheck_rc_are_reported \
	deleted_or_shortened_test_manifest_can_be_declared \
	attached_comments_and_split_suppressions_are_reported \
	default_filter_changes_remove_runnable_tests \
	malformed_list_cannot_be_declared_away \
	inner_allow_is_reported \
	allow_inside_a_multiline_cfg_attr_is_reported \
	method_named_allow_or_expect_is_not_reported \
	doc_comment_is_reported \
	safety_and_external_comments_are_not_reported \
	hash_inside_shell_parameter_expansion_is_not_reported \
	gitattributes_binary_does_not_hide_lines \
	rustfmt_skip_variants_are_reported \
	renamed_test_is_reported_as_removed \
	undeclared_removal_identity_is_tester_only \
	renamed_filtered_test_has_no_removal_finding \
	new_test_added_ignored_requires_a_declaration \
	runnable_to_ignored_reports_one_ignore_and_the_count_drop \
	unchanged_ignored_test_is_not_reported_again \
	test_list_failure_fails_the_audit \
	test_file_findings_are_counted_not_shown \
	shadow_config_match_ignores_case \
	audit_leaves_the_repository_unchanged \
	each_revision_is_listed_in_a_clone_with_one_target_dir \
	bad_arguments_exit_2_without_a_log \
	merge_in_range_is_rejected \
	real_nextest_list_reports_a_newly_ignored_test \
	totals_count_declared_and_undeclared_findings \
	runnable_count_drop_is_reported_only_when_it_happens \
	base_that_starts_with_a_dash_is_a_usage_error \
	newline_path_cannot_be_declared_away \
	uncommenting_a_rust_suppression_is_reported \
	unquoting_a_shellcheck_directive_is_reported \
	closing_a_string_that_held_an_allow_is_reported \
	deleting_an_identical_suppression_does_not_hide_a_new_one \
	any_edit_of_a_rust_file_reports_each_of_its_suppressions \
	two_suppressions_need_two_declarations_after_an_edit_elsewhere \
	older_marks_of_a_hash_file_give_one_finding_per_kind \
	unchanged_file_is_not_reported_again \
	added_mark_is_reported_beside_older_ones \
	uncommenting_a_lint_in_an_active_allow_is_reported \
	changing_the_attribute_around_a_suppression_is_reported \
	deleting_a_lint_line_from_an_allow_is_reported \
	swapping_two_suppressions_on_one_line_is_reported \
	adding_a_name_to_a_rustfmt_skip_list_is_reported \
	finding_of_another_kind_on_the_paired_line_hides_nothing \
	hook_interpreter_line_that_moved_down_is_reported \
	git_settings_do_not_change_the_findings \
	git_settings_do_not_change_the_commits_read \
	git_settings_do_not_change_the_message_read \
	git_settings_do_not_change_the_scratch_clone \
	message_that_is_not_utf8_is_still_read \
	changing_the_outer_attribute_around_an_inner_one_is_reported \
	changing_a_token_after_a_nested_bracket_pair_is_reported \
	unchanged_allow_is_reported_after_each_reviewed_change; do
	c="$tmp/$name"
	mkdir "$c"
	n=0
	set +e
	(
		set -e
		"$name"
	) >"$c/case.log" 2>&1
	rc=$?
	set -e
	why=
	[ ! -f "$c/why" ] || why=$(cat "$c/why")
	if [ "$rc" -eq 0 ]; then
		passed=$((passed + 1))
		printf 'ok %s\n' "$name"
	elif [ "$rc" -eq 77 ]; then
		skipped=$((skipped + 1))
		printf 'skip %s: %s\n' "$name" "$why"
	else
		failed=$((failed + 1))
		[ -n "$why" ] || why=$(tail -n 1 "$c/case.log")
		printf 'FAIL %s: %s\n' "$name" "$why"
	fi
done
printf '%s passed, %s failed, %s skipped\n' "$passed" "$failed" "$skipped"
[ "$failed" -eq 0 ]
