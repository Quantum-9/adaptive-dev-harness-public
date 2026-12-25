set -eu
LC_ALL=C
export LC_ALL

suite=$(CDPATH='' cd "$(dirname "$0")" && pwd -P)/linux_sandbox
system=$(uname -s)
if [ "$system" != Linux ]; then
	printf '%s\n' 'not judged on this system: linux sandbox'
	exit 0
fi

ordinary='t2_command engine
t2_inactivity engine
t2_wall engine
t2_command inner
t2_wall inner
t2_command reference
t2_wall reference
t3_hidden_child engine
t3_hidden_child inner
t4_exit_0 engine
t4_exit_1 engine
t4_exit_101 engine
t4_exit_137 engine
t4_signal_9 engine
t4_signal_6 engine
t4_control_files engine
t4_descriptors engine
t4_descriptors inner
t4_descriptors reference
t4_replaced_harness engine
t5_user_copy harness
t5_crashed_claim harness
t5_wrapper_a harness
t5_wrapper_b harness
t5_wrapper_c harness
t5_wrapper_d harness
t5_wrapper_e harness
t5_wrapper_f harness
t5_wrapper_g harness
t5_wrapper_h harness
t5_wrapper_i harness
t6_no_network_no_bus engine
t6_no_network_no_bus inner
t6_no_network_no_bus reference
t7_links_in_worktree engine
t7_links_in_home engine
t7_links_in_tmp engine
t7_links_in_tmp inner
t7_links_in_tmp reference
t8_nested_empty_cover harness
t8_nested_false_cover harness
t10_planted_settings inner
t10_planted_settings reference
t10_planted_home inner
t10_planted_home reference
t10_changed_file inner
t10_changed_file reference
t10_encoded_file inner
t10_encoded_file reference
t10_refreshed_index inner
t10_refreshed_index reference'
disposable='t5_script_unchanged harness
t5_script_missing harness
t5_script_user harness
t5_script_setuid harness
t5_script_writable harness'

restriction_file=/proc/sys/kernel/apparmor_restrict_unprivileged_userns
expected=$ordinary
selected=' '
skip_value=no
for argument in "$@"; do
	if [ "$skip_value" = yes ]; then
		skip_value=no
		continue
	fi
	case $argument in
	--disposable)
		expected=$disposable
		restriction=0
		if [ -f "$restriction_file" ]; then restriction=$(cat "$restriction_file"); fi
		if [ "$restriction" = 1 ]; then
			expected="$expected
t5_script_profile harness"
		fi
		;;
	--restriction) skip_value=yes ;;
	-*)
		printf 'linux_sandbox: unknown option %s\n' "$argument" >&2
		exit 2
		;;
	*) selected="$selected$argument " ;;
	esac
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkfifo "$work/lines"
tee "$work/output" <"$work/lines" &
status=0
python3 "$suite/driver.py" "$@" >"$work/lines" || status=$?
wait "$!" || status=1

printf '%s\n' "$expected" >"$work/expected"
judged=0
while IFS= read -r name; do
	case $selected in
	' ' | *" ${name%% *} "*) ;;
	*) continue ;;
	esac
	lines=$(awk -v start="$name: " 'index($0, start) == 1 { count++ } END { print count + 0 }' "$work/output")
	judged=$((judged + 1))
	if [ "$lines" -ne 1 ]; then
		printf '%s: fail: %s lines instead of one\n' "$name" "$lines"
		status=1
	fi
done <"$work/expected"
if [ "$judged" -eq 0 ]; then
	printf '%s\n' 'linux_sandbox: no such case' >&2
	status=1
fi
printf 'linux_sandbox: %s cases, exit %s\n' "$judged" "$status"
exit "$status"
