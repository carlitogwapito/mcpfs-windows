param(
    [Parameter(Mandatory = $true)]
    [string]$Destination,
    [ValidateSet('debug', 'release')]
    [string]$Profile = 'debug'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target/$Profile/mcpfs-win.exe"
$versionLine = Select-String -LiteralPath (Join-Path $root 'Cargo.toml') -Pattern '^version = "([0-9]+\.[0-9]+\.[0-9]+)"$' | Select-Object -First 1
if (-not $versionLine) { throw 'Could not resolve the package version.' }
$version = $versionLine.Matches[0].Groups[1].Value
& (Join-Path $PSScriptRoot 'assert-public-executable.ps1') -Path $exe
$reader = [IO.BinaryReader]::new([IO.File]::OpenRead($exe))
try {
    if ($reader.ReadUInt16() -ne 0x5a4d) { throw 'Expected a Windows PE executable.' }
    $reader.BaseStream.Position = 0x3c
    $reader.BaseStream.Position = $reader.ReadUInt32()
    if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
        throw 'Expected a Windows x64 executable.'
    }
} finally { $reader.Dispose() }
if ((& $exe --version) -cne "mcpfs-win $version" -or $LASTEXITCODE -ne 0) {
    throw 'Build and verify the matching Windows executable before packaging.'
}

$target = [IO.Path]::GetFullPath($Destination)
$parent = Get-Item -LiteralPath (Split-Path -Parent $target)
if (-not $parent.PSIsContainer -or ($parent.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'The output parent must be an ordinary directory.'
}
if (Test-Path -LiteralPath $target) { throw 'Choose a new packaging directory.' }

New-Item -ItemType Directory -Path $target | Out-Null
$basename = "mcpfs-win-$version-windows-x64"
$folder = Join-Path $target $basename
New-Item -ItemType Directory -Path $folder | Out-Null
Copy-Item -LiteralPath $exe -Destination (Join-Path $folder 'mcpfs-win.exe')
foreach ($name in @('QUICKSTART.md', 'LICENSE', 'NOTICE')) {
    Copy-Item -LiteralPath (Join-Path $root $name) -Destination (Join-Path $folder $name)
}

$archive = Join-Path $target "$basename.zip"
Compress-Archive -LiteralPath $folder -DestinationPath $archive -CompressionLevel Optimal
$sha256 = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
$checksum = Join-Path $target "$basename.zip.sha256"
[IO.File]::WriteAllText($checksum, "$sha256 *$basename.zip" + [Environment]::NewLine, [Text.UTF8Encoding]::new($false))
[pscustomobject]@{
    version = $version
    archive = $archive
    sha256 = $sha256
    checksum = $checksum
} | ConvertTo-Json -Compress
