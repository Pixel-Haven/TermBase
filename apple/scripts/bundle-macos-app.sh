#!/usr/bin/env bash
# TermBase native macOS app bundler & Developer ID signer.
# Uses a pinned designated requirement (bundle ID + Apple CA + Team OU) without
# restricted provisioning-profile entitlements so standalone Developer ID builds
# pass AMFI, Gatekeeper notarization, and persist Keychain access across OTA updates.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
APP_BUNDLE="${ROOT_DIR}/apple/dist/TermBase.app"
CODESIGN_IDENTITY="${CODESIGN_IDENTITY:-auto}"
REQUIRE_DEVELOPER_ID="${REQUIRE_DEVELOPER_ID:-0}"
VERSION="${TERMBASE_VERSION:-${VERSION:-0.1.0}}"
BUILD_NUMBER="${TERMBASE_BUILD_NUMBER:-${BUILD_NUMBER:-12}}"

resolve_codesign_identity() {
  if [[ "${CODESIGN_IDENTITY}" != "auto" ]]; then
    echo "${CODESIGN_IDENTITY}"
    return
  fi
  local dev_id
  dev_id="$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/^[[:space:]]*[0-9]*)[[:space:]]*\([0-9A-F]\{40\}\)[[:space:]]*"Developer ID Application:.*$/\1/p' | head -n 1 || true)"
  if [[ -n "${dev_id}" ]]; then
    echo "${dev_id}"
    return
  fi
  if [[ "${REQUIRE_DEVELOPER_ID}" == "1" ]]; then
    echo "ERROR: REQUIRE_DEVELOPER_ID=1 set, but no valid 'Developer ID Application' certificate was found in Keychain." >&2
    exit 1
  fi
  local apple_dev
  apple_dev="$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/^[[:space:]]*[0-9]*)[[:space:]]*\([0-9A-F]\{40\}\)[[:space:]]*"Apple Development:.*$/\1/p' | head -n 1 || true)"
  if [[ -n "${apple_dev}" ]]; then
    echo "${apple_dev}"
    return
  fi
  echo "-"
}

extract_team_ou() {
  local ident="$1"
  local label
  label="$(security find-identity -v -p codesigning 2>/dev/null | awk -v id="${ident}" '$0 ~ id { sub(/^[^"]*"/, ""); sub(/".*$/, ""); print; exit }' || true)"
  if [[ -z "${label}" ]]; then
    label="${ident}"
  fi
  security find-certificate -c "${label}" -p 2>/dev/null \
    | /usr/bin/openssl x509 -noout -subject -nameopt RFC2253 2>/dev/null \
    | sed -n 's/.*OU=\([^,\/]*\).*/\1/p' | head -n 1 || true
}

RESOLVED_IDENTITY="$(resolve_codesign_identity)"

echo "1/4 Building release Rust libtb_ffi.a and termbase CLI/MCP binary..."
(cd "${ROOT_DIR}" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p tb-ffi -p tb-cli)

echo "2/4 Building native Swift macOS app (TermBaseMac)..."
# Force relink against freshly compiled Rust libtb_ffi.a even when Swift sources did not change.
rm -f "${ROOT_DIR}/apple/.build/release/TermBaseMac" \
      "${ROOT_DIR}/apple/.build/arm64-apple-macosx/release/TermBaseMac" \
      "${ROOT_DIR}/apple/.build/x86_64-apple-macosx/release/TermBaseMac"
(cd "${ROOT_DIR}/apple" && MACOSX_DEPLOYMENT_TARGET=14.0 swift build -c release --product TermBaseMac)

echo "3/4 Packaging ${APP_BUNDLE}..."
rm -rf "${APP_BUNDLE}"
mkdir -p "${APP_BUNDLE}/Contents/MacOS" "${APP_BUNDLE}/Contents/Helpers" "${APP_BUNDLE}/Contents/Resources"
cp "${ROOT_DIR}/apple/.build/release/TermBaseMac" "${APP_BUNDLE}/Contents/MacOS/TermBase"
# Place the CLI/MCP helper in Contents/Helpers/termbase (NEVER Contents/MacOS/termbase!)
# because macOS APFS is case-insensitive and Contents/MacOS/termbase overwrites Contents/MacOS/TermBase.
cp "${ROOT_DIR}/target/release/termbase" "${APP_BUNDLE}/Contents/Helpers/termbase"
chmod +x "${APP_BUNDLE}/Contents/MacOS/TermBase" "${APP_BUNDLE}/Contents/Helpers/termbase"

# Guard rails: verify GUI and CLI binaries are distinct and GUI links AppKit.framework
if [[ "${APP_BUNDLE}/Contents/MacOS/TermBase" -ef "${APP_BUNDLE}/Contents/Helpers/termbase" ]]; then
  echo "ERROR: GUI TermBase and CLI termbase resolved to the same file!" >&2
  exit 1
fi
if ! otool -L "${APP_BUNDLE}/Contents/MacOS/TermBase" | grep -q 'AppKit\.framework'; then
  echo "ERROR: Contents/MacOS/TermBase does not link AppKit.framework (wrong binary copied!):" >&2
  otool -L "${APP_BUNDLE}/Contents/MacOS/TermBase" >&2
  exit 1
fi
if ! "${APP_BUNDLE}/Contents/Helpers/termbase" --version | grep -q '^termbase '; then
  echo "ERROR: Contents/Helpers/termbase failed --version smoke check!" >&2
  exit 1
fi

for bin in "${APP_BUNDLE}/Contents/MacOS/TermBase" "${APP_BUNDLE}/Contents/Helpers/termbase"; do
  if otool -L "${bin}" | tail -n +2 | grep -qE 'libtb_ffi\.dylib|/Users/|/tmp/|/var/'; then
    echo "ERROR: ${bin} linked a non-system dynamic library:" >&2
    otool -L "${bin}" >&2
    exit 1
  fi
done

if [[ -f "${ROOT_DIR}/brand/icons/generated/TermBase.icns" ]]; then
  cp "${ROOT_DIR}/brand/icons/generated/TermBase.icns" "${APP_BUNDLE}/Contents/Resources/TermBase.icns"
fi

cat > "${APP_BUNDLE}/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>TermBase</string>
  <key>CFBundleExecutable</key><string>TermBase</string>
  <key>CFBundleIconFile</key><string>TermBase</string>
  <key>CFBundleIdentifier</key><string>app.termbase.macos</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>TermBase</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleSupportedPlatforms</key>
  <array>
    <string>MacOSX</string>
  </array>
  <key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Copyright © 2026 PixelHaven. Licensed under Apache-2.0.</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>TermBase Deep Link &amp; OAuth</string>
      <key>CFBundleURLSchemes</key>
      <array>
        <string>app.termbase</string>
        <string>termbase</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

echo "4/4 Code-signing and verifying ${APP_BUNDLE} (identity: ${RESOLVED_IDENTITY})..."
if [[ "${RESOLVED_IDENTITY}" == "-" ]]; then
  codesign --force --sign "-" --identifier app.termbase.cli "${APP_BUNDLE}/Contents/Helpers/termbase"
  codesign --force --sign "-" --identifier app.termbase.macos "${APP_BUNDLE}"
else
  # Sign nested CLI helper first with hardened runtime + timestamp (no --deep clobbering)
  codesign --force --options runtime --timestamp \
    --sign "${RESOLVED_IDENTITY}" \
    --identifier app.termbase.cli \
    "${APP_BUNDLE}/Contents/Helpers/termbase"
  TEAM_OU="$(extract_team_ou "${RESOLVED_IDENTITY}")"
  if [[ -n "${TEAM_OU}" ]]; then
    # Pin designated requirement to bundle ID + Apple CA + Team OU so macOS Keychain
    # "Always Allow" persists across every OTA build without requiring restricted
    # provisioning-profile entitlements that break standalone Developer ID launches.
    DESIGNATED_REQ="designated => identifier \"app.termbase.macos\" and anchor apple generic and certificate leaf[subject.OU] = \"${TEAM_OU}\""
    codesign --force --options runtime --timestamp \
      --sign "${RESOLVED_IDENTITY}" \
      --identifier app.termbase.macos \
      --requirements "=${DESIGNATED_REQ}" \
      "${APP_BUNDLE}"
  else
    codesign --force --options runtime --timestamp \
      --sign "${RESOLVED_IDENTITY}" \
      --identifier app.termbase.macos \
      "${APP_BUNDLE}"
  fi
fi
codesign --verify --deep --strict --verbose=2 "${APP_BUNDLE}"

echo "Built and verified native macOS app bundle: ${APP_BUNDLE}"
