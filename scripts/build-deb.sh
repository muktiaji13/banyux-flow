#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

PKG_NAME="banyux-flow"
PKG_VERSION="${PKG_VERSION:-0.1.0}"
ARCH="${ARCH:-amd64}"
OUT_DIR="${REPO_ROOT}/dist"
DEB_FILE="${OUT_DIR}/${PKG_NAME}_${PKG_VERSION}_${ARCH}.deb"

RELEASE_BIN="${REPO_ROOT}/target/release/banyux-flow"
if [[ ! -x "${RELEASE_BIN}" ]]; then
    echo "[build-deb] Compiling release binary..."
    (cd "${REPO_ROOT}" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" cargo build --release -p banyux-flow)
fi

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "${STAGE_DIR}"' EXIT

mkdir -p \
    "${STAGE_DIR}/DEBIAN" \
    "${STAGE_DIR}/usr/bin" \
    "${STAGE_DIR}/usr/share/applications" \
    "${STAGE_DIR}/usr/share/icons/hicolor/scalable/apps" \
    "${STAGE_DIR}/usr/share/banyux-flow/examples" \
    "${STAGE_DIR}/usr/share/banyux-flow/plugins" \
    "${STAGE_DIR}/usr/share/doc/${PKG_NAME}" \
    "${OUT_DIR}"

install -m 0755 "${RELEASE_BIN}" "${STAGE_DIR}/usr/bin/banyux-flow"
sed \
    -e "s|^Exec=banyux-flow|Exec=/usr/bin/banyux-flow|" \
    -e "s|^TryExec=banyux-flow|TryExec=/usr/bin/banyux-flow|" \
    "${REPO_ROOT}/resources/org.banyux.Flow.desktop" > "${STAGE_DIR}/usr/share/applications/org.banyux.Flow.desktop"
chmod 0644 "${STAGE_DIR}/usr/share/applications/org.banyux.Flow.desktop"

install -m 0644 \
    "${REPO_ROOT}/resources/icons/hicolor/scalable/apps/org.banyux.Flow.svg" \
    "${STAGE_DIR}/usr/share/icons/hicolor/scalable/apps/org.banyux.Flow.svg"

for sz in 16 24 32 48 64 128 256; do
    src_png="${REPO_ROOT}/resources/icons/hicolor/${sz}x${sz}/apps/org.banyux.Flow.png"
    if [[ -f "${src_png}" ]]; then
        mkdir -p "${STAGE_DIR}/usr/share/icons/hicolor/${sz}x${sz}/apps"
        install -m 0644 "${src_png}" "${STAGE_DIR}/usr/share/icons/hicolor/${sz}x${sz}/apps/org.banyux.Flow.png"
    fi
done

if [[ -d "${REPO_ROOT}/examples" ]]; then
    cp -rf "${REPO_ROOT}/examples/." "${STAGE_DIR}/usr/share/banyux-flow/examples/"
fi
if [[ -d "${REPO_ROOT}/plugins" ]]; then
    cp -rf "${REPO_ROOT}/plugins/." "${STAGE_DIR}/usr/share/banyux-flow/plugins/"
    find "${STAGE_DIR}/usr/share/banyux-flow/plugins" -name "*.py" -exec chmod 0755 {} +
fi
if [[ -f "${REPO_ROOT}/README.md" ]]; then
    install -m 0644 "${REPO_ROOT}/README.md" "${STAGE_DIR}/usr/share/doc/${PKG_NAME}/README.md"
fi
if [[ -f "${REPO_ROOT}/LICENSE" ]]; then
    install -m 0644 "${REPO_ROOT}/LICENSE" "${STAGE_DIR}/usr/share/doc/${PKG_NAME}/copyright"
fi

INSTALLED_KB="$(du -sk "${STAGE_DIR}/usr" | awk '{print $1}')"

cat > "${STAGE_DIR}/DEBIAN/control" <<EOF
Package: ${PKG_NAME}
Version: ${PKG_VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_KB}
Depends: libc6 (>= 2.35), libgtk-4-1 (>= 4.10), libglib2.0-0, libcairo2, python3
Recommends: libnotify-bin, xdg-utils, sqlite3, nodejs
Maintainer: Mukutist <banyux-dev@mukutist.my.id>
Homepage: https://github.com/muktiaji13/banyux-flow
Description: BANYUX Flow native Linux visual workflow automation platform
 Visual node-based workflow editor, graph validator, .mkti compiler,
 execution monitor, and interactive debugger powered by MukutistSh.
EOF
chmod 0644 "${STAGE_DIR}/DEBIAN/control"

if command -v dpkg-deb >/dev/null 2>&1; then
    dpkg-deb --root-owner-group --build "${STAGE_DIR}" "${DEB_FILE}"
else
    # Portable Debian binary archive builder for Arch Linux / non-dpkg build hosts
    WORK_AR="$(mktemp -d)"
    trap 'rm -rf "${STAGE_DIR}" "${WORK_AR}"' EXIT
    printf "2.0\n" > "${WORK_AR}/debian-binary"
    (
        cd "${STAGE_DIR}/DEBIAN"
        tar --owner=0 --group=0 -czf "${WORK_AR}/control.tar.gz" .
    )
    (
        cd "${STAGE_DIR}"
        tar --owner=0 --group=0 --exclude='./DEBIAN' -czf "${WORK_AR}/data.tar.gz" .
    )
    rm -f "${DEB_FILE}"
    (
        cd "${WORK_AR}"
        ar rcs "${DEB_FILE}" debian-binary control.tar.gz data.tar.gz
    )
fi

echo "[build-deb] Built Debian package: ${DEB_FILE} ($(du -h "${DEB_FILE}" | awk '{print $1}'))"
