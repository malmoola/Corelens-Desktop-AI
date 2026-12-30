# Scan the installer on VirusTotal and fail on any detection:
# build → sign → VirusTotal scan → fail on any detection → publish.
#
#   pwsh .github/actions/virustotal/scan.ps1 -Path <installer.exe>
#
# Uploads through the v3 API (a large-file upload URL above 32 MB), waits
# for the analysis, and fails when any engine says malicious or suspicious.
# A detection ends it with exit code 3, and nothing else does: every other
# failure (the upload, the analysis, the answer) is exit code 1. The
# workflow reads that code to tell a flagged installer from a scan that
# could not be made.
# The installer carries the Visio converter's PEs inside it; VirusTotal
# unpacks NSIS installers and scans what is inside. With no API key, it says so
# and does nothing, like the signing step.
param([Parameter(Mandatory = $true)][string]$Path)
$ErrorActionPreference = "Stop"
function Fail([string]$m) { Write-Host "::error title=VirusTotal::$m"; exit 1 }
$key = $env:VIRUSTOTAL_API_KEY
if ([string]::IsNullOrWhiteSpace($key)) {
  Write-Host "::notice title=VirusTotal::No API key configured - the installer was NOT scanned."
  exit 0
}
$file = Get-Item $Path
$sha = (Get-FileHash $file.FullName -Algorithm SHA256).Hash.ToLower()
$headers = @{ "x-apikey" = $key }
$uploadUrl = "https://www.virustotal.com/api/v3/files"
if ($file.Length -gt 32MB) {
  $uploadUrl = (Invoke-RestMethod -Headers $headers -Uri "https://www.virustotal.com/api/v3/files/upload_url").data
}
# The upload goes through curl: PowerShell's -Form quotes the multipart
# boundary, which the large-file upload address refuses as a malformed body.
# The key reaches curl in a header file, never on its command line.
$headerFile = New-TemporaryFile
try {
  Set-Content -Path $headerFile -Value "x-apikey: $key" -NoNewline -Encoding ascii
  $raw = & curl.exe --silent --show-error --fail-with-body --request POST --header "@$($headerFile.FullName)" --form "file=@$($file.FullName)" $uploadUrl
  if ($LASTEXITCODE -ne 0) { Fail "upload of $($file.Name) failed (curl exit $LASTEXITCODE): $raw" }
} finally {
  Remove-Item -Force $headerFile -ErrorAction SilentlyContinue
}
$analysis = ($raw | ConvertFrom-Json).data.id
if ([string]::IsNullOrWhiteSpace($analysis)) { Fail "VirusTotal gave no analysis id for $($file.Name): $raw" }
$deadline = (Get-Date).AddMinutes(20)
do {
  Start-Sleep -Seconds 30
  $a = Invoke-RestMethod -Headers $headers -Uri "https://www.virustotal.com/api/v3/analyses/$analysis"
} while ($a.data.attributes.status -ne "completed" -and (Get-Date) -lt $deadline)
if ($a.data.attributes.status -ne "completed") { Fail "analysis of $($file.Name) did not finish in 20 minutes" }
$s = $a.data.attributes.stats
$link = "https://www.virustotal.com/gui/file/$sha"
if (($s.malicious + $s.suspicious) -gt 0) {
  # Which engine and what it calls it: what a false alarm is reported with.
  $named = @($a.data.attributes.results.PSObject.Properties |
    ForEach-Object { $_.Value } |
    Where-Object { $_.category -in "malicious", "suspicious" } |
    ForEach-Object { "$($_.engine_name): $($_.result)" }) -join "; "
  Write-Host "::error title=VirusTotal::flagged by $named"
  Write-Host "::error title=VirusTotal::$($file.Name): $($s.malicious) malicious, $($s.suspicious) suspicious of $($s.malicious + $s.suspicious + $s.undetected + $s.harmless) engines — $link"
  exit 3
}
Write-Host "::notice title=VirusTotal::$($file.Name) clean: $($s.undetected) undetected, $($s.harmless) harmless, 0 detections. SHA-256 $sha — $link"
