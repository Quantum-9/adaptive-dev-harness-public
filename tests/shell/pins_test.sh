set -eu
LC_ALL=C
export LC_ALL

case $0 in
*/*) t_dir=${0%/*} ;;
*) t_dir=. ;;
esac
t_here=$(CDPATH='' cd -- "$t_dir" && pwd)
t_lib=$t_here/../../scripts/pins.sh

t_tmp=$(mktemp -d)
trap 'rm -rf "$t_tmp"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$t_tmp/fx"
t_out=$t_tmp/stdout
t_err=$t_tmp/stderr

t_total=0
t_passn=0
t_failn=0
t_skipn=0
t_name=
t_why=
t_status=0
t_stdin=/dev/null
t_f=

t_tl=x86_64-unknown-linux-gnu
t_tw=x86_64-pc-windows-msvc
t_tm=aarch64-apple-darwin
t_q=0123456789abcdef
t_r=fedcba9876543210
t_a4=aaaa
t_a16=$t_a4$t_a4$t_a4$t_a4
t_h1=$t_q$t_q$t_q$t_q
t_h2=$t_r$t_r$t_r$t_r
t_h3=$t_a16$t_a16$t_a16$t_a16
t_h4=$t_q$t_r$t_q$t_r
t_h5=$t_r$t_q$t_r$t_q
t_h6=$t_q$t_q$t_r$t_r
t_h7=$t_r$t_r$t_q$t_q
t_upper=0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF
t_tab=$(printf '\t')
t_cr=$(printf '\r')

t_case() {
	t_name=$1
	t_why=
}

t_note() {
	if [ -z "$t_why" ]; then
		t_why=$1
	else
		t_why="$t_why; $1"
	fi
}

t_end() {
	t_total=$((t_total + 1))
	if [ -z "$t_why" ]; then
		t_passn=$((t_passn + 1))
		printf 'ok %s\n' "$t_name"
	else
		t_failn=$((t_failn + 1))
		printf 'FAIL %s: %s\n' "$t_name" "$t_why"
	fi
}

t_run() {
	t_script=$1
	shift
	if sh -c "$t_script" sh "$t_lib" "$@" >"$t_out" 2>"$t_err" <"$t_stdin"; then
		t_status=0
	else
		t_status=$?
	fi
}

t_show() {
	t_shown=
	sed -e 's/\\/\\\\/g' -e "s/$t_tab/\\\\t/g" -e "s/$t_cr/\\\\r/g" -e 's/$/$/' "$1" >"$t_tmp/show"
	while IFS= read -r t_sl || [ -n "$t_sl" ]; do
		t_shown="$t_shown$t_sl"
	done <"$t_tmp/show"
}

t_want_status() {
	if [ "$t_status" -ne "$1" ]; then
		t_note "exit status $t_status, expected $1"
	fi
}

t_want_nonzero() {
	if [ "$t_status" -eq 0 ]; then
		t_note "exit status 0, expected non-zero"
	fi
}

t_want_empty() {
	if [ -s "$1" ]; then
		t_show "$1"
		t_note "${1##*/} should be empty, was '$t_shown'"
	fi
}

t_want_nonempty() {
	if [ ! -s "$1" ]; then
		t_note "${1##*/} should not be empty"
	fi
}

t_want_lines() {
	t_wl_file=$1
	shift
	printf '%s\n' "$@" >"$t_tmp/want"
	if cmp -s "$t_tmp/want" "$t_wl_file"; then
		:
	else
		t_show "$t_tmp/want"
		t_wl_want=$t_shown
		t_show "$t_wl_file"
		t_note "${t_wl_file##*/} was '$t_shown', expected '$t_wl_want'"
	fi
}

t_want_one_pins_line() {
	t_pl=
	if IFS= read -r t_pl <"$t_err"; then
		printf '%s\n' "$t_pl" >"$t_tmp/want"
		if cmp -s "$t_tmp/want" "$t_err"; then
			case $t_pl in
			'pins: '*) ;;
			*) t_note "stderr line does not start with 'pins: ': '$t_pl'" ;;
			esac
		else
			t_show "$t_err"
			t_note "stderr is not exactly one line: '$t_shown'"
		fi
	else
		t_show "$t_err"
		t_note "stderr has no complete line: '$t_shown'"
	fi
}

t_grep() {
	t_go=$1
	shift
	if grep "$@" >"$t_go"; then
		:
	else
		t_gs=$?
		if [ "$t_gs" -ne 1 ]; then
			printf 'pins_test: grep failed with status %s\n' "$t_gs" >&2
			exit 2
		fi
	fi
}

t_filter_vars() {
	t_grep "$t_tmp/vars-named" '^[A-Za-z_][A-Za-z0-9_]*=' "$1"
	t_grep "$2" -v -e '^pins_' -e '^LC_ALL=' -e '^_=' -e '^BASH' -e '^FUNCNAME=' -e '^LINENO=' -e '^PIPESTATUS=' -e '^RANDOM=' -e '^SRANDOM=' -e '^SECONDS=' -e '^EPOCHREALTIME=' -e '^EPOCHSECONDS=' -e '^HISTCMD=' "$t_tmp/vars-named"
}

t_names_of() {
	while IFS= read -r t_nl; do
		t_names="$t_names ${t_nl%%=*}"
	done <"$1"
}

t_fixture() {
	t_f=$t_tmp/fx/$1
	shift
	t_fmt=$1
	shift
	case $t_fmt in
	'%s\n') printf '%s\n' "$@" ;;
	'') : ;;
	'   just  1.59.0   %s  %s   \n') printf '   just  1.59.0   %s  %s   \n' "$@" ;;
	'%s\n%s') printf '%s\n%s' "$@" ;;
	'\n') printf '\n' ;;
	'just\t1.59.0\t%s\t%s\n') printf 'just\t1.59.0\t%s\t%s\n' "$@" ;;
	'just\t1.59.0 %s %s\n') printf 'just\t1.59.0 %s %s\n' "$@" ;;
	'just 1.59.0 %s\r\n') printf 'just 1.59.0 %s\r\n' "$@" ;;
	'just\tx 1.59.0 %s %s\n') printf 'just\tx 1.59.0 %s %s\n' "$@" ;;
	'\tjust 1.59.0 %s %s\n') printf '\tjust 1.59.0 %s %s\n' "$@" ;;
	'just 1.59.0 %s\t %s\n') printf 'just 1.59.0 %s\t %s\n' "$@" ;;
	'just 1.59.0\t %s %s\n') printf 'just 1.59.0\t %s %s\n' "$@" ;;
	'just 1.59.0 %s %s\r\n') printf 'just 1.59.0 %s %s\r\n' "$@" ;;
	'%s\r\n%s\r\n') printf '%s\r\n%s\r\n' "$@" ;;
	'%s\n%s\r\n') printf '%s\n%s\r\n' "$@" ;;
	'just 1.59.0 %s %s\t\n') printf 'just 1.59.0 %s %s\t\n' "$@" ;;
	'%s\\\n%s\n') printf '%s\\\n%s\n' "$@" ;;
	*)
		printf 'pins_test: unknown fixture format\n' >&2; exit 2
		;;
	esac >"$t_f"
}

t_load_fails() {
	t_case "$1"
	t_run ". \"\$1\"; pins_load \"\$2\"; printf \"returned\\n\"" "$2"
	t_want_status 1
	t_want_empty "$t_out"
	t_want_lines "$t_err" "$3"
	t_end
}

t_bad() {
	t_bad_name=$1
	t_bad_where=$2
	shift 2
	t_fixture "$t_bad_name" "$@"
	t_load_fails "$t_bad_name" "$t_f" "pins: $t_f:$t_bad_where"
}

t_load_ok() {
	t_case "$1"
	t_run ". \"\$1\"; pins_load \"\$2\"; printf \"returned\\n\"" "$2"
	t_want_status 0
	t_want_lines "$t_out" returned
	t_want_empty "$t_err"
	t_end
}

t_lookup() {
	t_case "$1"
	t_run ". \"\$1\"; pins_load \"\$2\"; \"\$3\" \"\$4\" \"\$5\"" "$2" "$3" "$4" "$5"
	t_want_status 0
	t_want_lines "$t_out" "$6"
	t_want_empty "$t_err"
	t_end
}

t_miss() {
	t_case "$1"
	t_run ". \"\$1\"; pins_load \"\$2\"; \"\$3\" \"\$4\" \"\$5\"; printf \"returned\\n\"" "$2" "$3" "$4" "$5"
	t_want_status 1
	t_want_empty "$t_out"
	t_want_lines "$t_err" "$6"
	t_end
}

t_unloaded() {
	t_case "$1"
	t_run ". \"\$1\"; \"\$2\" just \"\$3\"; printf \"returned\\n\"" "$2" "$t_tl"
	t_want_status 1
	t_want_empty "$t_out"
	t_want_lines "$t_err" 'pins: not loaded'
	t_end
}

t_argc() {
	t_case "$1"
	shift
	t_run ". \"\$1\"; pins_load \"\$2\"; shift 2; \"\$@\"; printf \"returned\\n\"" "$t_multi" "$@"
	t_want_status 1
	t_want_empty "$t_out"
	t_want_one_pins_line
	t_end
}

t_fixture example '%s\n' \
	"just 1.59.0 $t_tl $t_h1" \
	"just 1.59.0 $t_tw $t_h2" \
	"shfmt 3.15.0 $t_tm $t_h3"
t_example=$t_f

t_fixture multi '%s\n' \
	"just 1.59.0 $t_tl $t_h1" \
	"just 1.58.2 $t_tw $t_h2" \
	"shfmt 3.15.0 $t_tm $t_h3" \
	"rustup 1.28.2 $t_tl $t_h4" \
	"cargo-nextest 0.9.152 $t_tw $t_h5" \
	"cargo-deny 10.0.0 $t_tm $t_h6" \
	"shellcheck 01.2.3 $t_tl $t_h7"
t_multi=$t_f

t_fixture empty ''
t_empty=$t_f

t_fixture spaced '   just  1.59.0   %s  %s   \n' "$t_tl" "$t_h1"
t_spaced=$t_f

t_fixture nofinal '%s\n%s' "just 1.59.0 $t_tl $t_h1" "shfmt 3.15.0 $t_tm $t_h3"
t_nofinal=$t_f

t_fixture bigversion '%s\n' "just 123456789.0.0 $t_tl $t_h1"
t_bigversion=$t_f

t_case library_file_exists
if [ ! -f "$t_lib" ]; then
	t_note "not found: $t_lib"
fi
t_end

t_case sourcing_prints_nothing_and_succeeds
t_run ". \"\$1\""
t_want_status 0
t_want_empty "$t_out"
t_want_empty "$t_err"
t_end

t_case sourcing_turns_on_set_e
t_run "set +eu; . \"\$1\"; printf \"sourced\\n\"; false; printf \"after false\\n\""
t_want_status 1
t_want_lines "$t_out" sourced
t_want_empty "$t_err"
t_end

t_case sourcing_turns_on_set_u
t_run "set +eu; unset pins_test_never_set; . \"\$1\"; printf \"sourced\\n\"; printf \"%s\\n\" \"\$pins_test_never_set\"; printf \"after\\n\""
t_want_nonzero
t_want_lines "$t_out" sourced
t_want_nonempty "$t_err"
t_end

t_case sourcing_sets_and_exports_lc_all_c_when_unset
t_run "unset LC_ALL; . \"\$1\"; sh -c \"\$2\"" "printf \"%s\\n\" \"\${LC_ALL-unset}\""
t_want_status 0
t_want_lines "$t_out" C
t_want_empty "$t_err"
t_end

t_case sourcing_overrides_another_lc_all_with_exported_c
t_run "LC_ALL=POSIX; export LC_ALL; . \"\$1\"; sh -c \"\$2\"" "printf \"%s\\n\" \"\${LC_ALL-unset}\""
t_want_status 0
t_want_lines "$t_out" C
t_want_empty "$t_err"
t_end

t_case sourcing_defines_the_three_functions
t_run ". \"\$1\"; command -v pins_load; command -v pins_version; command -v pins_sha256"
t_want_status 0
t_want_lines "$t_out" pins_load pins_version pins_sha256
t_want_empty "$t_err"
t_end

t_case sourcing_starts_no_external_command
t_run "PATH=/pins-test-no-such-dir; . \"\$1\"; printf \"sourced\\n\""
t_want_status 0
t_want_lines "$t_out" sourced
t_want_empty "$t_err"
t_end

t_case sourcing_and_calls_change_only_pins_prefixed_variables_and_lc_all
rm -f "$t_tmp/vars-before" "$t_tmp/vars-after" "$t_tmp/vars-lookup"
t_run "set -eu; set >\"\$2\"; . \"\$1\"; pins_load \"\$3\"; pins_version just \"\$4\" >\"\$5\"; pins_sha256 just \"\$4\" >>\"\$5\"; set >\"\$6\"" \
	"$t_tmp/vars-before" "$t_multi" "$t_tl" "$t_tmp/vars-lookup" "$t_tmp/vars-after"
t_want_status 0
t_want_empty "$t_out"
t_want_empty "$t_err"
if [ -f "$t_tmp/vars-before" ] && [ -f "$t_tmp/vars-after" ] && [ -f "$t_tmp/vars-lookup" ]; then
	t_want_lines "$t_tmp/vars-lookup" 1.59.0 "$t_h1"
	t_filter_vars "$t_tmp/vars-before" "$t_tmp/vars-b"
	t_filter_vars "$t_tmp/vars-after" "$t_tmp/vars-a"
	if cmp -s "$t_tmp/vars-b" "$t_tmp/vars-a"; then
		:
	else
		t_grep "$t_tmp/vars-new" -vxF -f "$t_tmp/vars-b" "$t_tmp/vars-a"
		t_grep "$t_tmp/vars-old" -vxF -f "$t_tmp/vars-a" "$t_tmp/vars-b"
		t_names=
		t_names_of "$t_tmp/vars-new"
		t_names_of "$t_tmp/vars-old"
		t_note "non-pins_ variables set or changed:$t_names"
	fi
else
	t_note "variable snapshots were not taken"
fi
t_end

t_load_ok load_accepts_the_spec_example_and_returns_silently "$t_example"
t_load_ok load_accepts_an_empty_file "$t_empty"
t_load_ok load_accepts_every_tool_and_every_triple "$t_multi"
t_load_ok load_accepts_leading_trailing_and_repeated_spaces "$t_spaced"
t_load_ok load_accepts_a_last_line_without_final_newline "$t_nofinal"

t_fixture actionlint '%s\n' "actionlint 1.7.7 $t_tl $t_h4"
t_lookup version_for_actionlint "$t_f" pins_version actionlint "$t_tl" 1.7.7

t_fixture kani '%s\n' "kani 0.68.0 $t_tl $t_h1"
t_lookup version_for_kani "$t_f" pins_version kani "$t_tl" 0.68.0
t_lookup sha256_for_kani "$t_f" pins_sha256 kani "$t_tl" "$t_h1"
t_fixture tlc '%s\n' "tlc 1.7.4 $t_tw $t_h2"
t_lookup version_for_tlc "$t_f" pins_version tlc "$t_tw" 1.7.4
t_lookup sha256_for_tlc "$t_f" pins_sha256 tlc "$t_tw" "$t_h2"
t_fixture temurin '%s\n' \
	"temurin-jre 21.0.13+9 $t_tl $t_h3" \
	"temurin-jre 21.0.13.1+2 $t_tm $t_h4"
t_lookup temurin_accepts_three_parts_and_build "$t_f" pins_version temurin-jre "$t_tl" 21.0.13+9
t_lookup temurin_accepts_four_parts_and_build "$t_f" pins_version temurin-jre "$t_tm" 21.0.13.1+2
t_lookup sha256_for_temurin "$t_f" pins_sha256 temurin-jre "$t_tm" "$t_h4"

for t_tool in kani tlc temurin-jre; do
	t_bad "load_rejects_${t_tool}_with_a_suffix" "1: unknown tool '${t_tool}x'" '%s\n' "${t_tool}x 1.2.3 $t_tl $t_h1"
done
for t_bad_version in 21.0.13 21.0.13.1 21.0+9 21.0.13.1.2+3 21.0.13+ 21.0.13+9+2 21.0.13+9.1 21..13+9 21.0.13+a v21.0.13+9 21.0.13+9-rc1 \
	21.0.13.bad+2 21x.0.13.1+2 21.0x.13.1+2 21.0.13x.1+2 21.0.13.1x+2 21.0.13.1+2x; do
	t_bad "temurin_rejects_$t_bad_version" "1: bad version '$t_bad_version'" '%s\n' "temurin-jre $t_bad_version $t_tl $t_h1"
done
for t_tool in rustup just cargo-nextest cargo-deny shellcheck shfmt actionlint cargo-mutants kani tlc; do
	for t_bad_version in 21.0.13+9 21.0.13.1+2; do
		t_bad "load_rejects_${t_tool}_version_$t_bad_version" "1: bad version '$t_bad_version'" '%s\n' "$t_tool $t_bad_version $t_tl $t_h1"
	done
done

t_fixture mutants '%s\n' \
	"cargo-mutants 27.1.0 $t_tl $t_h4" \
	"cargo-mutants 27.1.0 $t_tw $t_h5" \
	"cargo-mutants 27.0.9 $t_tm $t_h6" \
	"just 1.59.0 $t_tl $t_h1"
t_mutants=$t_f
t_load_ok load_accepts_cargo_mutants_on_every_triple "$t_mutants"
t_lookup version_for_cargo_mutants_on_linux "$t_mutants" pins_version cargo-mutants "$t_tl" 27.1.0
t_lookup version_for_cargo_mutants_on_windows "$t_mutants" pins_version cargo-mutants "$t_tw" 27.1.0
t_lookup version_for_cargo_mutants_picks_the_macos_line "$t_mutants" pins_version cargo-mutants "$t_tm" 27.0.9
t_lookup sha256_for_cargo_mutants_on_linux "$t_mutants" pins_sha256 cargo-mutants "$t_tl" "$t_h4"
t_lookup sha256_for_cargo_mutants_on_windows "$t_mutants" pins_sha256 cargo-mutants "$t_tw" "$t_h5"
t_lookup version_beside_a_cargo_mutants_pin "$t_mutants" pins_version just "$t_tl" 1.59.0

t_fixture mutants-linux-only '%s\n' "cargo-mutants 27.1.0 $t_tl $t_h4"
t_miss version_for_cargo_mutants_without_a_macos_pin "$t_f" pins_version cargo-mutants "$t_tm" "pins: no pin for cargo-mutants $t_tm"
t_miss version_for_cargo_mutants_needs_the_whole_name "$t_f" pins_version cargo-mutant "$t_tl" "pins: no pin for cargo-mutant $t_tl"
t_miss version_for_mutants_without_the_cargo_prefix "$t_f" pins_version mutants "$t_tl" "pins: no pin for mutants $t_tl"

t_lookup version_prints_the_pinned_version_and_one_newline "$t_multi" pins_version just "$t_tl" 1.59.0
t_lookup version_picks_the_line_for_the_requested_triple "$t_multi" pins_version just "$t_tw" 1.58.2
t_lookup version_for_shfmt_on_aarch64_apple_darwin "$t_multi" pins_version shfmt "$t_tm" 3.15.0
t_lookup version_for_rustup "$t_multi" pins_version rustup "$t_tl" 1.28.2
t_lookup version_for_cargo_nextest "$t_multi" pins_version cargo-nextest "$t_tw" 0.9.152
t_lookup version_for_cargo_deny_with_two_digit_major "$t_multi" pins_version cargo-deny "$t_tm" 10.0.0
t_lookup version_keeps_leading_zeros "$t_multi" pins_version shellcheck "$t_tl" 01.2.3
t_lookup version_accepts_a_long_digit_run "$t_bigversion" pins_version just "$t_tl" 123456789.0.0
t_lookup sha256_prints_the_pinned_hash_and_one_newline "$t_multi" pins_sha256 just "$t_tl" "$t_h1"
t_lookup sha256_picks_the_line_for_the_requested_triple "$t_multi" pins_sha256 just "$t_tw" "$t_h2"
t_lookup sha256_for_shfmt "$t_multi" pins_sha256 shfmt "$t_tm" "$t_h3"
t_lookup sha256_for_shellcheck "$t_multi" pins_sha256 shellcheck "$t_tl" "$t_h7"
t_lookup sha256_for_cargo_deny "$t_multi" pins_sha256 cargo-deny "$t_tm" "$t_h6"
t_lookup version_from_the_spec_example "$t_example" pins_version just "$t_tw" 1.59.0
t_lookup sha256_from_the_spec_example "$t_example" pins_sha256 just "$t_tw" "$t_h2"
t_lookup version_from_a_space_padded_line_has_no_spaces "$t_spaced" pins_version just "$t_tl" 1.59.0
t_lookup sha256_from_a_space_padded_line_has_no_spaces "$t_spaced" pins_sha256 just "$t_tl" "$t_h1"
t_lookup version_from_a_last_line_without_final_newline "$t_nofinal" pins_version shfmt "$t_tm" 3.15.0
t_lookup sha256_from_a_last_line_without_final_newline "$t_nofinal" pins_sha256 shfmt "$t_tm" "$t_h3"

t_case version_lookup_returns_to_the_caller
t_run ". \"\$1\"; pins_load \"\$2\"; pins_version just \"\$3\"; printf \"returned\\n\"" "$t_multi" "$t_tl"
t_want_status 0
t_want_lines "$t_out" 1.59.0 returned
t_want_empty "$t_err"
t_end

t_case sha256_lookup_returns_to_the_caller
t_run ". \"\$1\"; pins_load \"\$2\"; pins_sha256 just \"\$3\"; printf \"returned\\n\"" "$t_multi" "$t_tl"
t_want_status 0
t_want_lines "$t_out" "$t_h1" returned
t_want_empty "$t_err"
t_end

t_case lookup_answers_from_load_time_content_after_the_file_changes
t_fixture changed '%s\n' "just 1.59.0 $t_tl $t_h1"
t_run ". \"\$1\"; pins_load \"\$2\"; printf \"%s\\n\" \"just 9.9.9 \$3 \$4\" >\"\$2\"; pins_version just \"\$3\"; pins_sha256 just \"\$3\"" "$t_f" "$t_tl" "$t_h2"
t_want_status 0
t_want_lines "$t_out" 1.59.0 "$t_h1"
t_want_empty "$t_err"
t_end

t_case lookup_answers_from_load_time_content_after_the_file_is_deleted
t_fixture deleted '%s\n' "just 1.59.0 $t_tl $t_h1"
t_run ". \"\$1\"; pins_load \"\$2\"; rm -f \"\$2\"; pins_version just \"\$3\"; pins_sha256 just \"\$3\"" "$t_f" "$t_tl"
t_want_status 0
t_want_lines "$t_out" 1.59.0 "$t_h1"
t_want_empty "$t_err"
t_end

t_fixture replacement '%s\n' "just 9.9.9 $t_tl $t_h2" "shfmt 3.15.0 $t_tw $t_h3"
t_replacement=$t_f

t_fixture caller-fd3 '%s\n' 'caller first line' 'caller second line'
t_caller_fd3=$t_f

t_case load_preserves_the_callers_fd3_and_read_position
t_run "
	. \"\$1\"
	exec 3<\"\$2\"
	IFS= read -r t_line <&3
	printf \"%s\\n\" \"\$t_line\"
	pins_load \"\$3\"
	pins_version just \"\$4\"
	IFS= read -r t_line <&3
	printf \"%s\\n\" \"\$t_line\"
" "$t_caller_fd3" "$t_example" "$t_tl"
t_want_status 0
t_want_lines "$t_out" 'caller first line' 1.59.0 'caller second line'
t_want_empty "$t_err"
t_end

t_case two_loads_preserve_the_callers_fd3_and_read_position
t_run "
	. \"\$1\"
	exec 3<\"\$2\"
	IFS= read -r t_line <&3
	printf \"%s\\n\" \"\$t_line\"
	pins_load \"\$3\"
	pins_version just \"\$5\"
	pins_load \"\$4\"
	pins_version just \"\$5\"
	IFS= read -r t_line <&3
	printf \"%s\\n\" \"\$t_line\"
" "$t_caller_fd3" "$t_example" "$t_replacement" "$t_tl"
t_want_status 0
t_want_lines "$t_out" 'caller first line' 1.59.0 9.9.9 'caller second line'
t_want_empty "$t_err"
t_end

t_case second_load_answers_from_the_new_file
t_run ". \"\$1\"; pins_load \"\$2\"; pins_load \"\$3\"; pins_version just \"\$4\"; pins_sha256 just \"\$4\"; pins_version shfmt \"\$5\"; pins_sha256 shfmt \"\$5\"" \
	"$t_example" "$t_replacement" "$t_tl" "$t_tw"
t_want_status 0
t_want_lines "$t_out" 9.9.9 "$t_h2" 3.15.0 "$t_h3"
t_want_empty "$t_err"
t_end

t_case second_load_removes_a_pair_only_in_the_first_file
t_run ". \"\$1\"; pins_load \"\$2\"; pins_load \"\$3\"; pins_version shfmt \"\$4\"; printf \"returned\\n\"" \
	"$t_example" "$t_replacement" "$t_tm"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" "pins: no pin for shfmt $t_tm"
t_end

t_case successful_lookup_in_command_substitution_yields_the_value
t_run "set -e; . \"\$1\"; pins_load \"\$2\"; pins_v=\$(pins_version just \"\$3\"); pins_s=\$(pins_sha256 just \"\$3\"); printf \"[%s] [%s]\\n\" \"\$pins_v\" \"\$pins_s\"" "$t_multi" "$t_tl"
t_want_status 0
t_want_lines "$t_out" "[1.59.0] [$t_h1]"
t_want_empty "$t_err"
t_end

t_unloaded version_before_load_says_not_loaded pins_version
t_unloaded sha256_before_load_says_not_loaded pins_sha256

t_miss version_without_a_pin_for_the_pair "$t_multi" pins_version shfmt "$t_tl" "pins: no pin for shfmt $t_tl"
t_miss sha256_without_a_pin_for_the_pair "$t_multi" pins_sha256 shfmt "$t_tl" "pins: no pin for shfmt $t_tl"
t_miss version_for_a_known_tool_on_an_unpinned_triple "$t_multi" pins_version just "$t_tm" "pins: no pin for just $t_tm"
t_miss version_for_an_unknown_tool "$t_multi" pins_version cargo "$t_tl" "pins: no pin for cargo $t_tl"
t_miss sha256_for_an_unknown_tool "$t_multi" pins_sha256 cargo "$t_tl" "pins: no pin for cargo $t_tl"
t_miss version_for_an_unknown_triple "$t_multi" pins_version just x86_64-unknown-linux-musl "pins: no pin for just x86_64-unknown-linux-musl"
t_miss sha256_for_an_unknown_triple "$t_multi" pins_sha256 just x86_64-unknown-linux-musl "pins: no pin for just x86_64-unknown-linux-musl"
t_miss version_lookup_is_case_sensitive "$t_multi" pins_version Just "$t_tl" "pins: no pin for Just $t_tl"
t_miss version_lookup_needs_the_whole_tool_name "$t_multi" pins_version jus "$t_tl" "pins: no pin for jus $t_tl"
t_miss version_lookup_needs_the_whole_triple "$t_multi" pins_version just x86_64-unknown-linux "pins: no pin for just x86_64-unknown-linux"
t_miss version_lookup_treats_star_literally "$t_multi" pins_version '*' '*' 'pins: no pin for * *'
t_miss version_lookup_with_empty_arguments "$t_multi" pins_version '' '' 'pins: no pin for  '
t_miss version_lookup_with_swapped_arguments "$t_multi" pins_version "$t_tl" just "pins: no pin for $t_tl just"
t_miss version_lookup_on_an_empty_file "$t_empty" pins_version just "$t_tl" "pins: no pin for just $t_tl"
t_miss sha256_lookup_on_an_empty_file "$t_empty" pins_sha256 just "$t_tl" "pins: no pin for just $t_tl"
t_miss version_lookup_rejects_a_space_in_the_triple "$t_example" pins_version just "$t_tl 1.59.0" "pins: no pin for just $t_tl 1.59.0"
t_miss sha256_lookup_rejects_a_space_in_the_triple "$t_example" pins_sha256 just "$t_tl 1.59.0" "pins: no pin for just $t_tl 1.59.0"
t_miss version_lookup_rejects_a_space_in_the_tool "$t_example" pins_version "just $t_tl" 1.59.0 "pins: no pin for just $t_tl 1.59.0"
t_miss sha256_lookup_rejects_a_space_in_the_tool "$t_example" pins_sha256 "just $t_tl" 1.59.0 "pins: no pin for just $t_tl 1.59.0"

t_argc version_with_no_arguments_fails pins_version
t_argc version_with_one_argument_fails pins_version just
t_argc version_with_three_arguments_fails pins_version just "$t_tl" extra
t_argc sha256_with_no_arguments_fails pins_sha256
t_argc sha256_with_one_argument_fails pins_sha256 just
t_argc sha256_with_three_arguments_fails pins_sha256 just "$t_tl" extra

t_case failed_version_lookup_in_command_substitution_stops_the_caller
t_run "set -e; . \"\$1\"; pins_load \"\$2\"; pins_v=\$(pins_version shfmt \"\$3\"); printf \"continued [%s]\\n\" \"\$pins_v\"" "$t_multi" "$t_tl"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" "pins: no pin for shfmt $t_tl"
t_end

t_case failed_sha256_lookup_in_command_substitution_stops_the_caller
t_run "set -e; . \"\$1\"; pins_load \"\$2\"; pins_s=\$(pins_sha256 shfmt \"\$3\"); printf \"continued [%s]\\n\" \"\$pins_s\"" "$t_multi" "$t_tl"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" "pins: no pin for shfmt $t_tl"
t_end

t_case not_loaded_lookup_in_command_substitution_stops_the_caller
t_run "set -e; . \"\$1\"; pins_v=\$(pins_version just \"\$2\"); printf \"continued [%s]\\n\" \"\$pins_v\"" "$t_tl"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" 'pins: not loaded'
t_end

t_case failed_version_lookup_exits_the_shell_even_with_set_e_off
t_run ". \"\$1\"; pins_load \"\$2\"; set +e; pins_version shfmt \"\$3\"; printf \"continued\\n\"" "$t_multi" "$t_tl"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" "pins: no pin for shfmt $t_tl"
t_end

t_case failed_sha256_lookup_exits_the_shell_even_with_set_e_off
t_run ". \"\$1\"; pins_load \"\$2\"; set +e; pins_sha256 shfmt \"\$3\"; printf \"continued\\n\"" "$t_multi" "$t_tl"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" "pins: no pin for shfmt $t_tl"
t_end

t_case not_loaded_lookup_exits_the_shell_even_with_set_e_off
t_run ". \"\$1\"; set +e; pins_version just \"\$2\"; printf \"continued\\n\"" "$t_tl"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" 'pins: not loaded'
t_end

t_case failed_load_exits_the_shell_even_with_set_e_off
t_run ". \"\$1\"; set +e; pins_load \"\$2\"; printf \"continued\\n\"" "$t_tmp/fx/no-such-file"
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" "pins: cannot read $t_tmp/fx/no-such-file"
t_end

t_load_fails load_reports_a_missing_file "$t_tmp/fx/no-such-file" "pins: cannot read $t_tmp/fx/no-such-file"
t_load_fails load_rejects_a_directory "$t_tmp/fx" "pins: cannot read $t_tmp/fx"
t_load_fails load_reports_an_empty_file_argument '' 'pins: cannot read '

t_fixture unreadable '%s\n' "just 1.59.0 $t_tl $t_h1"
chmod 000 "$t_f"
if cat "$t_f" >/dev/null 2>&1; then
	t_total=$((t_total + 1))
	t_skipn=$((t_skipn + 1))
	printf 'skip %s: %s\n' load_reports_an_unreadable_file 'file is still readable after chmod 000'
else
	t_load_fails load_reports_an_unreadable_file "$t_f" "pins: cannot read $t_f"
fi

t_case load_with_no_argument_fails_with_one_pins_line
t_run ". \"\$1\"; pins_load; printf \"returned\\n\""
t_want_status 1
t_want_empty "$t_out"
t_want_one_pins_line
t_end

t_case load_reports_a_relative_missing_path_exactly_as_given
t_run "cd \"\$2\"; . \"\$1\"; pins_load \"\$3\"; printf \"returned\\n\"" "$t_tmp/fx" no-such-file
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" 'pins: cannot read no-such-file'
t_end

t_case load_reports_a_relative_bad_file_exactly_as_given
t_fixture rel-bad '%s\n' just
t_run "cd \"\$2\"; . \"\$1\"; pins_load \"\$3\"; printf \"returned\\n\"" "$t_tmp/fx" ./rel-bad
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" 'pins: ./rel-bad:1: expected 4 fields'
t_end

t_case load_reads_a_file_named_dash_not_stdin
t_fixture - '%s\n' "just 1.59.0 $t_tl $t_h1"
t_stdin=$t_replacement
t_run "
	cd \"\$2\" || exit 2
	. \"\$1\"
	pins_load -
	pins_version just \"\$3\"
	pins_sha256 just \"\$3\"
	IFS= read -r t_line
	[ \"\$t_line\" = \"\$4\" ]
" "$t_tmp/fx" "$t_tl" "just 9.9.9 $t_tl $t_h2"
t_want_status 0
t_want_lines "$t_out" 1.59.0 "$t_h1"
t_want_empty "$t_err"
t_end

t_case load_reports_a_bad_line_in_a_file_named_dash_without_reading_stdin
t_fixture - '%s\n' just
t_run "
	cd \"\$2\" || exit 2
	if sh -c \"\$3\" sh \"\$1\"; then
		t_load_status=0
	else
		t_load_status=\$?
	fi
	if ! IFS= read -r t_line || [ \"\$t_line\" != \"\$4\" ]; then
		printf \"stdin was consumed\\n\"
	fi
	exit \"\$t_load_status\"
" "$t_tmp/fx" ". \"\$1\"; set +e; pins_load -; printf \"returned\\n\"" "just 9.9.9 $t_tl $t_h2"
t_stdin=/dev/null
t_want_status 1
t_want_empty "$t_out"
t_want_lines "$t_err" 'pins: -:1: expected 4 fields'
t_end

t_fixture 'with space' '%s\n' just
t_load_fails load_reports_a_path_containing_a_space_exactly_as_given "$t_f" "pins: $t_f:1: expected 4 fields"

t_bad load_rejects_a_line_with_one_field '1: expected 4 fields' '%s\n' just
t_bad load_rejects_a_line_with_three_fields '1: expected 4 fields' '%s\n' "just 1.59.0 $t_tl"
t_bad load_rejects_a_line_with_five_fields '1: expected 4 fields' '%s\n' "just 1.59.0 $t_tl $t_h1 extra"
t_bad load_rejects_a_line_with_six_fields '1: expected 4 fields' '%s\n' "just 1.59.0 $t_tl $t_h1 extra more"
t_bad load_rejects_five_fields_even_with_trailing_spaces '1: expected 4 fields' '%s\n' "just 1.59.0 $t_tl $t_h1 extra   "
t_bad load_rejects_a_file_of_one_empty_line '1: expected 4 fields' '\n'
t_bad load_rejects_a_blank_line_between_good_lines '2: expected 4 fields' '%s\n' "just 1.59.0 $t_tl $t_h1" '' "shfmt 3.15.0 $t_tm $t_h3"
t_bad load_rejects_a_line_of_only_spaces '2: expected 4 fields' '%s\n' "just 1.59.0 $t_tl $t_h1" '     '
t_bad load_rejects_a_hash_note_line_as_two_fields '1: expected 4 fields' '%s\n' '# note'
t_bad load_rejects_a_hash_line_with_four_fields_as_unknown_tool "1: unknown tool '#'" '%s\n' '# a b c'
t_bad load_rejects_a_tab_separated_line_as_one_field '1: expected 4 fields' 'just\t1.59.0\t%s\t%s\n' "$t_tl" "$t_h1"
t_bad load_rejects_a_tab_that_leaves_three_fields '1: expected 4 fields' 'just\t1.59.0 %s %s\n' "$t_tl" "$t_h1"
t_bad load_rejects_a_crlf_line_with_three_fields_by_field_count '1: expected 4 fields' 'just 1.59.0 %s\r\n' "$t_tl"

t_bad load_rejects_an_unknown_tool "1: unknown tool 'cargo'" '%s\n' "cargo 1.59.0 $t_tl $t_h1"
t_bad load_rejects_lefthook_as_an_unknown_tool "1: unknown tool 'lefthook'" '%s\n' "lefthook 1.59.0 $t_tl $t_h1"
t_bad load_rejects_a_tool_in_the_wrong_case "1: unknown tool 'Just'" '%s\n' "Just 1.59.0 $t_tl $t_h1"
t_bad load_rejects_a_tool_with_a_suffix "1: unknown tool 'justx'" '%s\n' "justx 1.59.0 $t_tl $t_h1"
t_bad load_rejects_a_tool_prefix "1: unknown tool 'cargo-next'" '%s\n' "cargo-next 1.59.0 $t_tl $t_h1"
t_bad load_rejects_a_star_tool "1: unknown tool '*'" '%s\n' "* 1.59.0 $t_tl $t_h1"
t_bad load_rejects_a_cargo_mutants_prefix "1: unknown tool 'cargo-mutant'" '%s\n' "cargo-mutant 27.1.0 $t_tl $t_h1"
t_bad load_rejects_cargo_mutants_with_a_suffix "1: unknown tool 'cargo-mutantsx'" '%s\n' "cargo-mutantsx 27.1.0 $t_tl $t_h1"
t_bad load_rejects_cargo_mutants_in_the_wrong_case "1: unknown tool 'Cargo-Mutants'" '%s\n' "Cargo-Mutants 27.1.0 $t_tl $t_h1"
t_bad load_rejects_mutants_without_the_cargo_prefix "1: unknown tool 'mutants'" '%s\n' "mutants 27.1.0 $t_tl $t_h1"
t_bad load_rejects_a_v_prefixed_cargo_mutants_version "1: bad version 'v27.1.0'" '%s\n' "cargo-mutants v27.1.0 $t_tl $t_h1"
t_bad load_rejects_a_duplicate_cargo_mutants_pin "3: duplicate pin for cargo-mutants $t_tw" '%s\n' "cargo-mutants 27.1.0 $t_tw $t_h1" "cargo-mutants 27.1.0 $t_tl $t_h2" "cargo-mutants 27.0.0 $t_tw $t_h3"
t_bad load_keeps_a_tab_inside_the_tool_field "1: unknown tool 'just${t_tab}x'" 'just\tx 1.59.0 %s %s\n' "$t_tl" "$t_h1"
t_bad load_keeps_a_leading_tab_in_the_tool_field "1: unknown tool '${t_tab}just'" '\tjust 1.59.0 %s %s\n' "$t_tl" "$t_h1"
t_bad load_keeps_a_backslash_in_the_tool_field "1: unknown tool 'ju\\st'" '%s\n' "ju\\st 1.59.0 $t_tl $t_h1"
t_bad load_does_not_treat_backslash_space_as_an_escape "1: unknown tool 'just\\'" '%s\n' "just\\ 1.59.0 $t_tl $t_h1"

t_bad load_rejects_an_unknown_triple "1: unknown triple 'x86_64-unknown-linux-musl'" '%s\n' "just 1.59.0 x86_64-unknown-linux-musl $t_h1"
t_bad load_rejects_a_triple_in_the_wrong_case "1: unknown triple 'X86_64-unknown-linux-gnu'" '%s\n' "just 1.59.0 X86_64-unknown-linux-gnu $t_h1"
t_bad load_rejects_a_triple_prefix "1: unknown triple 'x86_64-unknown-linux'" '%s\n' "just 1.59.0 x86_64-unknown-linux $t_h1"
t_bad load_rejects_a_star_triple "1: unknown triple '*'" '%s\n' "just 1.59.0 * $t_h1"
t_bad load_keeps_a_tab_inside_the_triple_field "1: unknown triple '$t_tl$t_tab'" 'just 1.59.0 %s\t %s\n' "$t_tl" "$t_h1"

t_bad load_rejects_a_v_prefixed_version "1: bad version 'v1.59.0'" '%s\n' "just v1.59.0 $t_tl $t_h1"
t_bad load_rejects_a_version_with_a_suffix "1: bad version '1.59.0-rc1'" '%s\n' "just 1.59.0-rc1 $t_tl $t_h1"
t_bad load_rejects_a_two_part_version "1: bad version '1.59'" '%s\n' "just 1.59 $t_tl $t_h1"
t_bad load_rejects_a_four_part_version "1: bad version '1.59.0.1'" '%s\n' "just 1.59.0.1 $t_tl $t_h1"
t_bad load_rejects_an_empty_version_part "1: bad version '1..0'" '%s\n' "just 1..0 $t_tl $t_h1"
t_bad load_rejects_a_non_digit_version_part "1: bad version '1.59.x'" '%s\n' "just 1.59.x $t_tl $t_h1"
t_bad load_rejects_a_version_with_a_leading_dot "1: bad version '.59.0'" '%s\n' "just .59.0 $t_tl $t_h1"
t_bad load_rejects_a_version_with_a_trailing_dot "1: bad version '1.59.'" '%s\n' "just 1.59. $t_tl $t_h1"
t_bad load_rejects_a_version_with_a_letter_after_the_patch "1: bad version '1.59.0a'" '%s\n' "just 1.59.0a $t_tl $t_h1"
t_bad load_rejects_a_single_number_version "1: bad version '1'" '%s\n' "just 1 $t_tl $t_h1"
t_bad load_rejects_a_star_version "1: bad version '*'" '%s\n' "just * $t_tl $t_h1"
t_bad load_rejects_a_dots_only_version "1: bad version '..'" '%s\n' "just .. $t_tl $t_h1"
t_bad load_keeps_a_backslash_in_the_version_field "1: bad version '1.\\59.0'" '%s\n' "just 1.\\59.0 $t_tl $t_h1"
t_bad load_keeps_a_tab_inside_the_version_field "1: bad version '1.59.0$t_tab'" 'just 1.59.0\t %s %s\n' "$t_tl" "$t_h1"

t_bad load_rejects_a_63_character_sha256 '1: bad sha256' '%s\n' "just 1.59.0 $t_tl ${t_h1%?}"
t_bad load_rejects_a_65_character_sha256 '1: bad sha256' '%s\n' "just 1.59.0 $t_tl ${t_h1}0"
t_bad load_rejects_a_sha256_with_one_uppercase_digit '1: bad sha256' '%s\n' "just 1.59.0 $t_tl ${t_h1%?}F"
t_bad load_rejects_an_all_uppercase_sha256 '1: bad sha256' '%s\n' "just 1.59.0 $t_tl $t_upper"
t_bad load_rejects_a_sha256_with_a_non_hex_letter '1: bad sha256' '%s\n' "just 1.59.0 $t_tl ${t_h1%?}g"
t_bad load_rejects_a_short_sha256 '1: bad sha256' '%s\n' "just 1.59.0 $t_tl abc"
t_bad load_rejects_a_crlf_line_by_sha256 '1: bad sha256' 'just 1.59.0 %s %s\r\n' "$t_tl" "$t_h1"
t_bad load_rejects_a_crlf_file_at_its_first_line '1: bad sha256' '%s\r\n%s\r\n' "just 1.59.0 $t_tl $t_h1" "shfmt 3.15.0 $t_tm $t_h3"
t_bad load_rejects_a_crlf_ending_on_the_second_line_only '2: bad sha256' '%s\n%s\r\n' "just 1.59.0 $t_tl $t_h1" "shfmt 3.15.0 $t_tm $t_h3"
t_bad load_keeps_a_tab_inside_the_sha256_field '1: bad sha256' 'just 1.59.0 %s %s\t\n' "$t_tl" "$t_h1"
t_bad load_does_not_join_a_line_ending_in_backslash '1: bad sha256' '%s\\\n%s\n' "just 1.59.0 $t_tl $t_h1" "shfmt 3.15.0 $t_tm $t_h3"

t_bad load_rejects_a_duplicate_pair_with_other_values "2: duplicate pin for just $t_tl" '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.58.2 $t_tl $t_h2"
t_bad load_rejects_two_identical_lines "2: duplicate pin for just $t_tl" '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.59.0 $t_tl $t_h1"
t_bad load_rejects_a_non_adjacent_duplicate "3: duplicate pin for shfmt $t_tm" '%s\n' "shfmt 3.15.0 $t_tm $t_h3" "just 1.59.0 $t_tl $t_h1" "shfmt 3.14.0 $t_tm $t_h4"
t_bad load_rejects_a_duplicate_that_differs_only_in_spacing "2: duplicate pin for just $t_tl" '%s\n' "just 1.59.0 $t_tl $t_h1" "  just   1.59.0  $t_tl  $t_h1  "
t_bad load_reports_the_first_of_several_duplicates "2: duplicate pin for just $t_tl" '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.59.0 $t_tl $t_h1" "just 1.59.0 $t_tl $t_h1"

t_bad order_field_count_before_tool '1: expected 4 fields' '%s\n' "bogus 1.59.0 $t_tl $t_h1 extra"
t_bad order_tool_before_triple "1: unknown tool 'bogus'" '%s\n' "bogus 1.59.0 bogus-triple $t_h1"
t_bad order_tool_before_version_and_sha256 "1: unknown tool 'bogus'" '%s\n' "bogus v1 $t_tl xyz"
t_bad order_triple_before_version "1: unknown triple 'bogus-triple'" '%s\n' "just v1 bogus-triple $t_h1"
t_bad order_triple_before_sha256 "1: unknown triple 'bogus-triple'" '%s\n' "just 1.59.0 bogus-triple xyz"
t_bad order_version_before_sha256 "1: bad version 'v1'" '%s\n' "just v1 $t_tl xyz"
t_bad order_sha256_before_duplicate '2: bad sha256' '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.59.0 $t_tl xyz"
t_bad order_version_before_duplicate "2: bad version '1.59'" '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.59 $t_tl $t_h1"

t_bad first_bad_line_wins_over_a_later_field_count_error "2: bad version '1.59'" '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.59 $t_tl $t_h1" "x"
t_bad first_bad_line_wins_when_line_one_is_bad '1: expected 4 fields' '%s\n' "just 1.59.0 $t_tl $t_h1 extra" "just 1.59.0 $t_tl abc"
t_bad first_bad_line_wins_for_a_duplicate_before_a_bad_line "2: duplicate pin for just $t_tl" '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.58.2 $t_tl $t_h2" "cargo 1.0.0 $t_tl $t_h3"
t_bad load_counts_lines_from_one "4: unknown tool 'cargo'" '%s\n' "just 1.59.0 $t_tl $t_h1" "just 1.59.0 $t_tw $t_h2" "shfmt 3.15.0 $t_tm $t_h3" "cargo 1.0.0 $t_tl $t_h4"
t_bad load_checks_a_last_line_without_final_newline '2: expected 4 fields' '%s\n%s' "just 1.59.0 $t_tl $t_h1" 'foo'
t_bad load_checks_a_bad_tool_on_a_last_line_without_final_newline "2: unknown tool 'cargo'" '%s\n%s' "just 1.59.0 $t_tl $t_h1" "cargo 1.0.0 $t_tl $t_h2"
t_bad load_checks_a_duplicate_on_a_last_line_without_final_newline "2: duplicate pin for just $t_tl" '%s\n%s' "just 1.59.0 $t_tl $t_h1" "just 1.59.0 $t_tl $t_h1"

printf '%s cases: %s passed, %s failed, %s skipped\n' "$t_total" "$t_passn" "$t_failn" "$t_skipn"
if [ "$t_failn" -ne 0 ]; then
	exit 1
fi
exit 0
