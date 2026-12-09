#!/usr/bin/env bash
# Copier-managed. Run BoltFFI for the iOS deployment target of the app.
#
# cc-rs and rustc read IPHONEOS_DEPLOYMENT_TARGET. Without it, cc-rs builds C
# sources for the installed SDK version, which can be newer than the minimum
# of the app. apps/ios/project.yml owns the target. XcodeGen resolves it with
# the shared include, as `xcodegen generate` does.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
dump=$(mktemp -d)
trap 'rm -rf "$dump"' EXIT

(cd "$root/apps/ios" && xcodegen dump --type parsed-json --file "$dump/project.json")
if ! version=$(plutil -extract options.deploymentTarget.iOS raw -o - "$dump/project.json" 2>/dev/null) ||
  [[ ! $version =~ ^([0-9]+)\.([0-9]+)(\.([0-9]+))?$ ]]; then
  echo 'apps/ios/project.yml must set options.deploymentTarget.iOS, for example "26.0".' >&2
  exit 1
fi
# Format the version as XcodeGen writes the Xcode build setting.
target=${BASH_REMATCH[1]}.${BASH_REMATCH[2]}
patch=${BASH_REMATCH[4]:-0}
if ((10#$patch > 0)); then
  target=$target.$patch
fi

echo "iOS deployment target: $target (apps/ios/project.yml)" >&2
export IPHONEOS_DEPLOYMENT_TARGET=$target
exec boltffi "$@"
