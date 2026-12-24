# iPhone app release

The app is in `mobile/app`. Its Rust networking library is in `mobile/core`. Releases are manual, and there are no over-the-air updates: every change needs a new build.

| | |
| --- | --- |
| Bundle ID | `org.vibedaw.app` |
| App Store ID | `6825012825` |
| Apple team | `FRW37USW79` |
| EAS project | `2bed4eb6-60cb-45e2-a29f-466d8f72564f`, owner `crisj` |

## Check it on Windows

[Orchard](../mobile/core/README.md) builds and runs the app without a Mac.

```powershell
cd mobile/core; cargo test; .\build-ios.ps1; cd ../..
cd mobile/app; npm ci; npx tsc --noEmit; npm test; cd ../..
orchard build --project mobile/app --build-profile production --plan-only
```

`--plan-only` prints the plan without building. To build an ad hoc signed test archive, replace it with `--execute --out <folder>`. Run `orchard sim --help` for simulator options. Before release, also test pairing, the camera, audio and local network access on a real iPhone.

## Set the version

1. Set `version` in `mobile/app/app.config.ts` and `mobile/app/package.json`. App Store Connect needs a higher version for each public release.
2. Leave the build number alone. EAS stores it and raises it for each production build.
3. Update `mobile/store/en-US/whats_new.txt`, then run `node mobile/store/check.mjs`.

## Build and upload

1. Merge to `main`.
2. In GitHub, open **Actions → iOS app → Run workflow**.
3. Leave **submit** off to build only. Turn it on to upload the finished build to App Store Connect. Submission requires `main`.

The workflow tests the Rust core, checks the TypeScript, then builds on an EAS Mac. It needs the `EXPO_TOKEN` repository secret. Signing credentials and the App Store Connect API key are stored in EAS.

The Rust library is not in Git. On the EAS Mac, the `eas-build-pre-install` script in `mobile/app/package.json` runs `mobile/core/build-ios.sh`. It must install rustup and the `aarch64-apple-ios` target if they are missing, build against the `xcrun` iPhone SDK and leave `libvibe_connect_core.a` in `mobile/app/modules/vibe-connect/ios/lib/`. If linking fails, check that step of the EAS log first.

Uploading does not request App Review or release the app. In App Store Connect:

1. Wait for processing, then test the build in TestFlight.
2. Copy the text from `mobile/store/en-US/` and add current screenshots. The app supports iPad, so iPad screenshots are required too.
3. Select the build, check App Privacy and export compliance, then submit for review.
4. Release it manually after approval.

## App Review

Reviewers do not have a hosting computer. They can tap **Try the demo** on the pairing screen to use sample songs and a scripted Producer on the phone. No account is needed. Paste `mobile/store/en-US/review_notes.txt` into the review notes and check that every step works in the submitted build.

Producer on a real host sends prompts and song details to the AI provider connected on that computer. Apple's guideline 5.1.2(i) requires apps to disclose sharing personal data with third-party AI and get permission first. Before submitting, confirm the app does this.

## App Privacy

Proposed answer: **Data Not Collected**. The owner must confirm it against the submitted build.

- The developer runs no server for the app and receives no songs, chats or analytics. There are no accounts, ads or tracking.
- Songs, mixes and messages travel encrypted between the phone and the paired computer.
- The camera scans a pairing QR code. The microphone records vocal takes on request. Takes stay on the phone until the musician sends them to the song, shares them or deletes them. Local network access is used to reach the computer.
- iroh's discovery and relay services can see IP addresses and device IDs, but not the content. Apple counts data kept by third-party partners as collected, so check iroh's retention policy.
- Producer runs on the host. The [AI provider's terms](guide.md#privacy-and-provider-terms) apply to what the host sends.

## Export compliance

`app.config.ts` sets `ITSAppUsesNonExemptEncryption` to `false`. The reasoning is that iroh uses only standard TLS 1.3 over QUIC to protect connections, with no proprietary cryptography, and that this is exempt under Note 4 to Category 5, Part 2 of the US export rules.

**The owner must confirm this before submitting.** The encryption comes from the bundled Rust library, not from iOS. [Apple's documentation table](https://developer.apple.com/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption/) treats a standard algorithm outside Apple's operating system separately and asks for a French encryption declaration if the app is sold in France. Check whether you need the declaration, or leave France out of availability. Also check whether US rules require a self-classification report or a notice for public source code. If the exemption does not apply, change the setting to `true` and follow App Store Connect's questions. This page is not legal advice.

## Renew the distribution certificate

The shared Apple distribution certificate expires on **December 29, 2026**. Renew it before then:

1. In `mobile/app`, run `npx eas-cli@24.10.0 credentials --platform ios` and choose the production profile.
2. Create a new distribution certificate and a new App Store provisioning profile.
3. Update every other app that shares the certificate. Revoke the old one only after they have moved.
4. Run the workflow with **submit** off to confirm signing works.

Expiry stops new uploads. It does not remove the released app from the App Store.
