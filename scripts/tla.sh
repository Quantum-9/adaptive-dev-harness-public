set -eu
LC_ALL=C
export LC_ALL

if [ $# -ne 0 ]; then
	printf 'tla: expected no arguments\n' >&2
	exit 2
fi

tla_log=

tla_fail() {
	printf 'FAIL tla: %s\n' "$1" >&2
	if [ -n "$tla_log" ]; then
		printf 'last 40 lines of %s:\n' "$tla_log" >&2
		tail -n 40 "$tla_log" >&2
	fi
	exit 1
}

set -- tests/tla/*.tla
[ -f "$1" ] || tla_fail 'no models'
sh "${0%/*}/proof-tools.sh" tlc
. "${0%/*}/pins.sh"
. "${0%/*}/proof-lib.sh"
pins_load .config/pins.txt
proof_os=$(uname -s)
proof_arch=$(uname -m)
proof_triple=$(proof_platform "$proof_os-$proof_arch")
tla_root=$(pwd -P)
tla_tools=$(CDPATH='' cd -- target/proof-tools && pwd -P)
tla_version=$(pins_version tlc "$proof_triple")
tla_jre=$(pins_version temurin-jre "$proof_triple")
tla_java=$tla_tools/temurin-jre-$tla_jre/bin/java
[ "$proof_triple" != aarch64-apple-darwin ] || tla_java=$tla_tools/temurin-jre-$tla_jre/Contents/Home/bin/java
mkdir -p target/tla
tla_run=$(mktemp -d "$PWD/target/tla/run.XXXXXXXXXX")
cp tests/tla/* "$tla_run/"
cd "$tla_run"

tla_config() {
	awk '
		function name(word) { return word ~ /^[A-Za-z][A-Za-z0-9_]*$/ && !(word in keyword) }
		function plain(word) { return name(word) || word ~ /^[0-9]+$/ || word ~ /^"[A-Za-z0-9 _-]*"$/ }
		function trim(text) { sub(/^[ \t]+/, "", text); sub(/[ \t]+$/, "", text); return text }
		function value(text, count, part, i, all) {
			if (text !~ /^\{.*\}$/) return plain(text) ? text : ""
			count = split(substr(text, 2, length(text) - 2), part, ",")
			for (i = 1; i <= count; i++) {
				part[i] = trim(part[i])
				if (!plain(part[i])) return ""
				all = all (i > 1 ? ", " : "") part[i]
			}
			return "{" all "}"
		}
		BEGIN {
			split("CONSTANT CONSTANTS CONSTRAINT CONSTRAINTS ACTION_CONSTRAINT ACTION_CONSTRAINTS INVARIANT INVARIANTS INIT NEXT VIEW SYMMETRY SPECIFICATION PROPERTY PROPERTIES TYPE TYPE_CONSTRAINT CHECK_DEADLOCK", word, " ")
			for (i in word) keyword[word[i]] = 1
		}
		{ sub(/\r$/, "") }
		/^[ \t]*$/ { next }
		$1 == "CONSTANT" {
			split_at = index($0, "=")
			left = trim(substr($0, 1, split_at - 1))
			sub(/^CONSTANT[ \t]+/, "", left)
			right = value(trim(substr($0, split_at + 1)))
			if (!split_at || !name(left) || right == "") bad = 1
			print "CONSTANT", left, right
			next
		}
		$1 !~ /^(SPECIFICATION|INVARIANT|PROPERTY)$/ || NF != 2 || !name($2) { bad = 1 }
		$1 == "SPECIFICATION" { count++ }
		$1 != "SPECIFICATION" && seen[$2]++ { bad = 1 }
		{ print $1, $2 }
		END { if (bad || count != 1) print "bad" }
	' "$1" >"$tla_run/$2"
	! grep -qx bad "$tla_run/$2" || tla_fail "$1 has an unreadable line"
	tla_names=$(awk '/^(INVARIANT|PROPERTY) / { printf " %s:%s", $1, $2 }' "$tla_run/$2")
	[ -n "$tla_names" ] || tla_fail "$1 names no property"
	grep '^[SC]' "$tla_run/$2" >"$tla_run/$2.fixed"
}

tla_map() {
	tla_limits=
	tla_said=' '
	tla_actions=' '
	tla_outside=
	while read -r tla_word tla_name tla_file tla_rest || [ -n "$tla_word" ]; do
		case $tla_word:$tla_name in
		limits:*) ;;
		*: | *:*[!A-Za-z0-9_]*) tla_fail "$1 has an unreadable line" ;;
		*) ;;
		esac
		case $tla_word in
		limits)
			[ -n "$tla_name" ] && [ -z "$tla_limits" ] || tla_fail "$1 has an unreadable line"
			tla_limits="$tla_name $tla_file $tla_rest"
			;;
		property)
			case "$tla_names $tla_said" in
			*" $tla_name "*) tla_fail "$1 names $tla_name twice" ;;
			*":$tla_name "*) ;;
			*) tla_fail "$1 names $tla_name, which $2 does not check" ;;
			esac
			tla_found=$(cd "$tla_root" && proof_quoted "$tla_file" "$tla_rest")
			[ "$tla_found" = yes ] || tla_fail "the rule of $tla_name is not in $tla_file"
			tla_said="$tla_said$tla_name "
			;;
		action)
			case $tla_actions in
			*" $tla_name "*) tla_fail "$1 names $tla_name twice" ;;
			*) ;;
			esac
			case $tla_file in
			*..*) tla_fail "$tla_name is not in $tla_file" ;;
			crates/*.rs | tests/*.rs) ;;
			*) tla_fail "$tla_name is not in $tla_file" ;;
			esac
			case $tla_rest in
			'' | *[!A-Za-z0-9_]*) tla_fail "$1 has an unreadable line" ;;
			*) ;;
			esac
			grep -Eqs "(^|[^A-Za-z0-9_])fn $tla_rest([^A-Za-z0-9_]|\$)" "$tla_root/$tla_file" || tla_fail "$tla_file has no function $tla_rest"
			tla_actions="$tla_actions$tla_name "
			;;
		outside)
			case $tla_actions in
			*" $tla_name "*) tla_fail "$1 names $tla_name twice" ;;
			*) ;;
			esac
			[ -n "$tla_file" ] || tla_fail "$1 has an unreadable line"
			tla_actions="$tla_actions$tla_name "
			tla_outside="$tla_outside $tla_name"
			;;
		*) tla_fail "$1 has an unreadable line" ;;
		esac
	done <"$1"
	[ -n "$tla_limits" ] || tla_fail "$1 states no limits"
	for tla_item in $tla_names; do
		case $tla_said in
		*" ${tla_item#*:} "*) ;;
		*) tla_fail "$1 gives no rule for ${tla_item#*:}" ;;
		esac
	done
}

tla_happened() {
	awk '
		/^The coverage statistics at / { split("", total); next }
		/^<[A-Za-z0-9_]+ line .* of module .*>: [0-9]+:[0-9]+$/ {
			name = substr($1, 2)
			count = $NF
			sub(/^.*:/, "", count)
			if (!(name in total) || count + 0 < total[name]) total[name] = count + 0
		}
		END { for (name in total) if (name != "Init") print name, total[name] }
	' "$tla_log" >"$1.actions"
	tla_count=0
	while read -r tla_name tla_total; do
		case $tla_actions in
		*" $tla_name "*) ;;
		*) tla_fail "$1.map does not say which code does $tla_name" ;;
		esac
		[ "$tla_total" -gt 0 ] || tla_fail "$tla_name of $1 never happens"
		tla_count=$((tla_count + 1))
	done <"$1.actions"
	[ "$tla_count" -gt 0 ] || tla_fail "$1 has no action"
	for tla_name in $tla_actions; do
		grep -q "^$tla_name " "$1.actions" || tla_fail "$1.map names $tla_name, which is no action of $1"
	done
	tla_states=$(sed -n 's/^[0-9]* states generated, \([0-9]*\) distinct states found, 0 states left on queue\.$/\1/p' "$tla_log")
	[ -n "$tla_states" ] || tla_fail "cannot read the state count of $1"
}

tla_call() {
	tla_log=$tla_run/${1%.cfg}.log
	tla_status=0
	(
		unset JAVA_TOOL_OPTIONS JDK_JAVA_OPTIONS _JAVA_OPTIONS CLASSPATH MSYS_NO_PATHCONV MSYS2_ARG_CONV_EXCL
		exec sh "$tla_root/scripts/proof-limit.sh" "$tla_java" -XX:+UseParallelGC -cp "$tla_tools/tlc-$tla_version/tla2tools.jar" \
			tlc2.TLC -workers 1 -coverage 1 -config "$1" -metadir "$tla_run/${1%.cfg}.states" "$2.tla"
	) >"$tla_run/raw.log" 2>&1 || tla_status=$?
	tr -d '\r' <"$tla_run/raw.log" >"$tla_log"
}

tla_models=0
tla_bugs=0
tla_known=' '
for tla_file in *.tla; do
	tla_model=${tla_file%.tla}
	tla_log=
	[ -f "$tla_model.cfg" ] || tla_fail "$tla_model has no configuration"
	[ -f "$tla_model.map" ] || tla_fail "$tla_model has no map"
	tla_config "$tla_model.cfg" design
	tla_checked=$tla_names
	tla_map "$tla_model.map" "$tla_model.cfg"
	tla_known="$tla_known$tla_model.cfg "
	tla_call "$tla_model.cfg" "$tla_model"
	if [ "$tla_status" -ne 0 ] || ! grep -qx 'Model checking completed\. No error has been found\.' "$tla_log"; then
		tla_fail "$tla_model did not pass (exit $tla_status)"
	fi
	tla_happened "$tla_model"
	printf '%s: %s distinct states, %s actions happened. Not done by the code:%s. Limits: %s\n' "$tla_model" "$tla_states" "$tla_count" "${tla_outside:- none}" "$tla_limits" >>"$tla_run/report"
	tla_models=$((tla_models + 1))
	for tla_item in $tla_checked; do
		tla_property=${tla_item#*:}
		tla_config=$tla_model.$tla_property.planted.cfg
		tla_log=
		[ -f "$tla_config" ] || tla_fail "$tla_property of $tla_model has no planted bug"
		tla_config "$tla_config" planted
		[ "$tla_names" = " $tla_item" ] || tla_fail "$tla_config must name only $tla_property"
		tla_change=$(awk '
			NR == FNR { line[NR] = $0; word[NR] = $1 " " $2; last = NR; next }
			$0 != line[FNR] { n += ($1 == "CONSTANT" && $1 " " $2 == word[FNR]) ? 1 : 9 }
			END { print (FNR == last) ? n + 0 : 9 }
		' "$tla_run/design.fixed" "$tla_run/planted.fixed")
		[ "$tla_change" -eq 1 ] || tla_fail "$tla_config must differ from $tla_model.cfg in one CONSTANT line"
		tla_known="$tla_known$tla_config "
		tla_call "$tla_config" "$tla_model"
		case $tla_item in
		INVARIANT:*) tla_want=12 tla_text="Error: Invariant $tla_property is violated" ;;
		*) tla_want=13 tla_text='Error: Temporal properties were violated.' ;;
		esac
		if [ "$tla_status" -ne "$tla_want" ] || ! grep -qF "$tla_text" "$tla_log"; then
			tla_fail "$tla_property of $tla_model did not catch its planted bug (exit $tla_status)"
		fi
		tla_bugs=$((tla_bugs + 1))
	done
done

tla_log=
for tla_file in *.map; do
	[ -f "${tla_file%.map}.tla" ] || tla_fail "$tla_file has no model"
done
for tla_file in *.cfg; do
	case $tla_known in
	*" $tla_file "*) ;;
	*) tla_fail "$tla_file has no model or property" ;;
	esac
done
cat "$tla_run/report"
printf 'pass tla: %s models, %s planted bugs caught\n' "$tla_models" "$tla_bugs"
