set -eu
LC_ALL=C
export LC_ALL

unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_CONFIG GIT_CONFIG_COUNT GIT_CONFIG_PARAMETERS GIT_DIR GIT_GRAFT_FILE GIT_IMPLICIT_WORK_TREE GIT_INDEX_FILE GIT_NO_REPLACE_OBJECTS GIT_OBJECT_DIRECTORY GIT_PREFIX GIT_REPLACE_REF_BASE GIT_SHALLOW_FILE GIT_WORK_TREE

bs_root=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)
bs_script=$bs_root/scripts/bisect.sh

bs_failed=0
bs_tmp=
bs_cleanup() {
	rm -rf -- ${bs_tmp:+"$bs_tmp"}
}
trap bs_cleanup EXIT
bs_tmp=$(mktemp -d)
HOME=$bs_tmp/home
XDG_CONFIG_HOME=$bs_tmp/xdg
mkdir "$HOME" "$XDG_CONFIG_HOME"
export HOME XDG_CONFIG_HOME

: >"$bs_tmp/gitconfig"
GIT_CONFIG_GLOBAL=$bs_tmp/gitconfig
GIT_CONFIG_NOSYSTEM=1
GIT_AUTHOR_NAME=fixture
GIT_AUTHOR_EMAIL=fixture@example.invalid
GIT_COMMITTER_NAME=fixture
GIT_COMMITTER_EMAIL=fixture@example.invalid
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL

bs_case=
bs_why=
bs_dir=
bs_last=
bs_status=0

bs_start() {
	bs_case=$1
	bs_why=
}

bs_note() {
	if [ -z "$bs_why" ]; then
		bs_why=$1
	fi
}

bs_finish() {
	if [ -z "$bs_why" ]; then
		printf 'ok %s\n' "$bs_case"
	else
		printf 'FAIL %s: %s\n' "$bs_case" "$bs_why"
		bs_failed=$((bs_failed + 1))
	fi
}

bs_repo() {
	bs_dir=$bs_tmp/$1
	mkdir -p "$bs_dir"
	git -C "$bs_dir" init -q --template=
	git -C "$bs_dir" symbolic-ref HEAD refs/heads/main
	git -C "$bs_dir" config --local core.autocrlf false
}

bs_commit() {
	printf '%s\n' "$1" >"$bs_dir/state"
	printf '%s\n' "$2" >"$bs_tmp/message"
	git -C "$bs_dir" add -A
	git -C "$bs_dir" -c commit.gpgsign=false commit ${3:+"$3"} -q --allow-empty --cleanup=verbatim -F "$bs_tmp/message"
	bs_last=$(git -C "$bs_dir" rev-parse HEAD)
}

bs_run() {
	if (cd "$bs_dir" && sh "$bs_script" "$@") >"$bs_tmp/out" 2>"$bs_tmp/err"; then
		bs_status=0
	else
		bs_status=$?
	fi
}

bs_start bisect_step_skips_a_marked_commit
bs_repo step_marked
bs_commit good 'Add a red test

Red: pkg::suite fails_first
Why: the stub must fail it.'
bs_run step sh -c 'printf ran >"$1"' sh "$bs_tmp/step-ran"
if [ "$bs_status" -ne 125 ]; then
	bs_note "marked commit: exit $bs_status, expected 125"
elif [ -e "$bs_tmp/step-ran" ]; then
	bs_note 'the command ran on a marked commit'
fi
bs_commit good 'Add a malformed marker

Red: smoke
Why: any line starting with the marker skips.'
bs_run step sh -c 'exit 0'
if [ "$bs_status" -ne 125 ]; then
	bs_note "malformed marker: exit $bs_status, expected 125"
fi
bs_index=0
for bs_message in 'Mention the marker mid-line

Why: a line with Red: pkg::suite x inside is not a marker.' 'Indent the marker

 Red: pkg::suite indented
Why: an indented marker does not start the line.' 'Omit the marker space

Red:pkg::suite tight
Why: the marker needs its space.'; do
	bs_index=$((bs_index + 1))
	bs_commit good "$bs_message"
	rm -f "$bs_tmp/step-ran"
	bs_run step sh -c 'printf ran >"$1"; exit 0' sh "$bs_tmp/step-ran"
	if [ "$bs_status" -ne 0 ]; then
		bs_note "unmarked message $bs_index: exit $bs_status, expected 0"
	elif [ ! -e "$bs_tmp/step-ran" ]; then
		bs_note "unmarked message $bs_index: the command did not run"
	fi
done
bs_finish

bs_start bisect_step_passes_the_command_status_through
bs_repo step_status
bs_commit good 'Change nothing

Why: an unmarked commit runs the command.'
for bs_code in 0 1 3 125 127; do
	bs_run step sh -c 'exit "$1"' sh "$bs_code"
	if [ "$bs_status" -ne "$bs_code" ]; then
		bs_note "command exit $bs_code became $bs_status"
	fi
done
bs_run step sh -c '[ "$#" -eq 3 ] && [ "$1" = "a b" ] && [ "$2" = "" ] && [ "$3" = "*" ]' sh 'a b' '' '*'
if [ "$bs_status" -ne 0 ]; then
	bs_note "arguments were not passed unchanged (exit $bs_status)"
fi
bs_run step sh -c 'printf "%s\n" "$1"' sh 'out put'
if [ "$bs_status" -ne 0 ]; then
	bs_note "printing command: exit $bs_status"
elif ! grep -Fxq 'out put' "$bs_tmp/out"; then
	bs_note 'the command output did not reach stdout'
fi
bs_finish

bs_build_history() {
	bs_repo "$1"
	bs_commit good 'Start

Why: the known good point.'
	bs_good=$bs_last
	bs_commit good 'Add an unrelated change

Why: history needs some length.'
	bs_commit bad 'Add a red test

Red: pkg::suite fails_first
Why: the stub must fail it.'
	bs_red=$bs_last
	if [ -n "$2" ]; then
		mkdir -p "$bs_dir/scripts"
		cp "$bs_script" "$bs_dir/scripts/bisect.sh"
		if [ -f "$bs_root/scripts/git-env.sh" ]; then
			cp "$bs_root/scripts/git-env.sh" "$bs_dir/scripts/git-env.sh"
		fi
	fi
	bs_commit good 'Implement it

Why: the red test now passes.'
	bs_commit bad 'Regress

Why: this change breaks the behaviour.'
	bs_regression=$bs_last
	bs_commit bad 'Change something later

Why: the regression is still present.'
	bs_bad=$bs_last
}

bs_check_bisect() {
	if ! cat "$bs_tmp/out" "$bs_tmp/err" >"$bs_tmp/both"; then
		bs_note 'cannot read the output'
	elif [ "$bs_status" -ne 0 ]; then
		bs_note "run: exit $bs_status, expected 0"
	elif ! grep -Fq -e "$bs_regression is the first bad commit" -e "$bs_regression is the first 'bad' commit" "$bs_tmp/both"; then
		bs_note 'the output does not name the regression as the first bad commit'
	elif grep -Fq -e "$bs_red is the first bad commit" -e "$bs_red is the first 'bad' commit" "$bs_tmp/both"; then
		bs_note 'the output names the red commit'
	elif ! git -C "$bs_dir" bisect log >"$bs_tmp/log" 2>&1; then
		bs_note 'the bisect session was not left for inspection'
	elif grep -Fq "git bisect bad $bs_red" "$bs_tmp/log"; then
		bs_note 'the red commit was marked bad'
	fi
	if ! git -C "$bs_dir" bisect reset >"$bs_tmp/reset" 2>&1; then
		bs_note 'git bisect reset failed'
	fi
}

bs_start bisect_run_finds_the_first_bad_commit_past_a_red_one
bs_build_history run_history ''
bs_run run "$bs_good" "$bs_bad" grep -qx good state
bs_check_bisect
bs_finish

bs_start bisect_run_works_on_commits_older_than_the_script
bs_build_history run_older yes
if (cd "$bs_dir" && sh "$bs_dir/scripts/bisect.sh" run "$bs_good" "$bs_bad" grep -qx good state) >"$bs_tmp/out" 2>"$bs_tmp/err"; then
	bs_status=0
else
	bs_status=$?
fi
bs_check_bisect
bs_finish

bs_start usage_errors_exit_2
bs_repo usage
bs_commit good 'Start

Why: usage needs a repository.'
for bs_usage in none bogus step run_short run_no_cmd; do
	case $bs_usage in
	none) bs_run ;;
	bogus) bs_run bogus true ;;
	step) bs_run step ;;
	run_short) bs_run run "$bs_last" ;;
	run_no_cmd) bs_run run "$bs_last" "$bs_last" ;;
	esac
	if [ "$bs_status" -ne 2 ]; then
		bs_note "$bs_usage: exit $bs_status, expected 2"
	elif ! grep -Fxq 'bisect: expected step CMD... or run GOOD BAD CMD...' "$bs_tmp/err"; then
		bs_note "$bs_usage: missing the usage line on stderr"
	fi
done
if git -C "$bs_dir" bisect log >/dev/null 2>&1; then
	bs_note 'a usage error started a bisect session'
fi
bs_finish

bs_plain_marker() {
	bs_found=no
	if (cd "$bs_dir" && git log -1 --format=%B HEAD) >"$bs_tmp/plain" 2>&1 && grep -q '^Red: ' "$bs_tmp/plain"; then
		bs_found=yes
	fi
	if [ "$bs_found" != "$2" ]; then
		bs_note "$1: a plain git log shows a marker: $bs_found, the fixture needs $2"
	fi
}

bs_step_reads() {
	bs_run step sh -c 'exit 3'
	if [ "$bs_status" -ne "$2" ]; then
		bs_note "$1: exit $bs_status, expected $2"
	fi
}

bs_start bisect_reads_the_marker_whatever_the_git_settings
bs_repo settings_other_plain
bs_commit good 'Change nothing

Why: another repository without a marker.'
bs_other_plain=$bs_dir
bs_repo settings_other_red
bs_commit good 'Add a red test

Red: pkg::suite elsewhere
Why: another repository with a marker.'
bs_other_red=$bs_dir
cat >"$bs_tmp/gpg" <<'FAKE'
#!/bin/sh
cat >/dev/null
case " $* " in
*" --verify "*)
	printf '[GNUPG:] GOODSIG 0 fixture\n'
	printf 'Red: pkg::suite printed_by_gpg\n' >&2
	;;
*)
	printf '[GNUPG:] SIG_CREATED \n' >&2
	printf '%s\n' '-----BEGIN PGP SIGNATURE-----' fixture '-----END PGP SIGNATURE-----'
	;;
esac
FAKE
chmod +x "$bs_tmp/gpg"
bs_gpg=$bs_tmp/gpg
if command -v cygpath >/dev/null 2>&1; then
	bs_gpg=$(cygpath -m "$bs_gpg")
fi
bs_repo settings
git -C "$bs_dir" config --local gpg.program "$bs_gpg"
bs_commit good 'Change nothing

Why: an ordinary signed commit.' -S
bs_plain=$bs_last
bs_commit good 'Add a red test

Red: pkg::suite fails_first
Why: a red signed commit.' -S
bs_red=$bs_last
for bs_setting in none log.showSignature=true i18n.logOutputEncoding=UTF-16 i18n.logOutputEncoding=IBM037 replaced GIT_DIR; do
	for bs_kind in plain red; do
		case $bs_kind in
		plain)
			bs_head=$bs_plain
			bs_twin=$bs_red
			bs_other=$bs_other_red
			bs_want=3
			bs_marker=no
			bs_fooled=yes
			;;
		red)
			bs_head=$bs_red
			bs_twin=$bs_plain
			bs_other=$bs_other_plain
			bs_want=125
			bs_marker=yes
			bs_fooled=no
			;;
		esac
		git -C "$bs_dir" checkout -q "$bs_head"
		case $bs_setting in
		none) ;;
		replaced) git -C "$bs_dir" replace "$bs_head" "$bs_twin" ;;
		GIT_DIR)
			GIT_DIR=$bs_other/.git
			export GIT_DIR
			;;
		*) git -C "$bs_dir" config --local "${bs_setting%%=*}" "${bs_setting#*=}" ;;
		esac
		case $bs_setting:$bs_kind in
		none:* | log.showSignature=*:red) bs_plain_marker "$bs_setting, $bs_kind commit" "$bs_marker" ;;
		log.showSignature=*:plain | replaced:* | GIT_DIR:*) bs_plain_marker "$bs_setting, $bs_kind commit" "$bs_fooled" ;;
		*=UTF-16:*) bs_plain_marker "$bs_setting, $bs_kind commit" no ;;
		esac
		bs_step_reads "$bs_setting, $bs_kind commit" "$bs_want"
		case $bs_setting in
		none) ;;
		replaced) git -C "$bs_dir" replace -d "$bs_head" >"$bs_tmp/replace" ;;
		GIT_DIR) unset GIT_DIR ;;
		*) git -C "$bs_dir" config --local --unset "${bs_setting%%=*}" ;;
		esac
	done
done
bs_finish

printf 'bisect: %s failed\n' "$bs_failed"
if [ "$bs_failed" -ne 0 ]; then
	exit 1
fi
