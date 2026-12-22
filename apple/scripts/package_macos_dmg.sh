#!/usr/bin/env bash
# TermBase macOS Standalone Developer ID Signing, Notarization, Stapling & DMG/ZIP Packager
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_NAME="TermBase"
VERSION="${TERMBASE_VERSION:-${VERSION:-0.1.0}}"
BUILD_NUMBER="${TERMBASE_BUILD_NUMBER:-${BUILD_NUMBER:-1}}"
DIST_DIR="${DIST_DIR:-${ROOT_DIR}/apple/dist}"
APP_BUNDLE="${ROOT_DIR}/apple/dist/${APP_NAME}.app"
ZIP_PATH="${DIST_DIR}/${APP_NAME}-${VERSION}-macos-arm64.zip"
DMG_PATH="${DIST_DIR}/${APP_NAME}-${VERSION}-macos-arm64.dmg"
CLI_TAR_PATH="${DIST_DIR}/termbase-cli-${VERSION}-macos-arm64.tar.gz"
REQUIRE_NOTARIZATION="${REQUIRE_NOTARIZATION:-0}"

mkdir -p "${DIST_DIR}"

if [[ -n "${APPLE_DEVELOPER_ID:-}" && -z "${CODESIGN_IDENTITY:-}" ]]; then
  export CODESIGN_IDENTITY="${APPLE_DEVELOPER_ID}"
fi
export TERMBASE_VERSION="${VERSION}"
export TERMBASE_BUILD_NUMBER="${BUILD_NUMBER}"

"${ROOT_DIR}/apple/scripts/bundle-macos-app.sh"
(cd "${ROOT_DIR}" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p tb-cli)

DEV_ID_HASH="$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/^[[:space:]]*[0-9]*)[[:space:]]*\([0-9A-F]\{40\}\)[[:space:]]*"Developer ID Application:.*$/\1/p' | head -n 1 || true)"

NOTARY_ARGS=()
if [[ -n "${TERMBASE_NOTARY_PROFILE:-}" ]]; then
  NOTARY_ARGS=(--keychain-profile "${TERMBASE_NOTARY_PROFILE}")
elif [[ -n "${APPLE_ASC_KEY_PATH:-}" && -n "${APPLE_ASC_KEY_ID:-}" && -n "${APPLE_ASC_ISSUER_ID:-}" ]]; then
  NOTARY_ARGS=(--key "${APPLE_ASC_KEY_PATH}" --key-id "${APPLE_ASC_KEY_ID}" --issuer "${APPLE_ASC_ISSUER_ID}")
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_APP_PASSWORD:-}" && -n "${APPLE_TEAM_ID:-}" ]]; then
  NOTARY_ARGS=(--apple-id "${APPLE_ID}" --password "${APPLE_APP_PASSWORD}" --team-id "${APPLE_TEAM_ID}")
elif [[ -n "${DEV_ID_HASH}" ]]; then
  for candidate in pixelhaven-notary termbase-notary qrybase-notary; do
    if xcrun notarytool history --keychain-profile "${candidate}" >/dev/null 2>&1; then
      NOTARY_ARGS=(--keychain-profile "${candidate}")
      break
    fi
  done
fi

if [[ "${REQUIRE_NOTARIZATION}" == "1" && ${#NOTARY_ARGS[@]} -eq 0 ]]; then
  echo "ERROR: REQUIRE_NOTARIZATION=1 set, but no notarytool credentials/profile were found." >&2
  exit 1
fi

STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/termbase-dmg-XXXXXX")"
trap 'rm -rf "${STAGE_DIR}"' EXIT

# 1. Create initial .zip for notarization (and OTA distribution)
rm -f "${ZIP_PATH}"
ditto -c -k --sequesterRsrc --keepParent "${APP_BUNDLE}" "${ZIP_PATH}"

if [[ -n "${DEV_ID_HASH}" && ${#NOTARY_ARGS[@]} -gt 0 ]]; then
  echo "==> Submitting ${APP_NAME}.app (.zip) to Apple notarization..."
  xcrun notarytool submit "${ZIP_PATH}" "${NOTARY_ARGS[@]}" --wait
  xcrun stapler staple "${APP_BUNDLE}"
  xcrun stapler validate "${APP_BUNDLE}"
  # Re-zip the stapled .app so OTA/zip downloads carry the offline stapled ticket
  rm -f "${ZIP_PATH}"
  ditto -c -k --sequesterRsrc --keepParent "${APP_BUNDLE}" "${ZIP_PATH}"
  spctl --assess --type execute --verbose=2 "${APP_BUNDLE}"
fi

# 2. Build .dmg from the (stapled) .app with /Applications drag-install symlink
DMG_STAGE="${STAGE_DIR}/dmg"
mkdir -p "${DMG_STAGE}"
ditto "${APP_BUNDLE}" "${DMG_STAGE}/${APP_NAME}.app"
ln -s /Applications "${DMG_STAGE}/Applications"
rm -f "${DMG_PATH}"
hdiutil create -volname "${APP_NAME} ${VERSION}" \
  -srcfolder "${DMG_STAGE}" \
  -ov -format UDZO \
  "${DMG_PATH}" >/dev/null

if [[ -n "${DEV_ID_HASH}" ]]; then
  codesign --force --timestamp --sign "${DEV_ID_HASH}" "${DMG_PATH}"
  if [[ ${#NOTARY_ARGS[@]} -gt 0 ]]; then
    echo "==> Submitting ${DMG_PATH} to Apple notarization..."
    xcrun notarytool submit "${DMG_PATH}" "${NOTARY_ARGS[@]}" --wait
    xcrun stapler staple "${DMG_PATH}"
    xcrun stapler validate "${DMG_PATH}"
  fi
fi

# 3. Package standalone macOS CLI tarball (signed + notarized when configured)
CLI_STAGE="${STAGE_DIR}/termbase-cli-${VERSION}-macos-arm64"
mkdir -p "${CLI_STAGE}"
cp "${ROOT_DIR}/target/release/termbase" "${CLI_STAGE}/termbase"
chmod +x "${CLI_STAGE}/termbase"
if [[ -n "${DEV_ID_HASH}" ]]; then
  codesign --force --options runtime --timestamp --sign "${DEV_ID_HASH}" --identifier app.termbase.cli "${CLI_STAGE}/termbase"
  if [[ ${#NOTARY_ARGS[@]} -gt 0 ]]; then
    CLI_ZIP="${STAGE_DIR}/termbase-cli.zip"
    ditto -c -k --keepParent "${CLI_STAGE}/termbase" "${CLI_ZIP}"
    echo "==> Submitting standalone termbase CLI to Apple notarization..."
    xcrun notarytool submit "${CLI_ZIP}" "${NOTARY_ARGS[@]}" --wait
  fi
fi
cp "${ROOT_DIR}/LICENSE" "${CLI_STAGE}/LICENSE"
tar -C "${STAGE_DIR}" -czf "${CLI_TAR_PATH}" "termbase-cli-${VERSION}-macos-arm64"

shasum -a 256 "${DMG_PATH}" "${ZIP_PATH}" "${CLI_TAR_PATH}"
