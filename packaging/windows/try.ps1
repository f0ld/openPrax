# Installs the MSI, starts the command line tool and uninstalls again (P3-14).
# For the Release workflow; needs administrator rights.
param([Parameter(Mandatory)][string]$Msi)
$ErrorActionPreference = "Stop"

$dir = "$env:ProgramW6432\openPrax"
$menu = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\openPrax.lnk"
$log = Join-Path ([IO.Path]::GetTempPath()) "openprax-msi.log"

function Invoke-Msi([string[]]$Arguments) {
    $p = Start-Process msiexec.exe -ArgumentList ($Arguments + @("/qn", "/norestart", "/l*v", "`"$log`"")) -Wait -PassThru
    if ($p.ExitCode -ne 0) {
        Get-Content $log -Tail 60
        throw "msiexec ${Arguments}: $($p.ExitCode)"
    }
}

Invoke-Msi @("/i", "`"$Msi`"")
& "$dir\openprax-cli.exe" --version
if ($LASTEXITCODE -ne 0) { throw "openprax-cli does not start: $LASTEXITCODE" }
if (-not (Test-Path "$dir\openprax.exe")) { throw "openprax.exe is missing" }
if (-not (Test-Path $menu)) { throw "Start menu entry is missing" }
(Get-Item "$dir\openprax.exe").VersionInfo | Format-List ProductName, FileDescription, ProductVersion, FileVersion

Invoke-Msi @("/x", "`"$Msi`"")
if (Test-Path "$dir\openprax.exe") { throw "openprax.exe is still there after uninstalling" }
if (Test-Path $menu) { throw "Start menu entry is still there after uninstalling" }
Write-Output "Installing and uninstalling work."
