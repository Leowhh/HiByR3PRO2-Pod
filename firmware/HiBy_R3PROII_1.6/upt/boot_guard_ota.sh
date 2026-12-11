#!/bin/sh
# Sourced last by the Recovery OTA method. Keep its existing OTA_CB_APP
# forwarding contract. Recovery owns the record until the next normal boot;
# hiby_player then owns it. This hook is packaged only for X1600.

hiby_upgrade_guard_write()
{
    local record=/data/hiby-player-upgrade-startup
    local temporary="$record.ota.$$"
    # Never follow an existing temporary file. Sync before and after rename
    # so interrupted upgrades cannot publish a partially written record.
    (umask 077; set -C; printf 'lg-upgrade-v1 %s\n' "$1" > "$temporary") || return 1
    if sync && [ ! -d "$record" ] && mv -f "$temporary" "$record" && sync; then
        return 0
    fi
    rm -f "$temporary"
    return 1
}

local_ota_cb()
{
    case "$1:${2:-}" in
        started:*|failed:*|stop:*)
            local guard_state=off
            # The updater emits this only after all selected images finish
            # writing and the next boot device has been selected. Same-version
            # reinstalls use the same success path; version strings are unused.
            if [ "$1" = stop ] && [ "${2:-}" = success ]; then
                guard_state=0
            fi
            if ! hiby_upgrade_guard_write "$guard_state"; then
                echo 'boot guard: cannot persist firmware upgrade result' >&2
            fi
            ;;
    esac
    if [ "${OTA_CB_APP:-}" != "" ]; then
        $OTA_CB_APP "$@"
    fi
}
