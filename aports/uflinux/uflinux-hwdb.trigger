#!/bin/sh
set -e

# Compile inside the target root, including during offline image builds.
udevadm hwdb --update
if [ -S /run/udev/control ]; then
    udevadm control --reload
fi
