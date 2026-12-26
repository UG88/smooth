# Build the self-installing x64 edition, including its matching source and licenses.
# Run from PowerShell 7 after installing Rust MSVC and the Windows SDK.
$ErrorActionPreference = 'Stop'
Push-Location -LiteralPath $PSScriptRoot
$previousFlags = $env:CARGO_ENCODED_RUSTFLAGS
$previousSource = $env:SMOOTH_SETUP_SOURCE
try {
    $out = Join-Path $PSScriptRoot 'out'
    [void][IO.Directory]::CreateDirectory($out)
    $metadata = cargo +stable-x86_64-pc-windows-msvc metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Cannot read locked dependency information' }
    $env:SMOOTH_SETUP_SOURCE = Join-Path $out 'Smooth-UG88-source.zip'
    $stream = [IO.File]::Create($env:SMOOTH_SETUP_SOURCE)
    try {
        $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
        function Add-SmoothSourceFile([string]$source, [string]$entry) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $source, $entry.Replace('\','/'))
        }
        foreach ($file in 'Cargo.lock','Cargo.toml','LICENSE','README.md','CHANGELOG.md','package.ps1','rustfmt.toml') {
            Add-SmoothSourceFile (Join-Path $PSScriptRoot $file) $file
        }
        foreach ($item in (Get-ChildItem -LiteralPath crates -Recurse -File | Sort-Object FullName)) {
            $entry = [IO.Path]::GetRelativePath($PSScriptRoot, $item.FullName)
            if ($entry -match '^crates\\[^\\]+\\(Cargo\.toml|LICENSE-[\w-]+|build\.rs|src\\(.+\.rs|pl\.txt)|(examples|tests)\\.+\.rs|res\\smooth\.(ico|manifest))$') {
                Add-SmoothSourceFile $item.FullName $entry
            }
        }
        foreach ($pkg in ($metadata.packages | Where-Object source)) {
            $base = Split-Path -Parent $pkg.manifest_path
            $label = "licenses/$($pkg.name)-$($pkg.version)"
            if ($pkg.name -eq 'qrcodegen') {
                $notice = [IO.File]::ReadAllText((Join-Path $base 'src/lib.rs')).Split('*/')[0] + '*/'
                if (!$notice.Contains('Copyright (c) Project Nayuki')) { throw 'Missing QR license' }
                $writer = [IO.StreamWriter]::new($zip.CreateEntry("$label/LICENSE").Open())
                try { $writer.WriteLine($notice) } finally { $writer.Dispose() }
            } else {
                $licenses = Get-ChildItem -LiteralPath $base -File | Where-Object { $_.Name -match '^(LICENSE|UNLICENSE|NOTICE)' }
                if (!$licenses) { throw "Missing licenses for $label" }
                foreach ($license in $licenses) {
                    Add-SmoothSourceFile $license.FullName "$label/$($license.Name)"
                }
            }
        }
    } finally {
        if ($zip) { $zip.Dispose() }
        $stream.Dispose()
    }
    $env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=/user" + [char]31 + "--remap-path-prefix=$PSScriptRoot=/smooth"
    cargo +stable-x86_64-pc-windows-msvc build --frozen --release -p smooth-shell
    if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
    $setup = Join-Path $out 'Smooth Setup.exe'
    Copy-Item -LiteralPath (Join-Path $metadata.target_directory 'release\smooth.exe') -Destination $setup
    Get-FileHash -LiteralPath $setup -Algorithm SHA256 | Format-List
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousFlags
    $env:SMOOTH_SETUP_SOURCE = $previousSource
    Pop-Location
}
