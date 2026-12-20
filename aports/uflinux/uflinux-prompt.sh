# UFLinux default prompt and MOTD for BusyBox ash and Bash.
#
# /etc/profile sources this drop-in for login shells (getty, serial console,
# ssh, `su -`, and `uflinux-install --chroot`). The session also exports
# ENV pointing here so non-login ash terminals get the same startup behavior.
#
# The prompt is set before any user file is loaded, so a personal
# ~/.profile (login shells) or ~/.ashrc (ENV shells) can still override it.

case $- in
    *i*) ;;
    *) return 0 ;;
esac

# Interactive login ash can source this through both /etc/profile and ENV.
[ -n "${BB_ASH_VERSION:-}${BASH_VERSION:-}" ] || return 0
[ -z "${uflinux_prompt_loaded:-}" ] || return 0
uflinux_prompt_loaded=1

case ${TERM:-dumb} in
    dumb) PS1='\u@\h:\w\$ ' ;;
    *) PS1='\[\e[1;32m\]\u@\h\[\e[0m\]:\[\e[1;34m\]\w\[\e[0m\]\$ ' ;;
esac

if [ -n "${BB_ASH_VERSION:-}" ] && [ -n "${ENV:-}" ] && [ -f "$HOME/.ashrc" ]; then
    # shellcheck source=/dev/null
    . "$HOME/.ashrc"
fi

if [ -t 0 ] && [ -t 1 ] && [ ! -e "$HOME/.hushlogin" ] && [ -r /run/uflinux-motd/banner ]; then
    if uflinux_tty=$(tty) && [ "$uflinux_tty" != "${UFLINUX_MOTD_TTY:-}" ]; then
        export UFLINUX_MOTD_TTY="$uflinux_tty"
        cat /run/uflinux-motd/banner
    fi
    unset uflinux_tty
fi
