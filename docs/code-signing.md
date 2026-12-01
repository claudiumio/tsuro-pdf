# Code signing policy

What TsuroPDF signs, who approves it, and what a signature does and does not buy the person installing it.

## What ships today

| Platform | Artifact | Signature | First launch |
| --- | --- | --- | --- |
| macOS Apple Silicon | `.dmg` | ad-hoc (`codesign -s -`), no Apple Developer Program | Gatekeeper warns: right-click → Open |
| Windows x64 | NSIS `.exe` | none | SmartScreen: More info → Run anyway |

macOS notarization requires a paid Apple Developer Program membership, so releases stay ad-hoc until there is one. On Windows the free route is [SignPath Foundation](https://signpath.org/): for open-source projects it issues a certificate to the Foundation and signs the artifact built by this repository's GitHub Actions workflow. This project is **not enrolled yet**. Once it is, the Windows installer is signed inside `.github/workflows/release.yml` and the table above reads "Authenticode, certificate by SignPath Foundation".

A signature from a public certificate authority names the publisher and makes tampering detectable after download. It does not, by itself, clear the SmartScreen reputation warning on the first downloads: reputation accrues per publisher and per build. The only route that shows no warning from the very first install is a Microsoft Store MSIX package, which the Store re-signs after certification. Neither route changes what the app does.

## How a release is built and signed

Every artifact is built by GitHub Actions from the tagged commit on `main`, and only after `cargo test -p tsuro` and `cargo test -p tsuro-sign` pass (`.github/workflows/pr.yml`, `.github/workflows/review.yml`). Nothing is signed that was not built from this repository.

- The signed artifact is `dist/TsuroPDF-{version}-x86_64-pc-windows-msvc-setup.exe`, produced by `scripts/bundle-windows.ps1`.
- `.github/workflows/release.yml` uploads that build artifact, submits the signing request to SignPath, and waits for an approver.
- SignPath's open-source policy requires a human approval for every signing request. The workflow waits up to one hour for it; if no approver answers in that time, the release fails rather than publishing an unsigned file as if it were signed.
- After signing, the workflow reads the Authenticode status of the published file and fails the release unless it is `Valid`.
- `SHA256SUMS` is computed from the signed file, so the checksum a user verifies is the checksum of what was signed.

## Team roles

- Committers and reviewers: [contributors who merged code](https://github.com/claudiumio/tsuro-pdf/graphs/contributors). Every change reaches `main` through a pull request with green CI.
- Approvers: the [repository owner](https://github.com/claudiumio), who decides whether a given release may be signed. Every signing request is approved by hand.

## Privacy policy

TsuroPDF collects no telemetry and writes nothing outside your own machine. It contacts GitHub, and only in these two cases: once per session it sends an unauthenticated `GET` to `https://api.github.com/repos/claudiumio/tsuro-pdf/releases/latest` to learn whether a newer release exists, and when you accept an update it downloads that release's installer and its `SHA256SUMS` from `https://github.com/claudiumio/tsuro-pdf/releases/download/...` so it can verify the checksum and install it. Those requests carry no user data and go to no one else. This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.
