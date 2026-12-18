#!/bin/sh
# Starts Workshop on a Kobo in place of the reader's own software (Nickel). Workshop ends with
# File, Exit or the power button; the reader then reboots, which is the dependable way to get
# Nickel back.

cd "$(dirname "$0")" || exit 1

VENDOR="nickel hindenburg sickel sickel-launcher fickel strickel fontickel adobehost foxitpdf iink fmon"

sync
killall -TERM $VENDOR 2>/dev/null
# Nickel does not always go when asked, and would draw over Workshop if it stayed.
for _ in 1 2 3 4 5; do
	pidof nickel >/dev/null || break
	sleep 1
done
killall -KILL $VENDOR 2>/dev/null

export XDG_CONFIG_HOME="$PWD/data"
# An empty file named "debug" next to this script makes the log list the input devices and
# every touch and button event.
[ -e debug ] && export WORKSHOP_EINK_LOG=1
./workshop --eink >>workshop.log 2>&1

sync
[ "$WORKSHOP_NO_REBOOT" ] || reboot
