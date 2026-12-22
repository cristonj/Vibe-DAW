# Vibe Connect

Run `cargo test` and `cargo clippy --all-targets` here. The transport test uses direct local addresses.

For an arm64 iPhone build, run `.\build-ios.ps1` on Windows with Orchard and
`rustup target add aarch64-apple-ios`, or `bash build-ios.sh` on macOS with Xcode.
Both stage the library and C header in the Expo module's ignored ios/lib directory.

For EAS, include mobile/core in the upload and set the app's package.json script
`"eas-build-pre-install": "bash ../core/build-ios.sh"`. It installs rustup if
missing, adds the device target and builds before pod installation. Simulator
builds need a separate simulator archive.
