set -eu
exec perl -e '
	my $child = fork();
	defined $child or exit 125;
	if (!$child) {
		setpgrp(0, 0) or exit 125;
		exec { $ARGV[0] } @ARGV;
		exit 127;
	}
	setpgrp($child, $child);
	$SIG{$_} = sub { kill "KILL", -$child } for qw(ALRM HUP INT TERM);
	alarm 600;
	waitpid($child, 0) == $child or exit 125;
	exit($? & 127 ? 128 + ($? & 127) : $? >> 8);
' "$@"
