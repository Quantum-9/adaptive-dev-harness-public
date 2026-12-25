set -eu
LC_ALL=C
export LC_ALL

bwrap=/usr/bin/bwrap
profile=/etc/apparmor.d/bwrap-userns-restrict

fixture() {
	printf 'fixture: %s\n' "$*" >&2
	exit 90
}

[ "$#" -ge 4 ] || fixture 'expected STATE UID GID PROGRAM'
state=$1
user=$2
group=$3
shift 3

as_user() {
	setpriv --reuid "$user" --regid "$group" --init-groups "$@"
}

if [ "$state" = profile ]; then
	[ -f "$profile" ] || fixture "no $profile"
	trap 'apparmor_parser -r "$profile" || printf "%s\n" "fixture: the profile is not loaded again" >&2' EXIT
	trap 'exit 90' HUP INT TERM
	apparmor_parser -R "$profile" || fixture 'cannot unload the profile'
	set +e
	as_user "$@"
	status=$?
	set -e
	exit "$status"
fi

mount -t tmpfs tmpfs /mnt || fixture 'cannot mount a tmpfs'
mkdir /mnt/upper /mnt/work || fixture 'cannot make the layers'
mount -t overlay overlay -o lowerdir=/usr/bin,upperdir=/mnt/upper,workdir=/mnt/work /usr/bin ||
	fixture 'cannot mount the overlay'
umount -l /mnt || fixture 'cannot hide the layers'
case $state in
unchanged) ;;
missing) rm -- "$bwrap" || fixture 'cannot remove the copy' ;;
user) chown "$user" "$bwrap" || fixture 'cannot change the owner' ;;
setuid) chmod u+s "$bwrap" || fixture 'cannot set the setuid bit' ;;
writable) chmod o+w "$bwrap" || fixture 'cannot change the mode' ;;
*) fixture "unknown state $state" ;;
esac
set +e
as_user "$@"
status=$?
set -e
exit "$status"
