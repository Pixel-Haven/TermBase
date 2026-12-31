#!/usr/bin/env bash
# Build native Linux installers (.deb, .rpm, .AppImage) and portable .tar.gz for TermBase.
# Usage:
#   ./linux/packaging/build-installers.sh \
#     --version 0.1.0 \
#     --arch amd64 \
#     --gui-bin linux/target/release/termbase-linux \
#     --cli-bin target/release/termbase \
#     --out-dir dist-linux
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
VERSION=""
ARCH=""
GUI_BIN=""
CLI_BIN=""
OUT_DIR=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version) VERSION="$2"; shift 2 ;;
    --arch) ARCH="$2"; shift 2 ;;
    --gui-bin) GUI_BIN="$2"; shift 2 ;;
    --cli-bin) CLI_BIN="$2"; shift 2 ;;
    --out-dir) OUT_DIR="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

if [[ -z "${VERSION}" || -z "${ARCH}" || -z "${GUI_BIN}" || -z "${CLI_BIN}" || -z "${OUT_DIR}" ]]; then
  echo "ERROR: --version, --arch, --gui-bin, --cli-bin, and --out-dir are required." >&2
  exit 2
fi

if [[ ! -x "${GUI_BIN}" ]]; then
  echo "ERROR: GUI binary missing or not executable: ${GUI_BIN}" >&2
  exit 1
fi
if [[ ! -x "${CLI_BIN}" ]]; then
  echo "ERROR: CLI binary missing or not executable: ${CLI_BIN}" >&2
  exit 1
fi

case "${ARCH}" in
  amd64|x86_64)
    DEB_ARCH="amd64"
    RPM_ARCH="x86_64"
    APPIMAGE_ARCH="x86_64"
    PKG_ARCH="amd64"
    ;;
  arm64|aarch64)
    DEB_ARCH="arm64"
    RPM_ARCH="aarch64"
    APPIMAGE_ARCH="aarch64"
    PKG_ARCH="arm64"
    ;;
  *)
    echo "ERROR: Unsupported arch '${ARCH}' (expected amd64 or arm64)" >&2
    exit 1
    ;;
esac

mkdir -p "${OUT_DIR}"
OUT_DIR="$(cd "${OUT_DIR}" && pwd)"
WORK_DIR="$(mktemp -d)"
trap 'rm -rf "${WORK_DIR}"' EXIT

DESKTOP_SRC="${ROOT_DIR}/linux/packaging/app.termbase.TermBase.desktop"
METAINFO_SRC="${ROOT_DIR}/linux/packaging/app.termbase.TermBase.metainfo.xml"
SVG_ICON="${ROOT_DIR}/brand/icons/termbase-app-icon.svg"
PNG_256="${ROOT_DIR}/brand/icons/generated/TermBase-256.png"
PNG_512="${ROOT_DIR}/brand/icons/generated/TermBase-512.png"
LICENSE_SRC="${ROOT_DIR}/LICENSE"

echo "=== [1/4] Building portable tarball (.tar.gz) ==="
TAR_ROOT="${WORK_DIR}/tar/TermBase-${VERSION}-linux-${PKG_ARCH}"
mkdir -p \
  "${TAR_ROOT}/bin" \
  "${TAR_ROOT}/share/applications" \
  "${TAR_ROOT}/share/metainfo" \
  "${TAR_ROOT}/share/icons/hicolor/scalable/apps" \
  "${TAR_ROOT}/share/icons/hicolor/256x256/apps"
cp "${GUI_BIN}" "${TAR_ROOT}/bin/termbase-linux"
cp "${CLI_BIN}" "${TAR_ROOT}/bin/termbase"
cp "${DESKTOP_SRC}" "${TAR_ROOT}/share/applications/app.termbase.TermBase.desktop"
cp "${METAINFO_SRC}" "${TAR_ROOT}/share/metainfo/app.termbase.TermBase.metainfo.xml"
cp "${SVG_ICON}" "${TAR_ROOT}/share/icons/hicolor/scalable/apps/app.termbase.TermBase.svg"
[[ -f "${PNG_256}" ]] && cp "${PNG_256}" "${TAR_ROOT}/share/icons/hicolor/256x256/apps/app.termbase.TermBase.png"
cp "${LICENSE_SRC}" "${TAR_ROOT}/LICENSE"
cat > "${TAR_ROOT}/install.sh" <<'INSTALL'
#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${HOME}/.local"
mkdir -p \
  "${PREFIX}/bin" \
  "${PREFIX}/share/applications" \
  "${PREFIX}/share/metainfo" \
  "${PREFIX}/share/icons/hicolor/scalable/apps" \
  "${PREFIX}/share/icons/hicolor/256x256/apps"
install -m 755 "${SCRIPT_DIR}/bin/termbase-linux" "${PREFIX}/bin/termbase-linux"
install -m 755 "${SCRIPT_DIR}/bin/termbase" "${PREFIX}/bin/termbase"
install -m 644 "${SCRIPT_DIR}/share/applications/app.termbase.TermBase.desktop" "${PREFIX}/share/applications/"
install -m 644 "${SCRIPT_DIR}/share/metainfo/app.termbase.TermBase.metainfo.xml" "${PREFIX}/share/metainfo/"
install -m 644 "${SCRIPT_DIR}/share/icons/hicolor/scalable/apps/app.termbase.TermBase.svg" "${PREFIX}/share/icons/hicolor/scalable/apps/"
if [[ -f "${SCRIPT_DIR}/share/icons/hicolor/256x256/apps/app.termbase.TermBase.png" ]]; then
  install -m 644 "${SCRIPT_DIR}/share/icons/hicolor/256x256/apps/app.termbase.TermBase.png" "${PREFIX}/share/icons/hicolor/256x256/apps/"
fi
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${PREFIX}/share/applications" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "${PREFIX}/share/icons/hicolor" || true
echo "Installed TermBase to ${PREFIX}/bin/termbase-linux and ${PREFIX}/bin/termbase"
INSTALL
chmod +x "${TAR_ROOT}/bin/termbase-linux" "${TAR_ROOT}/bin/termbase" "${TAR_ROOT}/install.sh"
tar -C "${WORK_DIR}/tar" -czf "${OUT_DIR}/TermBase-${VERSION}-linux-${PKG_ARCH}.tar.gz" "TermBase-${VERSION}-linux-${PKG_ARCH}"

CLI_ROOT="${WORK_DIR}/cli/termbase-cli-${VERSION}-linux-${PKG_ARCH}"
mkdir -p "${CLI_ROOT}"
cp "${CLI_BIN}" "${CLI_ROOT}/termbase"
cp "${LICENSE_SRC}" "${CLI_ROOT}/LICENSE"
chmod +x "${CLI_ROOT}/termbase"
tar -C "${WORK_DIR}/cli" -czf "${OUT_DIR}/termbase-cli-${VERSION}-linux-${PKG_ARCH}.tar.gz" "termbase-cli-${VERSION}-linux-${PKG_ARCH}"

echo "=== [2/4] Building Debian/Ubuntu package (.deb) ==="
DEB_ROOT="${WORK_DIR}/deb"
mkdir -p \
  "${DEB_ROOT}/DEBIAN" \
  "${DEB_ROOT}/usr/bin" \
  "${DEB_ROOT}/usr/share/applications" \
  "${DEB_ROOT}/usr/share/metainfo" \
  "${DEB_ROOT}/usr/share/icons/hicolor/scalable/apps" \
  "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps" \
  "${DEB_ROOT}/usr/share/icons/hicolor/512x512/apps" \
  "${DEB_ROOT}/usr/share/doc/termbase"

install -m 755 "${GUI_BIN}" "${DEB_ROOT}/usr/bin/termbase-linux"
install -m 755 "${CLI_BIN}" "${DEB_ROOT}/usr/bin/termbase"
install -m 644 "${DESKTOP_SRC}" "${DEB_ROOT}/usr/share/applications/app.termbase.TermBase.desktop"
install -m 644 "${METAINFO_SRC}" "${DEB_ROOT}/usr/share/metainfo/app.termbase.TermBase.metainfo.xml"
install -m 644 "${SVG_ICON}" "${DEB_ROOT}/usr/share/icons/hicolor/scalable/apps/app.termbase.TermBase.svg"
[[ -f "${PNG_256}" ]] && install -m 644 "${PNG_256}" "${DEB_ROOT}/usr/share/icons/hicolor/256x256/apps/app.termbase.TermBase.png"
[[ -f "${PNG_512}" ]] && install -m 644 "${PNG_512}" "${DEB_ROOT}/usr/share/icons/hicolor/512x512/apps/app.termbase.TermBase.png"
install -m 644 "${LICENSE_SRC}" "${DEB_ROOT}/usr/share/doc/termbase/copyright"

INSTALLED_KB="$(du -sk "${DEB_ROOT}/usr" | awk '{print $1}')"
cat > "${DEB_ROOT}/DEBIAN/control" <<CONTROL
Package: termbase
Version: ${VERSION}
Section: net
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_KB}
Depends: libgtk-4-1, libadwaita-1-0
Maintainer: Pixel Haven <support@pixelhaven.mv>
Homepage: https://termbase.app
Description: Native SSH, SFTP, RDP, Mosh, Serial & Zero-Knowledge E2EE Vault
 TermBase is a clean-room native SSH, SFTP, RDP, Mosh, Telnet, Serial, and
 Zero-Knowledge E2EE Vault platform powered by a shared Rust core and
 GTK 4 / libadwaita desktop UI.
CONTROL

cat > "${DEB_ROOT}/DEBIAN/postinst" <<'POSTINST'
#!/usr/bin/env bash
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
POSTINST

cat > "${DEB_ROOT}/DEBIAN/postrm" <<'POSTRM'
#!/usr/bin/env bash
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
POSTRM

chmod 755 "${DEB_ROOT}/DEBIAN/postinst" "${DEB_ROOT}/DEBIAN/postrm"
dpkg-deb --root-owner-group --build "${DEB_ROOT}" "${OUT_DIR}/TermBase-${VERSION}-linux-${PKG_ARCH}.deb"

echo "=== [3/4] Building Fedora/RHEL/openSUSE package (.rpm) ==="
if command -v rpmbuild >/dev/null 2>&1; then
  RPM_TOP="${WORK_DIR}/rpmbuild"
  mkdir -p "${RPM_TOP}/BUILD" "${RPM_TOP}/RPMS" "${RPM_TOP}/SOURCES" "${RPM_TOP}/SPECS" "${RPM_TOP}/SRPMS" "${RPM_TOP}/STAGE"
  cp -a "${DEB_ROOT}/usr" "${RPM_TOP}/STAGE/"
  cat > "${RPM_TOP}/SPECS/termbase.spec" <<SPEC
%global debug_package %{nil}
%global _build_id_links none

Name:           termbase
Version:        ${VERSION}
Release:        1
Summary:        Native SSH, SFTP, RDP, Mosh, Serial & Zero-Knowledge E2EE Vault
License:        Apache-2.0
URL:            https://termbase.app
Requires:       gtk4, libadwaita

%description
TermBase is a clean-room native SSH, SFTP, RDP, Mosh, Telnet, Serial, and
Zero-Knowledge E2EE Vault platform powered by a shared Rust core and
GTK 4 / libadwaita desktop UI.

%install
rm -rf %{buildroot}
mkdir -p %{buildroot}
cp -a ${RPM_TOP}/STAGE/usr %{buildroot}/

%post
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi

%postun
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi

%files
/usr/bin/termbase-linux
/usr/bin/termbase
/usr/share/applications/app.termbase.TermBase.desktop
/usr/share/metainfo/app.termbase.TermBase.metainfo.xml
/usr/share/icons/hicolor/scalable/apps/app.termbase.TermBase.svg
/usr/share/icons/hicolor/256x256/apps/app.termbase.TermBase.png
/usr/share/icons/hicolor/512x512/apps/app.termbase.TermBase.png
/usr/share/doc/termbase/copyright
SPEC

  rpmbuild \
    --define "_topdir ${RPM_TOP}" \
    --target "${RPM_ARCH}" \
    -bb "${RPM_TOP}/SPECS/termbase.spec"

  RPM_FILE="$(find "${RPM_TOP}/RPMS" -name '*.rpm' | head -n 1)"
  if [[ -z "${RPM_FILE}" || ! -f "${RPM_FILE}" ]]; then
    echo "ERROR: rpmbuild did not produce an .rpm file" >&2
    exit 1
  fi
  cp "${RPM_FILE}" "${OUT_DIR}/TermBase-${VERSION}-linux-${PKG_ARCH}.rpm"
else
  echo "WARNING: rpmbuild not found; skipping .rpm build" >&2
  exit 1
fi

echo "=== [4/4] Building Universal Linux AppImage (.AppImage) ==="
APPDIR="${WORK_DIR}/TermBase.AppDir"
mkdir -p \
  "${APPDIR}/usr/bin" \
  "${APPDIR}/usr/share/applications" \
  "${APPDIR}/usr/share/metainfo" \
  "${APPDIR}/usr/share/icons/hicolor/scalable/apps" \
  "${APPDIR}/usr/share/icons/hicolor/256x256/apps"

install -m 755 "${GUI_BIN}" "${APPDIR}/usr/bin/termbase-linux"
install -m 755 "${CLI_BIN}" "${APPDIR}/usr/bin/termbase"
install -m 644 "${DESKTOP_SRC}" "${APPDIR}/app.termbase.TermBase.desktop"
install -m 644 "${DESKTOP_SRC}" "${APPDIR}/usr/share/applications/app.termbase.TermBase.desktop"
install -m 644 "${METAINFO_SRC}" "${APPDIR}/usr/share/metainfo/app.termbase.TermBase.metainfo.xml"
install -m 644 "${SVG_ICON}" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/app.termbase.TermBase.svg"
if [[ -f "${PNG_256}" ]]; then
  install -m 644 "${PNG_256}" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/app.termbase.TermBase.png"
  install -m 644 "${PNG_256}" "${APPDIR}/app.termbase.TermBase.png"
  ln -sf "app.termbase.TermBase.png" "${APPDIR}/.DirIcon"
else
  install -m 644 "${SVG_ICON}" "${APPDIR}/app.termbase.TermBase.svg"
  ln -sf "app.termbase.TermBase.svg" "${APPDIR}/.DirIcon"
fi

cat > "${APPDIR}/AppRun" <<'APPRUN'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(dirname "$(readlink -f "${0}")")"
export PATH="${HERE}/usr/bin:${PATH}"
export XDG_DATA_DIRS="${HERE}/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
case "${1:-}" in
  --cli)
    shift
    exec "${HERE}/usr/bin/termbase" "$@"
    ;;
  mcp|hosts|ssh|sftp|rdp|tunnel|serial|import|sync|safemode|keygen|version|--version|-V)
    exec "${HERE}/usr/bin/termbase" "$@"
    ;;
  *)
    exec "${HERE}/usr/bin/termbase-linux" "$@"
    ;;
esac
APPRUN
chmod 755 "${APPDIR}/AppRun"

APPIMAGETOOL="${APPIMAGETOOL_BIN:-$(command -v appimagetool || true)}"
if [[ -z "${APPIMAGETOOL}" ]]; then
  APPIMAGETOOL="${WORK_DIR}/appimagetool"
  curl -fsSL "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${APPIMAGE_ARCH}.AppImage" -o "${APPIMAGETOOL}"
  chmod +x "${APPIMAGETOOL}"
fi

ARCH="${APPIMAGE_ARCH}" APPIMAGE_EXTRACT_AND_RUN=1 "${APPIMAGETOOL}" --no-appstream "${APPDIR}" "${OUT_DIR}/TermBase-${VERSION}-linux-${PKG_ARCH}.AppImage"
chmod +x "${OUT_DIR}/TermBase-${VERSION}-linux-${PKG_ARCH}.AppImage"

echo "=== Built Linux installers & archives ==="
ls -lh "${OUT_DIR}"
