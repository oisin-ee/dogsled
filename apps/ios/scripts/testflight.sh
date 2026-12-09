#!/usr/bin/env bash
# Upload one signed Dogsled build to internal TestFlight from the hosted
# ios-testflight workflow. The version comes from .release-please-manifest.json,
# and the run must be on main or on that version's release tag. A rerun of the
# same run number verifies the build that it already uploaded.
set +x
set -euo pipefail

fail() {
  printf 'testflight: %s\n' "$1" >&2
  exit 1
}

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
scripts="$root/apps/ios/scripts"
cd "$root"

VERSION=$(jq -r '."."' .release-please-manifest.json)
[[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "The release manifest has no version."
case ${GITHUB_REF:-} in
  refs/heads/main | "refs/tags/v$VERSION") ;;
  *) fail "Run this from main or from the tag v$VERSION." ;;
esac
[[ ${BUILD_NUMBER:-} =~ ^[1-9][0-9]*$ ]] || fail "BUILD_NUMBER must be a positive integer."
for name in ASC_PRIVATE_KEY_P8 ASC_KEY_ID ASC_ISSUER_ID ASC_DISTRIBUTION_P12_B64 \
  ASC_DISTRIBUTION_P12_PASSWORD ASC_DISTRIBUTION_CERT_ID DOGSLED_APPROVED_ORIGIN; do
  [[ -n ${!name:-} ]] || fail "Configure $name in the testflight environment."
done
export VERSION BUILD_NUMBER

# The origin is http://<IPv4>:<port>. Mask it and its host, as native-release
# does, and replace both in any output that this script prints.
octet='(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])'
format="^http://($octet(\\.$octet){3}):[1-9][0-9]{0,4}$"
[[ $DOGSLED_APPROVED_ORIGIN =~ $format ]] || fail "DOGSLED_APPROVED_ORIGIN must be http://<IPv4>:<port>."
host=${BASH_REMATCH[1]}
port=${DOGSLED_APPROVED_ORIGIN##*:}
((port <= 65535)) || fail "DOGSLED_APPROVED_ORIGIN has an invalid port."
printf '::add-mask::%s\n' "$DOGSLED_APPROVED_ORIGIN" "$host"
export DEPLOY_API_URL=$DOGSLED_APPROVED_ORIGIN DEPLOY_API_HOST=$host
unset DOGSLED_APPROVED_ORIGIN GITHUB_ENV GITHUB_OUTPUT GITHUB_STEP_SUMMARY

umask 077
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/dogsled-testflight.XXXXXXXX")
keychain="$work/signing.keychain-db"
keychains=()
while IFS= read -r line; do
  line=${line//\"/}
  keychains+=("${line#"${line%%[![:space:]]*}"}")
done < <(security list-keychains -d user)
cleanup() {
  security list-keychains -d user -s "${keychains[@]}"
  security delete-keychain "$keychain" 2> /dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

export ASC_KEY_PATH="$work/AuthKey.p8"
printf '%s\n' "$ASC_PRIVATE_KEY_P8" > "$ASC_KEY_PATH"
unset ASC_PRIVATE_KEY_P8

# Sign with the Apple Distribution identity in a temporary keychain. Apple
# issues that certificate under the WWDR G3 intermediate.
# https://www.apple.com/certificateauthority/
password=$(openssl rand -hex 32)
wwdr="$work/AppleWWDRCAG3.cer"
p12="$work/distribution.p12"
curl --fail --silent --show-error --location \
  https://www.apple.com/certificateauthority/AppleWWDRCAG3.cer --output "$wwdr"
printf '%s  %s\n' dcf21878c77f4198e4b4614f03d696d89c66c66008d4244e1b99161aac91601f "$wwdr" |
  shasum -a 256 -c > /dev/null
printf '%s' "$ASC_DISTRIBUTION_P12_B64" | base64 --decode > "$p12"
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 7200 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$wwdr" -k "$keychain" > /dev/null
security import "$p12" -k "$keychain" -P "$ASC_DISTRIBUTION_P12_PASSWORD" -T /usr/bin/codesign > /dev/null
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" > /dev/null
security list-keychains -d user -s "$keychain" "${keychains[@]}"
rm -f "$p12"
unset ASC_DISTRIBUTION_P12_B64 ASC_DISTRIBUTION_P12_PASSWORD password

# The identity's name ends with its team: "Apple Distribution: <name> (<team>)".
identity=$(security find-identity -v -p codesigning "$keychain" | grep -m1 '"Apple Distribution: ' || true)
team_format='\(([A-Z0-9]{10})\)"$'
[[ $identity =~ $team_format ]] || fail "The p12 holds no valid Apple Distribution identity."
export DEVELOPMENT_TEAM=${BASH_REMATCH[1]}
printf '::add-mask::%s\n' "$DEVELOPMENT_TEAM"

asc() {
  proto run node -- "$scripts/app-store-connect.mjs" "$@"
}

# Each phase prints its result last; progress goes to standard error.
decision=$(asc preflight)
if [[ ${decision##*$'\n'} == archive ]]; then
  profile=$(asc profile)
  export DOGSLED_APP_PROFILE=${profile##*$'\n'}
  # Print the tail only after replacing the host, port, and team. The origin
  # is http://<host>:<port>, so no origin text remains.
  status=0
  out=$(proto run moon -- run ios:archive 2>&1) || status=$?
  lines=40
  ((status == 0)) || lines=200
  out=$(tail -n "$lines" <<< "$out")
  out=${out//"$host"/<host>}
  out=${out//"$port"/<port>}
  out=${out//"$DEVELOPMENT_TEAM"/<team>}
  printf '%s\n' "$out" >&2
  ((status == 0)) || fail "ios:archive failed."
fi
asc verify
