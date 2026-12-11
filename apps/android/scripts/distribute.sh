#!/usr/bin/env bash
# Upload one signed Dogsled APK to Firebase App Distribution from the hosted
# android-distribution workflow, for the owner's tester group only. The version
# comes from .release-please-manifest.json, and the run must be on main or on
# that version's release tag. The workflow run number is the version code.
#
# The APK holds the private origin, and the repository's logs are public. This
# script prints no tool output that could hold the origin or a download link.
set +x
set -euo pipefail

fail() {
  printf 'distribute: %s\n' "$1" >&2
  exit 1
}

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
cd "$root"

VERSION=$(jq -r '."."' .release-please-manifest.json)
[[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "The release manifest has no version."
case ${GITHUB_REF:-} in
  refs/heads/main | "refs/tags/v$VERSION") ;;
  *) fail "Run this from main or from the tag v$VERSION." ;;
esac
[[ ${BUILD_NUMBER:-} =~ ^[1-9][0-9]{0,8}$ ]] || fail "BUILD_NUMBER must be a positive integer."
for name in DOGSLED_APPROVED_ORIGIN ANDROID_UPLOAD_KEYSTORE_B64 ANDROID_UPLOAD_KEYSTORE_PASSWORD \
  ANDROID_UPLOAD_KEY_ALIAS ANDROID_UPLOAD_KEY_PASSWORD FIREBASE_SERVICE_ACCOUNT_JSON \
  FIREBASE_APP_ID FIREBASE_TESTER_GROUPS FIREBASE_CLI; do
  [[ -n ${!name:-} ]] || fail "Configure $name in the android-distribution environment."
done

# The origin is http://<IPv4>:<port>. Mask it and its host, as native-release
# does, and replace both in any output that this script prints.
octet='(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])'
format="^http://($octet(\\.$octet){3}):[1-9][0-9]{0,4}$"
[[ $DOGSLED_APPROVED_ORIGIN =~ $format ]] || fail "DOGSLED_APPROVED_ORIGIN must be http://<IPv4>:<port>."
host=${BASH_REMATCH[1]}
port=${DOGSLED_APPROVED_ORIGIN##*:}
((port <= 65535)) || fail "DOGSLED_APPROVED_ORIGIN has an invalid port."
printf '::add-mask::%s\n' "$DOGSLED_APPROVED_ORIGIN" "$host"
export ANDROID_API_URL=$DOGSLED_APPROVED_ORIGIN
unset GITHUB_ENV GITHUB_OUTPUT GITHUB_STEP_SUMMARY

umask 077
work=$(mktemp -d "${RUNNER_TEMP:-/tmp}/dogsled-distribute.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

printf '%s' "$ANDROID_UPLOAD_KEYSTORE_B64" | base64 --decode > "$work/upload.jks"
printf '%s' "$FIREBASE_SERVICE_ACCOUNT_JSON" > "$work/firebase.json"
unset ANDROID_UPLOAD_KEYSTORE_B64 FIREBASE_SERVICE_ACCOUNT_JSON
export DOGSLED_ANDROID_KEYSTORE=$work/upload.jks \
  DOGSLED_ANDROID_KEYSTORE_PASSWORD=$ANDROID_UPLOAD_KEYSTORE_PASSWORD \
  DOGSLED_ANDROID_KEY_ALIAS=$ANDROID_UPLOAD_KEY_ALIAS \
  DOGSLED_ANDROID_KEY_PASSWORD=$ANDROID_UPLOAD_KEY_PASSWORD \
  DOGSLED_VERSION_NAME=$VERSION \
  DOGSLED_VERSION_CODE=$BUILD_NUMBER
unset ANDROID_UPLOAD_KEYSTORE_PASSWORD ANDROID_UPLOAD_KEY_ALIAS ANDROID_UPLOAD_KEY_PASSWORD

# Print only a scrubbed tail of a failed command: no links, host, or port.
quiet() {
  local out
  if ! out=$("$@" 2>&1); then
    out=$(tail -n 200 <<< "$out" | sed -E 's#[a-z]+://[^[:space:]]+#<link>#g')
    out=${out//"$host"/<host>}
    out=${out//"$port"/<port>}
    printf '%s\n' "$out" >&2
    return 1
  fi
}

# The release check builds the APK and verifies its policy, BuildConfig,
# ABIs, and signing configuration against the approved origin.
quiet moon run android:release-check || fail "android:release-check failed."
apk=apps/android/app/build/outputs/apk/release/app-release.apk
[[ -f $apk ]] || fail "The signed release APK is missing."
apksigner=$(find "$ANDROID_HOME/build-tools" -maxdepth 2 -name apksigner -type f | sort -V | tail -n 1)
[[ -x $apksigner ]] || fail "apksigner is missing."
quiet "$apksigner" verify "$apk" || fail "The APK signature does not verify."

# The CLI prints a public, one-hour download link. Keep its output in memory.
GOOGLE_APPLICATION_CREDENTIALS=$work/firebase.json quiet "$FIREBASE_CLI" \
  appdistribution:distribute "$apk" \
  --app "$FIREBASE_APP_ID" \
  --groups "$FIREBASE_TESTER_GROUPS" \
  --release-notes "Dogsled $VERSION (build $BUILD_NUMBER)" ||
  fail "The upload to Firebase App Distribution failed."
printf 'distribute: Dogsled %s (build %s) is in Firebase App Distribution.\n' "$VERSION" "$BUILD_NUMBER"
