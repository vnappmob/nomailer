---
title: Code signing
description: How downloads and updates are signed, and installing on Windows and Linux.
sidebar:
  order: 7
---

How NoMailer's downloads and updates are signed, and what that means when you install it.

| Platform | Signature |
| --- | --- |
| macOS | Signed with an Apple Developer ID and notarized by Apple. It opens without warnings. |
| Windows (preview) | **Not signed.** A Windows code signing certificate costs money every year, and NoMailer is free. |
| Linux (preview) | The `.AppImage` isn't signed, like most apps outside the distribution repositories. |
| Updates | Every update is signed with NoMailer's own update key, which is separate from the Apple identity. An installed app refuses an update that isn't signed with it, or whose signature belongs to a different version. |

## Installing on Windows

Because the installer isn't signed, Windows SmartScreen says "Windows protected your PC" the first time. Click **More info → Run anyway**.

## Installing on Linux

Make the AppImage executable and run it:

```sh
chmod +x nomailer_*.AppImage
./nomailer_*.AppImage
```

## Where to download

Only download NoMailer from this website or the [GitHub releases page](https://github.com/vnappmob/nomailer/releases). A copy from anywhere else is not NoMailer's. Releases are built from the source code of a tagged version, which you can read in the [repository](https://github.com/vnappmob/nomailer).

## Verify your download

Every release has a `SHA256SUMS.txt` and a build provenance attestation for each installer. The Windows and Linux builds aren't signed, so these are the way to check them.

Checksum on macOS and Linux, in the folder that holds the download and `SHA256SUMS.txt`:

```sh
shasum -a 256 -c --ignore-missing SHA256SUMS.txt
```

Checksum on Windows (PowerShell); compare the result with the file's line in `SHA256SUMS.txt`:

```powershell
Get-FileHash .\NoMailer_X.Y.Z_x64-setup.exe -Algorithm SHA256
```

Provenance, with the [GitHub CLI](https://cli.github.com); it succeeds only for a file built by NoMailer's release workflow:

```sh
gh attestation verify <file> --repo vnappmob/nomailer
```

On macOS, `spctl -a -vv /Applications/NoMailer.app` and `codesign -dv --verbose=2 /Applications/NoMailer.app` show the Developer ID that signed the app.
