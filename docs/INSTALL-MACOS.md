# Installing Corelens Desktop AI on a Mac

The macOS build is a universal app (Apple Silicon and Intel) in a `.dmg`.
It needs **macOS 11 (Big Sur) or later**, with Safari 16.4 or later, which
is what draws its window: on macOS 11 and 12, keep Safari up to date in
Software Update. An older Mac is told by macOS that the app cannot be
opened there.

A build made with the project's Apple signing configured is **signed with a
Developer ID and notarized by Apple**: it opens with a double-click like any
other app. A build made without it (a fork's, or a release up to 2.22.10)
is **signed ad hoc and not notarized**: macOS will not open it with a
double-click the first time. A release that Apple had not yet answered for
when it was built is signed with the Developer ID and not notarized, and is
opened the first time the same way. Nothing about that changes what the app
does; it changes only how macOS greets it. To see which one you have, after
installing it:

```sh
spctl --assess --type execute -vv "/Applications/Corelens Desktop AI.app"
```

`accepted` with `source=Notarized Developer ID` is the notarized one.
`codesign -dv --verbose=2` on the same path names who signed it.

## 1. Install

Open the `.dmg` and drag *Corelens Desktop AI* to *Applications*.

## 2. Open it the first time

**A notarized build:** double-click it. macOS says it was downloaded from
the internet and asks once whether to open it; choose **Open**.

**A build that is not notarized:** double-click it; macOS says it cannot
check the app. Then open *System Settings → Privacy & Security*, scroll to
the message about Corelens Desktop AI and choose **Open Anyway**, then
**Open**. From then on it opens normally.

## 3. Where it keeps things

The database and the logs are under
`~/Library/Application Support/Corelens Desktop AI/`, the window's own
storage under `~/Library/WebKit/com.ritajit.corelens-desktop-ai/`, and AI
providers' API keys in the login keychain under *Corelens Desktop AI*.
Saved device logins are in the database, encrypted in the vault with a key
made from your passphrase; that key is kept in the keychain too only if you
tick *Open by itself on this computer*. Removing the app from
*Applications* leaves all three; delete the two folders and those keychain
items to remove them too.
