#!/bin/sh
# Starts Workshop on a Kindle from KUAL. The Kindle's own software stays in memory, paused,
# and gets the screen back when Workshop ends with File, Exit.

cd "$(dirname "$0")" || exit 1

# The status bar and the window manager would draw over Workshop, and the USB storage
# service would take the storage away from it when a cable is plugged in.
[ -f /etc/upstart/statusbar.conf ] && stop statusbar
lipc-set-prop com.lab126.pillow disableEnablePillow disable
killall -STOP awesome volumd

export XDG_CONFIG_HOME="$PWD/data"
# An empty file named "debug" next to this script makes the log list the input devices and
# every touch and button event.
[ -e debug ] && export WORKSHOP_EINK_LOG=1
./workshop --eink >>workshop.log 2>&1

killall -CONT awesome volumd
[ -f /etc/upstart/statusbar.conf ] && start statusbar
lipc-set-prop com.lab126.pillow disableEnablePillow enable
lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home
