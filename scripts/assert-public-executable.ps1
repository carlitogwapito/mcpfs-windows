param(
    [Parameter(Mandatory = $true)]
    [string]$Path
)

$ErrorActionPreference = 'Stop'
$file = Get-Item -LiteralPath $Path
if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    $file.Length -lt 2 -or $file.Length -gt 32MB) {
    throw 'Expected an ordinary executable no larger than 32 MiB.'
}

$bytes = [IO.File]::ReadAllBytes($file.FullName)
$paths = '(?i)(?:[a-z]:[\\/](?:Users|Documents and Settings|Workspaces)[\\/]|/(?:home|Users)/)'
$utf16 = [Text.Encoding]::Unicode
$matched = [Text.Encoding]::ASCII.GetString($bytes) -match $paths
for ($offset = 0; $offset -lt 2 -and -not $matched; $offset++) {
    $count = $bytes.Length - $offset
    $matched = $utf16.GetString($bytes, $offset, $count - ($count % 2)) -match $paths
}
if ($matched) {
    throw 'The executable contains a local build path. Rebuild with build-windows-release.ps1 before distributing it.'
}
