# ZIP archive and MSI installer from the release binaries (P3-14, P3-18).
# Usage: packaging/windows/package.ps1 -Version v0.1.0-alpha.1 -Arch x86_64 -Out dist
# Downloads WiX 3.14.1 and checks its hash: not every runner has it, and this
# way the version is always the same.
param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidateSet("x86_64", "aarch64")][string]$Arch,
    [string]$Out = "."
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$root = (Resolve-Path "$PSScriptRoot/../..").Path
$bin = "$root\target\release"
$name = "openprax-$Version-windows-$Arch"
$work = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null

# A fresh Windows has no VCRUNTIME140.dll. .cargo/config.toml links it in;
# a RUSTFLAGS variable would switch that off without an error.
foreach ($exe in "openprax.exe", "openprax-cli.exe") {
    $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$bin\$exe"))
    if ($text -match "VCRUNTIME140") { throw "$exe needs VCRUNTIME140.dll" }
}

# Archive, for use without installing.
New-Item -ItemType Directory "$work\$name" | Out-Null
Copy-Item "$bin\openprax.exe", "$bin\openprax-cli.exe" "$work\$name"
Copy-Item "$root\LICENSE", "$root\README.md", "$root\CHANGELOG.md", "$root\docs\schnellstart.md", "$root\docs\bekannte-probleme.md" "$work\$name"
Compress-Archive -Path "$work\$name" -DestinationPath "$Out\$name.zip"

# Installer.
$zip = "$work\wix.zip"
Invoke-WebRequest "https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip" -OutFile $zip
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne "6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31") {
    throw "WiX download has another hash than expected"
}
Expand-Archive $zip "$work\wix"
# Windows Installer takes numbers only. The version comes from Cargo.toml, so
# a build from a branch works too; $Version is for the file name.
$cargo = ((cargo metadata --no-deps --format-version 1 --manifest-path "$root\Cargo.toml" | ConvertFrom-Json).packages |
    Where-Object name -eq "openprax-ui").version
$number = $cargo -replace "[-+].*$", ""
$platform = @{ x86_64 = "x64"; aarch64 = "arm64" }[$Arch]
& "$work\wix\candle.exe" -nologo -arch $platform -ext WixUIExtension `
    "-dVersion=$number" "-dDisplayVersion=$cargo" "-dRoot=$root" "-dBin=$bin" `
    -out "$work\openprax.wixobj" "$PSScriptRoot\openprax.wxs"
if ($LASTEXITCODE -ne 0) { throw "candle: $LASTEXITCODE" }
# -spdb: no debug file next to the installer.
& "$work\wix\light.exe" -nologo -spdb -ext WixUIExtension -cultures:de-DE `
    -out "$Out\$name.msi" "$work\openprax.wixobj"
if ($LASTEXITCODE -ne 0) { throw "light: $LASTEXITCODE" }

Remove-Item -Recurse -Force $work
Get-ChildItem $Out
