#!/usr/bin/env bash
# Run Expo prebuild + pod install first. Builds distinct iPhone and Duo apps
# from the same responsive source, without changing the generated project.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MODE="${1:-device}"
case "$MODE" in device|simulator) ;; *) echo 'Usage: release-ios-variants.sh [device|simulator]' >&2; exit 2 ;; esac
for variant in iphone duo; do
  identifier=com.bobwork.mobile
  display_name='Bob Mobile'
  verify_args=(--iphone)
  if [[ "$variant" == duo ]]; then
    identifier=com.bobwork.mobile.duo
    display_name='Bob Mobile Duo'
    verify_args=(--duo)
  fi
  derived="$ROOT/.release/variants/$variant/$MODE"
  args=(-workspace "$ROOT/ios/BobMobile.xcworkspace" -scheme BobMobile -configuration Release -derivedDataPath "$derived" "BOB_MOBILE_APP_IDENTIFIER=$identifier" "BOB_MOBILE_DISPLAY_NAME=$display_name" "BOB_MOBILE_VARIANT=$variant")
  if [[ "$MODE" == device ]]; then
    args+=(-destination 'generic/platform=iOS' CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO 'CODE_SIGN_IDENTITY=')
    platform=iphoneos
    verify_args+=(--unsigned)
  else
    args+=(-sdk iphonesimulator -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=YES CODE_SIGN_IDENTITY=-)
    platform=iphonesimulator
  fi
  ENTRY_FILE=index.ts xcodebuild "${args[@]}" build
  node "$ROOT/scripts/verify-release-ios.mjs" "$derived/Build/Products/Release-$platform/BobMobile.app" "${verify_args[@]}"
done
