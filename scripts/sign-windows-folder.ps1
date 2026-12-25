# Sign every PE in a folder of programs the Windows installer carries beside
# the application.
#
#   pwsh scripts/sign-windows-folder.ps1 [-Folder visio] [-Thumbprint <cert thumbprint>]
#
# Tauri's own signing covers corelens-desktop-ai.exe and the installer; it does not
# touch resources, so such a folder is signed here, before `tauri build`
# packs it. -Folder names the folder under src-tauri\: `visio`, libvisio's
# converter (scripts/windows-libvisio.mjs), is the one there is. Every PE
# ends up signed:
#
#   - already signed by its publisher with a signature Windows trusts:
#     left as it is: a trusted publisher's signature is worth more than a
#     second one of ours on top;
#   - unsigned: signed with the configured certificate, SHA-256,
#     timestamped.
#
# The check afterwards is that the signer is *our* certificate, not that
# Windows trusts it: a self-signed certificate is reported "UnknownError"
# on a machine that does not trust its root, which is every CI runner, and
# is exactly as trusted as the signature on corelens-desktop-ai.exe itself.
#
# Every failure is an annotation (::error), readable without the job log,
# which needs admin rights to download.
#
# With no certificate configured it signs nothing and says so; docs/SIGNING.md.
param(
  [string]$Thumbprint = $env:CORELENS_SIGN_THUMBPRINT,
  [string]$TimestampUrl = "http://timestamp.digicert.com",
  [ValidateSet("visio")]
  [string]$Folder = "visio"
)
$ErrorActionPreference = "Stop"
function Fail([string]$message) {
  Write-Host "::error title=Folder signing::$message"
  exit 1
}
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
$dir = Join-Path $root "src-tauri\$Folder"
if (-not (Test-Path $dir)) { Fail "no $Folder under $dir; its layout script did not run" }
$pes = @(Get-ChildItem -Recurse $dir -Include *.exe, *.dll)

if ([string]::IsNullOrWhiteSpace($Thumbprint)) {
  $unsigned = @($pes | Where-Object { (Get-AuthenticodeSignature $_.FullName).Status -ne "Valid" })
  Write-Host "::notice title=Folder signing::No certificate configured - $($unsigned.Count) of $($pes.Count) $Folder PE files are UNSIGNED."
  exit 0
}

$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
  Sort-Object FullName -Descending | Select-Object -First 1
if (-not $signtool) { Fail "signtool.exe not found under Windows Kits\10\bin" }

$publisher = 0
$ours = 0
$failed = @()
foreach ($pe in $pes) {
  $before = Get-AuthenticodeSignature $pe.FullName
  if ($before.Status -eq "Valid") { $publisher++; continue }
  $out = & $signtool.FullName sign /sha1 $Thumbprint /fd sha256 /tr $TimestampUrl /td sha256 $pe.FullName 2>&1
  if ($LASTEXITCODE -ne 0) {
    $failed += "$($pe.Name): signtool $LASTEXITCODE $(($out | Select-Object -Last 2) -join ' ')"
    continue
  }
  $after = Get-AuthenticodeSignature $pe.FullName
  if (-not $after.SignerCertificate -or $after.SignerCertificate.Thumbprint -ne $Thumbprint) {
    $failed += "$($pe.Name): signer is $($after.SignerCertificate.Thumbprint), status $($after.Status)"
    continue
  }
  $ours++
}
if ($failed.Count -gt 0) {
  Fail ("{0} of {1} not signed: {2}" -f $failed.Count, $pes.Count, ($failed | Select-Object -First 5) -join '; ')
}
Write-Host "::notice title=Folder signing::$($pes.Count) $Folder PE files signed: $publisher by their publisher (kept), $ours by the configured certificate."
