#!/usr/bin/env bash
set -euo pipefail

usage="usage: release.sh VERSION [--testflight]"
version="${1:?$usage}"
upload="${2:-}"
[[ -z "$upload" || "$upload" == --testflight ]] || { echo "$usage" >&2; exit 1; }
: "${APPLE_DEVELOPMENT_TEAM:?set APPLE_DEVELOPMENT_TEAM to the Apple team ID}"
if [[ "$upload" == --testflight ]]; then
  : "${ASC_KEY_ID:?set ASC_KEY_ID to the App Store Connect API key ID}"
  : "${ASC_ISSUER_ID:?set ASC_ISSUER_ID to the App Store Connect issuer ID}"
fi

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
source "$root/apps/desktop/mobile/release-env.sh" "$version"
build_number="$(date -u +%y%m%d.%H%M)"
account_server="${COMMY_DEFAULT_ACCOUNT_SERVER:-https://commy.chat}"
echo "Apple TV app: $release_app_name ($release_ios_bundle_id), build $build_number, account server $account_server"

"$here/build-core.sh"

cd "$here/app"
xcodegen generate

auth=()
key_path=~/.appstoreconnect/private_keys/AuthKey_${ASC_KEY_ID:-none}.p8
if [[ -n "${ASC_KEY_ID:-}" && -f "$key_path" ]]; then
  auth=(-authenticationKeyPath "$key_path" -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")
fi

build="$here/app/build"
rm -rf "$build"
xcodebuild archive \
  -project CommyTV.xcodeproj -scheme CommyTV -configuration Release \
  -destination generic/platform=tvOS -archivePath "$build/CommyTV.xcarchive" \
  -allowProvisioningUpdates "${auth[@]}" \
  DEVELOPMENT_TEAM="$APPLE_DEVELOPMENT_TEAM" \
  PRODUCT_BUNDLE_IDENTIFIER="$release_ios_bundle_id" \
  COMMY_APP_NAME="$release_app_name" \
  ASSETCATALOG_COMPILER_APPICON_NAME="$release_app_name" \
  COMMY_ACCOUNT_SERVER="$account_server" \
  MARKETING_VERSION="$release_app_version" \
  CURRENT_PROJECT_VERSION="$build_number"

cat > "$build/export.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key>
  <string>app-store-connect</string>
  <key>teamID</key>
  <string>$APPLE_DEVELOPMENT_TEAM</string>
  <key>signingStyle</key>
  <string>automatic</string>
  <key>destination</key>
  <string>export</string>
</dict>
</plist>
PLIST
xcodebuild -exportArchive -archivePath "$build/CommyTV.xcarchive" -exportPath "$build/export" \
  -exportOptionsPlist "$build/export.plist" -allowProvisioningUpdates "${auth[@]}"

ipa="$(find "$build/export" -name '*.ipa' | head -n 1)"
[ -n "$ipa" ] || { echo "no signed Apple TV app was built" >&2; exit 1; }
out="$build/CommyTV-$version-$build_number.ipa"
cp "$ipa" "$out"
unzip -p "$out" | expect_built_servers "The Apple TV app"
unzip -p "$out" 'Payload/*.app/Info.plist' | expect_ios_bundle_id "The Apple TV app"
echo "Built $out"

if [[ "$upload" == --testflight ]]; then
  xcrun altool --upload-app --type appletvos --file "$out" \
    --apiKey "$ASC_KEY_ID" --apiIssuer "$ASC_ISSUER_ID"
  echo "Sent to TestFlight"
fi
