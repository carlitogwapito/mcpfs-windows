param([switch]$Offline)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
$priorFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $HOME '.rustup' }
    # Put specific paths after the home directory so they take precedence.
    $prefixes = [ordered]@{
        '/build/home' = $HOME
        '/build/cargo' = $cargoHome
        '/build/rustup' = $rustupHome
        '/build/mcpfs' = $root
    }
    $flags = foreach ($public in $prefixes.Keys) {
        $path = [IO.Path]::GetFullPath($prefixes[$public], $root)
        "--remap-path-prefix=$($path.Replace('/', '\'))=$public"
        "--remap-path-prefix=$($path.Replace('\', '/'))=$public"
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $arguments = @('build', '--release', '--locked', '--jobs', '1', '--target-dir', (Join-Path $root 'target'))
    if ($Offline) { $arguments += '--offline' }
    & cargo @arguments
    if ($LASTEXITCODE -ne 0) { throw 'The Windows release build failed.' }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $priorFlags
    Pop-Location
}
