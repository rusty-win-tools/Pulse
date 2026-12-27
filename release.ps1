$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {
    $env:Path = "$HOME\.cargo\bin;$env:Path"
}
$crt = Get-ChildItem '.\target\crt\Contents\VC\Tools\MSVC\*' -Directory -ErrorAction SilentlyContinue |
    Sort-Object Name -Descending | Select-Object -First 1
if ($crt) {
    $env:LIB = "$crt\lib\x64;$crt\lib\onecore\x64;$env:LIB"
    $env:INCLUDE = "$crt\include;$env:INCLUDE"
}
cargo fmt --check
if ($LASTEXITCODE) { throw 'Formatting failed' }
cargo test --locked --release
if ($LASTEXITCODE) { throw 'Tests failed' }
cargo clippy --locked --release --all-targets -- -D warnings
if ($LASTEXITCODE) { throw 'Lint failed' }
cargo rustc --locked --release -- -C target-feature=+crt-static -C link-arg=/NODEFAULTLIB:MSVCRT
if ($LASTEXITCODE) { throw 'Release build failed' }
$dist = (New-Item -ItemType Directory -Force dist).FullName
$binary = Join-Path $PSScriptRoot 'target\release\pulse.exe'
$exe = Join-Path $dist 'Pulse.exe'
$archive = Join-Path $dist 'Pulse-windows-x64.zip'
$pending = Join-Path $dist ([System.IO.Path]::GetRandomFileName())
$entries = @{'Pulse.exe' = $binary; 'README.md' = "$PSScriptRoot\README.md"}
Add-Type -AssemblyName System.IO.Compression.FileSystem
try {
    $zip = [System.IO.Compression.ZipFile]::Open($pending, 'Create')
    try {
        foreach ($entry in $entries.GetEnumerator()) {
            [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $entry.Value, $entry.Key) | Out-Null
        }
    } finally { $zip.Dispose() }
    $zip = [System.IO.Compression.ZipFile]::OpenRead($pending)
    try {
        foreach ($entry in $entries.GetEnumerator()) {
            $stream = $zip.GetEntry($entry.Key).Open()
            try {
                if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $entry.Value).Hash) {
                    throw "Archive mismatch: $($entry.Key)"
                }
            } finally { $stream.Dispose() }
        }
    } finally { $zip.Dispose() }
    Move-Item -LiteralPath $pending -Destination $archive -Force
} finally {
    if (Test-Path -LiteralPath $pending) { Remove-Item -LiteralPath $pending }
}
try {
    [System.IO.File]::Copy($binary, $exe, $true)
} catch [System.IO.IOException] {
    if (($_.Exception.HResult -band 0xffff) -notin 32,33) { throw }
    Write-Warning "$exe is in use. Close Pulse and extract the updated ZIP before relaunching."
}
Get-FileHash $archive | Select-Object -ExpandProperty Hash
