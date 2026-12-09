#!/usr/bin/env bash
# moon run ios:archive: archive the Release app, sign it with the Apple
# Distribution identity and the App Store profile, and upload it for internal
# TestFlight testing only. Run scripts/testflight.sh instead: it prepares the
# keychain, the profile, and every variable below.
set -euo pipefail

for name in DEPLOY_API_URL DEPLOY_API_HOST VERSION BUILD_NUMBER DEVELOPMENT_TEAM \
  DOGSLED_APP_PROFILE ASC_KEY_PATH ASC_KEY_ID ASC_ISSUER_ID; do
  if [[ -z ${!name:-} ]]; then
    printf 'ios:archive: %s is required. Run scripts/testflight.sh.\n' "$name" >&2
    exit 1
  fi
done
profile_format='^[A-Za-z0-9. -]+$'
if [[ ! $DOGSLED_APP_PROFILE =~ $profile_format ]]; then
  printf 'ios:archive: Unexpected profile name.\n' >&2
  exit 1
fi
if [[ $(xcodebuild -help 2>&1) != *testFlightInternalTestingOnly* ]]; then
  printf 'ios:archive: This Xcode cannot export for internal TestFlight testing only.\n' >&2
  exit 1
fi

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
archive="$root/target/ios/Dogsled.xcarchive"
work=$(mktemp -d "${TMPDIR:-/tmp}/dogsled-export.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
auth=(
  -allowProvisioningUpdates
  -authenticationKeyPath "$ASC_KEY_PATH"
  -authenticationKeyID "$ASC_KEY_ID"
  -authenticationKeyIssuerID "$ASC_ISSUER_ID"
)

cd "$root/apps/ios"
rm -rf "$archive"
mkdir -p "$(dirname "$archive")"
xcodebuild archive \
  -skipMacroValidation \
  -quiet \
  -project Dogsled.xcodeproj \
  -scheme Dogsled \
  -configuration Release \
  -destination generic/platform=iOS \
  -archivePath "$archive" \
  -derivedDataPath "$root/target/ios/DerivedData/archive" \
  CODE_SIGN_STYLE=Manual \
  "CODE_SIGN_IDENTITY=Apple Distribution" \
  "DEVELOPMENT_TEAM=$DEVELOPMENT_TEAM" \
  "DOGSLED_APP_PROFILE=$DOGSLED_APP_PROFILE" \
  "MARKETING_VERSION=$VERSION" \
  "CURRENT_PROJECT_VERSION=$BUILD_NUMBER"

info="$archive/Products/Applications/Dogsled.app/Info.plist"
if [[ $(plutil -extract CFBundleIdentifier raw "$info") != ee.dogsled.ios ||
  $(plutil -extract CFBundleShortVersionString raw "$info") != "$VERSION" ||
  $(plutil -extract CFBundleVersion raw "$info") != "$BUILD_NUMBER" ]]; then
  printf 'ios:archive: The archive does not match the bundle, version, and build.\n' >&2
  exit 1
fi
# The same origin and transport check as ios:release-check, on the signed app.
swift "$root/.config/momokaya/ios/check-release.swift" \
  --check-config "$info" \
  --approved-origin "$DEPLOY_API_URL"

options="$work/ExportOptions.plist"
cat > "$options" << PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>upload</string>
  <key>teamID</key><string>$DEVELOPMENT_TEAM</string>
  <key>signingStyle</key><string>manual</string>
  <key>signingCertificate</key><string>Apple Distribution</string>
  <key>provisioningProfiles</key>
  <dict>
    <key>ee.dogsled.ios</key><string>$DOGSLED_APP_PROFILE</string>
  </dict>
  <key>testFlightInternalTestingOnly</key><true/>
  <key>manageAppVersionAndBuildNumber</key><false/>
  <key>uploadSymbols</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$options" > /dev/null

xcodebuild -exportArchive \
  -archivePath "$archive" \
  -exportPath "$work/export" \
  -exportOptionsPlist "$options" \
  "${auth[@]}"
