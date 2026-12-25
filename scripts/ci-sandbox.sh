set -eu

sandbox_fail() {
	printf 'ci-sandbox: %s\n' "$1" >&2
	exit 1
}

sandbox_system=
while IFS= read -r sandbox_line; do
	case $sandbox_line in
	VERSION_ID=*) sandbox_system=${sandbox_line#VERSION_ID=} ;;
	*) ;;
	esac
done </etc/os-release
[ "$sandbox_system" = '"26.04"' ] || sandbox_fail "these steps are for Ubuntu 26.04, not $sandbox_system"

sudo apt-get update
sudo apt-get install -y bubblewrap
dpkg-query -W apparmor bubblewrap

sandbox_restriction=
read -r sandbox_restriction </proc/sys/kernel/apparmor_restrict_unprivileged_userns ||
	sandbox_fail 'cannot read the restriction on user namespaces'
[ "$sandbox_restriction" = 1 ] || sandbox_fail 'the restriction on user namespaces is off'
[ -f /etc/apparmor.d/bwrap-userns-restrict ] ||
	sandbox_fail 'the package apparmor brought no profile for bwrap'
if /usr/bin/unshare --user --map-current-user /usr/bin/true; then
	sandbox_fail 'an ordinary program can make a user namespace'
fi
/usr/bin/bwrap --unshare-user --unshare-pid --unshare-net --as-pid-1 --die-with-parent --cap-drop ALL --bind / / --dev /dev --proc /proc -- /usr/bin/true ||
	sandbox_fail 'bwrap cannot start a sandbox'
printf 'ci-sandbox: ok\n'
