param(
    [switch]$Package,
    [string]$OutputDirectory,
    [string]$TargetDirectory
)
$ErrorActionPreference = 'Stop'

function Get-Sha256([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    $sha256 = [Security.Cryptography.SHA256]::Create()
    try {
        ([BitConverter]::ToString($sha256.ComputeHash($stream))).Replace('-', '').ToLowerInvariant()
    } finally {
        $sha256.Dispose()
        $stream.Dispose()
    }
}
$repo = Split-Path $PSScriptRoot -Parent
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (-not (Test-Path -LiteralPath $csc)) { throw "Missing .NET Framework compiler at $csc" }

$out = Join-Path $repo 'target\launcher'
New-Item -ItemType Directory -Force $out | Out-Null
$launcher = Join-Path $out 'VIctory-RD.exe'
& $csc -nologo -target:winexe -platform:x64 -optimize+ "-out:$launcher" -r:System.dll -r:System.Drawing.dll -r:System.Windows.Forms.dll (Join-Path $repo 'launcher\Launcher.cs')
if ($LASTEXITCODE -ne 0) { throw 'Launcher compilation failed' }
"Built $launcher"
if (-not $Package) { return }

if (-not $TargetDirectory) { $TargetDirectory = Join-Path $repo 'target\dist' }
if (-not $OutputDirectory) { $OutputDirectory = Join-Path $repo 'target\packages' }
$TargetDirectory = [IO.Path]::GetFullPath($TargetDirectory)
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)

Push-Location $repo
$oldDebug = $env:CARGO_PROFILE_DIST_DEBUG
$oldEncodedFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    $sha = & git rev-parse --verify HEAD
    if ($LASTEXITCODE -ne 0) { throw 'Could not resolve the source revision' }
    $dirty = & git status --porcelain --untracked-files=no
    if ($LASTEXITCODE -ne 0 -or $dirty) { throw 'Commit the source changes before packaging' }
    # Cargo splits RUSTFLAGS on spaces. Use its encoded form when remapping paths.
    $env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$repo=.", "--remap-path-prefix=$($env:USERPROFILE)=~", '-C', 'target-cpu=x86-64-v3') -join [char]31
    $env:CARGO_PROFILE_DIST_DEBUG = '0'
    & cargo build --profile dist --locked -p victory --target-dir $TargetDirectory
    if ($LASTEXITCODE -ne 0) { throw 'Runtime compilation failed' }
    $rust = & rustc --version
    $metadataJson = & cargo metadata --format-version 1 --offline --locked --filter-platform x86_64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Could not read the locked dependency metadata' }
    $metadata = $metadataJson | ConvertFrom-Json
} finally {
    $env:CARGO_PROFILE_DIST_DEBUG = $oldDebug
    $env:CARGO_ENCODED_RUSTFLAGS = $oldEncodedFlags
    Pop-Location
}

$name = 'VIctory-RD-rd009-windows-x64-' + $sha.Substring(0, 8)
$packageDirectory = Join-Path $OutputDirectory $name
$zip = Join-Path $OutputDirectory ($name + '.zip')
if (Test-Path -LiteralPath $packageDirectory) { throw "Package already exists at $packageDirectory" }
if (Test-Path -LiteralPath $zip) { throw "Archive already exists at $zip" }
$runtime = Join-Path $TargetDirectory 'dist\victory.exe'
New-Item -ItemType Directory -Force $packageDirectory | Out-Null
Copy-Item -LiteralPath $launcher, $runtime, (Join-Path $repo 'LICENSE'), (Join-Path $repo 'CREDITS.md'), (Join-Path $repo 'launcher\README.txt') -Destination $packageDirectory
Copy-Item -LiteralPath (Join-Path $repo 'CHANGELOG.md') -Destination $packageDirectory
Copy-Item -LiteralPath (Join-Path $repo 'docs\rd\009\launcher-release.md') -Destination (Join-Path $packageDirectory 'RELEASE-NOTES.md')
Copy-Item -LiteralPath (Join-Path $repo 'scripts\qualify-rd008.ps1') -Destination $packageDirectory
Copy-Item -LiteralPath (Join-Path $repo 'docs\rd\008\qualification.md') -Destination (Join-Path $packageDirectory 'QUALIFICATION.md')

$notices = Join-Path $packageDirectory 'THIRD-PARTY-NOTICES.txt'
$writer = [IO.StreamWriter]::new($notices, $false, [Text.UTF8Encoding]::new($false))
try {
    foreach ($dependency in ($metadata.packages | Where-Object { $_.source } | Sort-Object name, version)) {
        $writer.WriteLine(('{0} {1} | {2}' -f $dependency.name, $dependency.version, $dependency.license))
        $parent = Split-Path $dependency.manifest_path -Parent
        $licenseFiles = @(Get-ChildItem -LiteralPath $parent -File |
            Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE)([-._].*)?$' })
        if ($dependency.license_file) {
            $licenseFiles += Get-Item -LiteralPath (Join-Path $parent $dependency.license_file)
        }
        foreach ($license in ($licenseFiles | Sort-Object FullName -Unique)) {
            $writer.WriteLine(('-- {0} --' -f $license.Name))
            $writer.WriteLine([IO.File]::ReadAllText($license.FullName))
        }
        $writer.WriteLine()
    }
} finally {
    $writer.Dispose()
}

$files = Get-ChildItem -LiteralPath $packageDirectory -File | Sort-Object Name | ForEach-Object {
    [ordered]@{ name = $_.Name; bytes = $_.Length; sha256 = Get-Sha256 $_.FullName }
}
[ordered]@{
    source_sha = $sha
    cargo_lock_sha256 = Get-Sha256 (Join-Path $repo 'Cargo.lock')
    rust = $rust
    profile = 'dist'
    cpu = 'x86-64-v3'
    signed = $false
    files = @($files)
} | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $packageDirectory 'build-manifest.json') -Encoding UTF8
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($packageDirectory, $zip, 'Optimal', $false)
$zipHash = Get-Sha256 $zip
"$zipHash  $name.zip" | Set-Content -LiteralPath ($zip + '.sha256') -Encoding ASCII
"Built $zip"
