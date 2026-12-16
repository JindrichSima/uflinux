#!/bin/sh
# Disposable Alpine initramfs /init only. Exercise the same coldplug actions
# as udev-trigger, udev-settle and hwdrivers without touching the host.
[ "$$" = 1 ] || exit 1
export PATH=/sbin:/bin:/usr/sbin:/usr/bin
/bin/busybox --install -s
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mount -t tmpfs tmpfs /run
exec >/dev/console 2>&1
get_bootparam() { grep -qw "$1" /proc/cmdline; }
ebegin() { echo "$*"; }
ewarn() { echo "$*"; }
eend() { return "$1"; }
snapshot() {
    read -r elapsed _ </proc/uptime
    echo "PROBE $1 $elapsed"
    echo "MODULES $(cut -d' ' -f1 /proc/modules | sort | xargs)"
    printf 'DEVICES'
    for device in /dev/vd* /dev/dri/* /dev/input/event* /sys/class/net/*; do
        [ ! -e "$device" ] || printf ' %s' "$device"
    done
    printf '\n'
}
udevd --daemon
snapshot before
udevadm trigger --type=subsystems --action=add
udevadm trigger --type=devices --action=add
udevadm settle --timeout=10 || echo "SETTLE FAILED"
snapshot coldplug
. /etc/init.d/hwdrivers
start
snapshot hwdrivers
udevadm settle --timeout=10 || echo "SETTLE FAILED"
snapshot ready
poweroff -f
