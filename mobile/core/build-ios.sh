#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ "${EAS_BUILD_PLATFORM:-ios}" != ios ]; then exit 0; fi
# A library built ahead of time (for example with build-ios.ps1) ships as is.
if [ -f ../app/modules/vibe-connect/ios/lib/libvibe_connect_core.a ] && [ -z "${VIBE_REBUILD_CORE:-}" ]; then exit 0; fi
export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v rustup >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
rustup target add aarch64-apple-ios
export SDKROOT="$(xcrun --sdk iphoneos --show-sdk-path)"
export IPHONEOS_DEPLOYMENT_TARGET=16.0
export CC_aarch64_apple_ios="$(xcrun --find clang)"
export AR_aarch64_apple_ios="$(xcrun --find ar)"
export CFLAGS_aarch64_apple_ios="--target=arm64-apple-ios16.0 -isysroot $SDKROOT"
cargo build --release --target aarch64-apple-ios --target-dir target
out=../app/modules/vibe-connect/ios/lib
mkdir -p "$out"
cp target/aarch64-apple-ios/release/libvibe_connect_core.a include/vibe_connect.h "$out/"
