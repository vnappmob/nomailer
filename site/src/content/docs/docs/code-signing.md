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

Only download NoMailer from this website or the [GitHub releases page](https://github.com/vnappmob/nomailer/releases). Releases are built from the source code of a tagged version, which you can read in the [repository](https://github.com/vnappmob/nomailer).
