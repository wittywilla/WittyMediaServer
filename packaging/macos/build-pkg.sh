#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Makes the Mac installer (.pkg) from a folder scripts/build-release.sh built, whose app was
# built on a Mac. Runs on a Mac only: pkgbuild, productbuild and codesign are Apple's.
#
#   packaging/macos/build-pkg.sh <version> <package folder> <arm64|amd64> [out folder]
#
# Signing and notarising happen when these are set (docs/PUBLISHING.md):
#   APPLE_APP_IDENTITY        "Developer ID Application: ..." signs the apps and every helper
#   APPLE_INSTALLER_IDENTITY  "Developer ID Installer: ..." signs the .pkg
#   APPLE_NOTARY_PROFILE      a stored notarytool profile; also staples the ticket on
# Without them the apps are signed ad hoc and the .pkg isn't signed: people have to
# right-click it and choose Open.
set -euo pipefail
cd "$(dirname "$0")/../.."

VERSION="${1:?version}"; STAGE="${2:?package folder}"; ARCH="${3:?arch}"; OUT="${4:-dist}"
[ "$(uname -s)" = Darwin ] || { echo "This needs a Mac: pkgbuild and productbuild are Apple's tools." >&2; exit 1; }
[ -d "$STAGE/WittyMediaServer.app/Contents/Helpers" ] || { echo "$STAGE has no WittyMediaServer.app with its helpers." >&2; exit 1; }
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
# Numbers only: 0.10.0 for 0.10.0-alpha, and with that day's number 2026.12.22.1 for 2026.12.22-testing.1.
NUMERIC="$(printf '%s' "$VERSION" | sed -E 's/^([0-9]{4}\.[0-9]+\.[0-9]+)-(testing|nightly)\.([0-9]+)$/\1.\3/; t
  s/^([0-9]+\.[0-9]+\.[0-9]+).*/\1/')"

chmod +x packaging/macos/scripts/*/*
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
root="$work/root"
mkdir -p "$root/Applications" "$root/usr/local/bin"
cp -R "$STAGE/WittyMediaServer.app" "$STAGE/Uninstall WittyMediaServer.app" "$root/Applications/"
printf '{"product":"WittyMediaServer","kind":"pkg"}\n' > "$root/Applications/WittyMediaServer.app/Contents/Resources/package-info.json"
ln -s /Applications/WittyMediaServer.app/Contents/Helpers/wittymediaserver "$root/usr/local/bin/wittymediaserver"
chmod +x "$root/Applications/WittyMediaServer.app/Contents/Helpers/"* "$root/Applications/WittyMediaServer.app/Contents/MacOS/"*

# Signed again here, as package-info.json changed what the app's signature covers. Ad hoc
# without APPLE_APP_IDENTITY, which Local Network privacy still needs.
packaging/macos/sign-app.sh "$root/Applications" "${APPLE_APP_IDENTITY:--}"

# The apps always go to /Applications. A bundle pkgbuild finds is relocatable by default: when
# macOS knows another copy with the same ID (one in Downloads, or the build folder), the installer
# updates that copy instead, says it worked, and the service then finds nothing where it looks.
pkgbuild --analyze --root "$root" "$work/components.plist" >/dev/null
i=0
while plutil -extract "$i" xml1 -o /dev/null "$work/components.plist" 2>/dev/null; do
  plutil -replace "$i.BundleIsRelocatable" -bool NO "$work/components.plist"
  # A numbered release that comes after a build named by its date has a lower number, and is installed all the same.
  plutil -replace "$i.BundleIsVersionChecked" -bool NO "$work/components.plist"
  i=$((i + 1))
done
[ "$i" -ge 2 ] || { echo "pkgbuild found $i apps to install, not 2" >&2; exit 1; }
# Two parts, so the service can be left out from the installer's Customize button.
pkgbuild --root "$root" --component-plist "$work/components.plist" --identifier com.wittywilla.wittymediaserver.app --version "$NUMERIC" \
  --install-location / --scripts packaging/macos/scripts/app "$work/app.pkg"
pkgbuild --nopayload --identifier com.wittywilla.wittymediaserver.service --version "$NUMERIC" \
  --scripts packaging/macos/scripts/service "$work/service.pkg"

sed -e "s|@VERSION@|$NUMERIC|g" -e "s|@DISPLAY_VERSION@|$VERSION|g" packaging/macos/distribution.xml > "$work/distribution.xml"
# The installer window's background, from the brand drawings (docs/BRAND.md).
mkdir -p "$work/resources"
cargo run --locked --release -q -p witty-icons -- --target server-package -o "$work/brand" >/dev/null
cp "$work/brand/pkg-background.png" "$work/resources/background.png"
target="$OUT/wittymediaserver-$VERSION-macos-$ARCH.pkg"
productbuild --distribution "$work/distribution.xml" --package-path "$work" --resources "$work/resources" \
  ${APPLE_INSTALLER_IDENTITY:+--sign "$APPLE_INSTALLER_IDENTITY"} "$target"

if [ -n "${APPLE_NOTARY_PROFILE:-}" ]; then
  xcrun notarytool submit "$target" --keychain-profile "$APPLE_NOTARY_PROFILE" --wait
  xcrun stapler staple "$target"
fi
echo "   -> $target"
