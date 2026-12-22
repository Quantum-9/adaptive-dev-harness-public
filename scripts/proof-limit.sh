set -eu
if command -v timeout >/dev/null 2>&1; then
	exec timeout -s KILL 600 "$@"
fi
# EXTERNAL: https://ss64.com/mac/ macOS has no timeout command, and an alarm alone would leave the tool's own children running.
exec perl -e '
	my $child = fork();
	defined $child or exit 125;
	if (!$child) { setpgrp(0, 0); exec @ARGV; exit 127; }
	$SIG{ALRM} = sub { kill "KILL", -$child; exit 124; };
	alarm 600;
	waitpid $child, 0;
	exit($? & 127 ? 128 + ($? & 127) : $? >> 8);
' "$@"
