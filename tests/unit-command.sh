# Run with bash and the absolute path of the packaged unit-command.
set -eu
worker=$1
sandbox=$(mktemp -d); trap 'rm -rf "$sandbox"' EXIT
cd "$sandbox"
export PATH="$PWD:$PATH" XDG_RUNTIME_DIR="$PWD" DBUS_SESSION_BUS_ADDRESS="unix:path=$PWD/no-bus"
{ echo "#!$(command -v bash)"; cat <<'STUB'
set -eu
[[ $1 == --user && $3 == wallpaper-studio-bind.service ]]
if [[ $2 == start ]]; then
  echo entered >entered
  read -r -t 10 _ <gate
fi
echo "$2" >>operations
STUB
} >systemctl; chmod +x systemctl
mkfifo entered gate
exec 3<>entered 4<>gate
printf start >intent; "$worker" "$PWD/intent" start & start=$!
read -r -t 10 _ <&3  # the operation hasn't taken effect yet
if flock -n intent.lock true; then echo 'manager start was not serialized' >&2; exit 1; fi
printf stop >intent; "$worker" "$PWD/intent" stop & stop=$!
echo continue >&4; wait "$start"; wait "$stop"
# An obsolete process can even be scheduled after Stop has fully returned.
"$worker" "$PWD/intent" start
[[ $(cat operations) == $'start\nstop' ]]
echo 'delayed manager operation completed in start/stop order; stale worker did not restart unit'
