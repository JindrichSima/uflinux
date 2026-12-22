#!/bin/sh
if ! /usr/libexec/uflinux-settings-system --synchronize-nvdriver; then
    echo 'NVDRIVER boot files could not be refreshed. Check the graphics driver selection in UFlinux Settings.' >&2
fi
