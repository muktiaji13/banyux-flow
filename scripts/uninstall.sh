#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-${HOME}/.local}"
PURGE_USER_DATA=0
if [[ "${1:-}" == "--purge" ]]; then
    PURGE_USER_DATA=1
fi

BIN_PATH="${PREFIX}/bin/banyux-flow"
DESKTOP_PATH="${PREFIX}/share/applications/org.banyux.Flow.desktop"
ICON_ROOT="${PREFIX}/share/icons/hicolor"
BUNDLED_EXAMPLES="${PREFIX}/share/banyux-flow/examples"

rm -f "${BIN_PATH}" "${DESKTOP_PATH}"
rm -f "${ICON_ROOT}/scalable/apps/org.banyux.Flow.svg"
for sz in 16 24 32 48 64 128 256; do
    rm -f "${ICON_ROOT}/${sz}x${sz}/apps/org.banyux.Flow.png"
done
rm -rf "${BUNDLED_EXAMPLES}"

if [[ "${PURGE_USER_DATA}" -eq 1 ]]; then
    rm -rf "${XDG_CONFIG_HOME:-${HOME}/.config}/banyux-flow"
    rm -rf "${XDG_DATA_HOME:-${HOME}/.local/share}/banyux-flow"
    echo "[BANYUX Flow] Uninstalled binary, desktop integration, and purged user data."
else
    echo "[BANYUX Flow] Uninstalled binary and desktop integration (user workflows in ~/.local/share/banyux-flow preserved; pass --purge to remove)."
fi
