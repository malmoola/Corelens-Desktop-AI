# Signing

Three different signatures are involved. No secret is compiled into the
application: the keys below sign what is built and stay outside it, and a
copy downloads its updates as public files
([Where an update's installer comes from](#where-an-updates-installer-comes-from)).

| | What it proves | State |
| --- | --- | --- |
| **Updater signature** (minisign) | An update the app downloads was built by this repository's release job | **On.** Every release carries one; the app refuses an update without it |
| **Authenticode** (Windows code signing) | Who published the installer, shown by UAC and checked by SmartScreen | **On since 2.22.0**, with the product's own certificate authority rather than a public one: Windows shows the publisher on a machine that trusts its root |
| **Developer ID and notarization** (macOS) | Who published the app, and that Apple scanned that exact build, which is what lets it open with a double-click | **On when the Apple secrets are configured**; releases up to 2.22.10 were signed ad hoc |

## The updater signature

| Secret | Value |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | the minisign private key `tauri signer generate` wrote |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password, empty for a key made without one |

With the key set, `tauri build` writes a `.sig` beside the Windows installer
and beside the macOS update archive (`tauri.updater.conf.json` switches
that on), and the `release` job attaches them with `latest.json`. The
matching public key is `plugins.updater.pubkey` in `tauri.conf.json`; an
installed copy refuses any update whose signature does not verify against
it. Losing the private key means every installed copy stops being able to
update itself and has to be reinstalled by hand, so it is kept off the
repository and backed up.

## Where an update's installer comes from

The installers of a release are public files: release assets of the public
repository `Ritaj-LLC/corelens-desktop-ai-public`, release `vX.Y.Z`, at
`https://github.com/Ritaj-LLC/corelens-desktop-ai-public/releases/download/vX.Y.Z/<file name>`.
A copy downloads one as anybody could, with no credential: **no secret is
compiled into the application**, and no secret is given to a build to be
compiled in. Where a download comes from is not what makes it safe to
install. The signature above is: a copy installs only what verifies against
the public key it was built with, so a file that was changed, or one put at
another address, is refused.

- Each build is searched before anything of it is uploaded
  (`scripts/no-secrets-in-build.mjs`, the step *No secret in the build*):
  for a GitHub token, a private key, a minisign secret key, the keys of
  the usual services, and the value of each secret the job holds. A finding
  fails the build and names the kind and the place, never the value. The
  local build scripts run the same search.
- After the release's build has finished, `scripts/publish-update.sh X.Y.Z`
  puts its two update files in a release of the public repository and the
  update file, with each installer at its public address, at the update
  address.
- When that puts a newer version at the address, the update file that was
  live is kept as `before/X.Y.Z.json`, X.Y.Z being the newer version, in
  the same commit. It is what a copy of X.Y.Z asks when its person chooses
  to go back to the previous version, so the release before stays
  installable, signature and all. Each release has a file of its own,
  written once and never written over: a later release, a patch of an
  earlier line or a release put back with `--older` does not change what
  another version goes back to. A second run for the same version changes
  no file, and `--older` writes none under `before/`. A release whose file
  is not there offers its copies nothing to go back to; the script says so
  when it ends.
- The Windows installer of every release is sent to VirusTotal to be
  scanned (below), whose partners and paying users can fetch what is sent
  there. It holds nothing that is not public already.

### Versions up to 2.33.1

Versions up to 2.33.1 were built with a read-only token for a repository
that is not open to the public, where the installers were kept then, and
show it when they download from there. Those copies update to a later
version from the public address like any other, since the update file
names it. Two things are kept for them until that token is revoked:

- `scripts/publish-update.sh` still puts each release's two files in that
  repository as well, so nothing that was told an address there finds it
  empty.
- The files under `before/` that were written by those releases still name
  addresses there. A copy of 2.33.1 or earlier that goes back to the
  version before it downloads with the token, and can no longer do so once
  it is revoked; it is then given the earlier installer by hand. The file
  kept for the first release after 2.33.1 names the public address, and
  the script copies 2.33.1's two files into the public repository for it,
  each checked against the SHA-256 the earlier place reports.

Once copies have moved to a later version, the token is revoked, the
repository secret that held it is deleted, and the first of those two is
removed from the script.

## Authenticode, when there is a certificate

Nothing has to change in the build to turn it on. Two repository secrets,
at **Settings → Secrets and variables → Actions**:

| Secret | Value |
| --- | --- |
| `WINDOWS_CERTIFICATE` | `base64 -w0 <certificate>.pfx` — the PFX, exported with its issuing root inside it (`-certfile`) |
| `WINDOWS_CERTIFICATE_PASSWORD` | the PFX password |

and the **public** halves of the chain — the root and the signing
certificate, never a private key — committed under `brand/signing/` as
`.crt` files. The bundle job copies whatever is there beside the installer,
and fails if the secret's certificate is not one of them, so the notes
beside an installer can never describe a different signer.
`scripts/signing.test.mjs` checks that the signing certificate is marked for
code signing, is issued by a root published beside it, and has not expired.

`.github/actions/sign-windows` imports the PFX into the runner's certificate
store, deletes the file, and points the Tauri bundler at the imported key by
thumbprint, read back from the certificate rather than kept here.
Signatures are timestamped against `http://timestamp.digicert.com`: without
a timestamp a signature stops validating the day the certificate expires,
and an installer outlives that. The installer is signed, and so is every PE
of the Visio converter it carries that its publisher has not already signed
(`scripts/sign-windows-folder.ps1`).

## Developer ID and notarization on macOS

Nothing has to change in the build to turn it on or off. Five repository
secrets, at **Settings → Secrets and variables → Actions**:

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE` | `base64 -i <certificate>.p12` — a **Developer ID Application** certificate exported from Keychain Access with its private key |
| `APPLE_CERTIFICATE_PASSWORD` | the password chosen for that `.p12` |
| `APPLE_API_KEY_ID` | the id of an App Store Connect API key (Users and Access → Integrations) |
| `APPLE_API_ISSUER_ID` | that key's issuer id |
| `APPLE_API_KEY_P8` | the text of the key's `.p8` file |

`.github/actions/sign-macos` imports the certificate into a keychain made
for the run, deletes the file, and reads the identity's name back from the
certificate rather than keeping it here. With it:

- The bundler signs the app, sends it to Apple's notary service and staples
  the answer to it, before the disk image and the update archive are made.
- The disk image is then signed, notarized and stapled as well: it is what
  is downloaded, and a stapled answer is read with no network.
- The job then asks what a Mac will say: every program in the app signed by
  the one team, executables under the hardened runtime, both tickets valid,
  and Gatekeeper (`spctl --assess`) accepting the app and the disk image.
  Anything else fails the build.

Apple is waited for, a quarter of an hour at each of the two submissions,
and not longer. Its answer usually takes a few minutes, but it may hold a
submission for hours, a new developer account's first ones above all. With
no answer in that time the build goes on: the app is bundled again signed
with the Developer ID and not notarized, or, where the app was answered for
and the disk image was not, the image goes out signed and holding the
notarized app. A warning on the run says which. A refusal by Apple is an
answer, and fails the build. `.github/workflows/notary-status.yml`, run by
hand, asks Apple what became of a submission.

The keychain and the key file are removed at the end of the job, whatever
happened. With the certificate and no API key the app is signed and not
notarized, and says so in a notice. With neither it is signed ad hoc, as a
fork's build is, and `docs/INSTALL-MACOS.md` says what that asks of whoever
installs it.

The update archive is made from the app as it was notarized, so an
installed copy that updates itself receives a notarized one whenever the
release was. A copy installed from an
ad hoc build keeps its saved passwords: they are in the login keychain,
which asks once whether the newly signed app may read what the old one
stored.

## With no certificate

Not the case since 2.22.0, which is signed with the product's own CA's
certificate; this is what happens if the secret is ever removed. The signing action and `sign-windows-folder.ps1` each post a notice
that the build is **unsigned** and carry on; nothing fails. Each installer
is still scanned on VirusTotal and fails the build on any detection, its
SHA-256 goes into `SHA256SUMS.txt`, and CycloneDX SBOMs into `sbom/`. What
that means for whoever installs it is in `docs/INSTALL-WINDOWS.md`.

## Checking a build

On Windows:

```powershell
Get-AuthenticodeSignature .\Corelens-Desktop-AI_<version>_x64-setup.exe | Format-List
```

`Valid` on a machine that trusts the certificate's root, `UnknownError` /
`NotTrusted` on one that does not, and `NotSigned` for a build made with
no certificate configured.

On a Mac:

```sh
codesign -dv --verbose=2 "/Applications/Corelens Desktop AI.app"
spctl --assess --type execute -vv "/Applications/Corelens Desktop AI.app"
xcrun stapler validate "/Applications/Corelens Desktop AI.app"
```

The first names who signed it (`Authority=Developer ID Application: …` and
`TeamIdentifier=…`, or `Signature=adhoc`). The second is Gatekeeper's own
answer: `accepted` with `source=Notarized Developer ID` for a notarized
build. The third reads the stapled ticket.
