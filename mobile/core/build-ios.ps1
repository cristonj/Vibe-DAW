$ErrorActionPreference = "Stop"
Push-Location $PSScriptRoot
try {
    if ($IsMacOS) {
        $sdk = xcrun --sdk iphoneos --show-sdk-path
        $env:CC_aarch64_apple_ios = xcrun --find clang
        $env:AR_aarch64_apple_ios = xcrun --find ar
    } else {
        New-Item -ItemType Directory -Force target | Out-Null
        rustc ios-rustc.rs -o target/ios-rustc.exe
        if ($LASTEXITCODE) { throw "Wrapper build failed" }
        $env:RUSTC_WRAPPER = "$PSScriptRoot/target/ios-rustc.exe"
        $llvm = "Z:/Orchard/toolchains/llvm-23.1.4/bin"
        $sdk = "Z:/Orchard/toolchains/xcode-27.1/Xcode.app/Contents/Developer/Platforms/iPhoneOS.platform/Developer/SDKs/iPhoneOS.sdk"
        $env:CC_aarch64_apple_ios = "$llvm/clang.exe"
        $env:AR_aarch64_apple_ios = "$llvm/llvm-ar.exe"
    }
    $env:SDKROOT = $sdk
    $env:IPHONEOS_DEPLOYMENT_TARGET = "16.0"
    $env:CFLAGS_aarch64_apple_ios = "--target=arm64-apple-ios16.0 -isysroot $sdk"
    cargo build --release --target aarch64-apple-ios --target-dir target
    if ($LASTEXITCODE) { throw "Build failed" }
    $out = "../app/modules/vibe-connect/ios/lib"
    New-Item -ItemType Directory -Force $out | Out-Null
    Copy-Item include/vibe_connect.h $out
    Copy-Item target/aarch64-apple-ios/release/libvibe_connect_core.a $out
} finally { Pop-Location }
