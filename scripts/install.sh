#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

PREFIX="${PREFIX:-${HOME}/.local}"
BIN_DIR="${PREFIX}/bin"
SHARE_DIR="${PREFIX}/share"
APP_DIR="${SHARE_DIR}/applications"
ICON_ROOT="${SHARE_DIR}/icons/hicolor"
DATA_APP_DIR="${SHARE_DIR}/banyux-flow"

if [[ "$(id -u)" -eq 0 && "${ALLOW_SYSTEM_PREFIX:-0}" != "1" ]]; then
    echo "Refusing to run user-local install as root. Set PREFIX=/usr ALLOW_SYSTEM_PREFIX=1 only for system packaging." >&2
    exit 1
fi

RELEASE_BIN="${REPO_ROOT}/target/release/banyux-flow"
if [[ ! -x "${RELEASE_BIN}" ]]; then
    echo "[BANYUX Flow] Building release binary..."
    (cd "${REPO_ROOT}" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -p banyux-flow)
fi

mkdir -p "${BIN_DIR}" "${APP_DIR}" "${ICON_ROOT}/scalable/apps" "${DATA_APP_DIR}/examples" "${DATA_APP_DIR}/plugins"

install -m 0755 "${RELEASE_BIN}" "${BIN_DIR}/banyux-flow"

# Rewrite Exec= and TryExec= to absolute binary path so desktop launchers (XFCE/GNOME/KDE)
# always discover BANYUX Flow even when ~/.local/bin is absent from LightDM session PATH.
sed \
    -e "s|^Exec=banyux-flow|Exec=${BIN_DIR}/banyux-flow|" \
    -e "s|^TryExec=banyux-flow|TryExec=${BIN_DIR}/banyux-flow|" \
    "${REPO_ROOT}/resources/org.banyux.Flow.desktop" > "${APP_DIR}/org.banyux.Flow.desktop"
chmod 0644 "${APP_DIR}/org.banyux.Flow.desktop"

install -m 0644 \
    "${REPO_ROOT}/resources/icons/hicolor/scalable/apps/org.banyux.Flow.svg" \
    "${ICON_ROOT}/scalable/apps/org.banyux.Flow.svg"

for sz in 16 24 32 48 64 128 256; do
    src_png="${REPO_ROOT}/resources/icons/hicolor/${sz}x${sz}/apps/org.banyux.Flow.png"
    if [[ -f "${src_png}" ]]; then
        mkdir -p "${ICON_ROOT}/${sz}x${sz}/apps"
        install -m 0644 "${src_png}" "${ICON_ROOT}/${sz}x${sz}/apps/org.banyux.Flow.png"
    fi
done

if [[ -d "${REPO_ROOT}/examples" ]]; then
    cp -rf "${REPO_ROOT}/examples/." "${DATA_APP_DIR}/examples/"
fi
if [[ -d "${REPO_ROOT}/plugins" ]]; then
    cp -rf "${REPO_ROOT}/plugins/." "${DATA_APP_DIR}/plugins/"
    find "${DATA_APP_DIR}/plugins" -name "*.py" -exec chmod 0755 {} +
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "${ICON_ROOT}" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true
fi

echo "[BANYUX Flow] Installed successfully:"
echo "  Binary:   ${BIN_DIR}/banyux-flow"
echo "  Desktop:  ${APP_DIR}/org.banyux.Flow.desktop"
echo "  Examples: ${DATA_APP_DIR}/examples"
echo "  Plugins:  ${DATA_APP_DIR}/plugins"
