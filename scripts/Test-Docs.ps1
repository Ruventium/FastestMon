# Check local documentation links and the files actually delivered to users.
param([switch]$Archives)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$docs = Get-ChildItem -LiteralPath $root -File -Filter '*.md' | Where-Object Name -ne 'AGENTS.md'
foreach ($doc in $docs) {
    $body = Get-Content -LiteralPath $doc.FullName -Raw
    foreach ($link in [regex]::Matches($body, '\]\(([^)#\s]+)')) {
        $path = $link.Groups[1].Value
        if ($path -match '^https?://') { continue }
        if (!(Test-Path -LiteralPath (Join-Path $root $path))) { throw "Broken link in $($doc.Name) to $path" }
    }
}
if (!$Archives) { return }
$version = (Select-String -Path "$root/Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach ($suffix in 'source','windows-x64-portable') {
    $zip = [IO.Compression.ZipFile]::OpenRead("$root/dist/FastestMon-$version-$suffix.zip")
    try {
        foreach ($doc in $docs) {
            $entry = $zip.GetEntry($doc.Name)
            if (!$entry) { throw "Missing $($doc.Name) in $suffix" }
            $stream = $entry.Open()
            try {
                if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $doc.FullName).Hash) {
                    throw "Stale $($doc.Name) in $suffix"
                }
            } finally { $stream.Dispose() }
        }
    } finally { $zip.Dispose() }
}
Write-Output "Verified $($docs.Count) documents in both archives."
