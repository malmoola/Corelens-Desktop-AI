; Hooks into the NSIS installer (bundle.windows.nsis.installerHooks in
; tauri.conf.json).
;
; Versions up to 2.31.0 installed a second program in a folder of its own,
; `sidecar`, inside the installation directory: a private copy of Python
; that carried a collection's sessions. This version has no such program.
; An update only copies this version's files over the old ones: it does not
; run the old uninstaller, and this version's uninstaller removes only the
; files this version installed. Without this hook the whole folder would
; stay after an update, and after a later uninstall as well.
;
; After the install, not before it: the installer has by then checked that
; the application is closed, so nothing of the old version is still running
; from the folder. A file that cannot be removed all the same is left, and
; the next install tries again; nothing is put off until a restart.
;
; The same holds for a catalog this version no longer has. Every `*.yaml`
; in the catalog folder is read at each collection, so an old one left
; behind would be read as if it were this version's. Versions up to 2.31.0
; carried one for Meraki, which is read through its own Dashboard API
; client and never through a catalog, and one each for ESXi and Windows
; hosts, which this version does not read.
!macro NSIS_HOOK_POSTINSTALL
  RMDir /r "$INSTDIR\sidecar"
  Delete "$INSTDIR\catalog\meraki.yaml"
  Delete "$INSTDIR\catalog\esxi.yaml"
  Delete "$INSTDIR\catalog\windows.yaml"
!macroend
