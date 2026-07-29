param(
    [ValidateSet("Debug", "Release")]
    [string]$Configuration = "Debug",
    [string]$NuGetPath,
    [switch]$Restore
)

$ErrorActionPreference = "Stop"
$driverRoot = $PSScriptRoot
$packages = Join-Path $driverRoot "packages"
$wdkProps = Join-Path $packages "Microsoft.Windows.WDK.x64.10.0.28000.1839\build\native\Microsoft.Windows.WDK.x64.props"

if ($Restore) {
    if (-not $NuGetPath -or -not (Test-Path -LiteralPath $NuGetPath -PathType Leaf)) {
        throw "-Restore requires -NuGetPath pointing to a trusted nuget.exe. The script never downloads tools automatically."
    }
    & $NuGetPath restore (Join-Path $driverRoot "packages.config") -PackagesDirectory $packages -NonInteractive
    if ($LASTEXITCODE -ne 0) {
        throw "NuGet restore failed with exit code $LASTEXITCODE"
    }
}

if (-not (Test-Path -LiteralPath $wdkProps -PathType Leaf)) {
    throw "Official WDK NuGet packages are not restored. During foreground gaming, leave them deferred; later run build.ps1 -Restore -NuGetPath PATH."
}

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path -LiteralPath $vswhere -PathType Leaf)) {
    throw "vswhere.exe was not found"
}
$installation = & $vswhere -latest -products * -requires Microsoft.Component.MSBuild Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $installation) {
    throw "A Visual Studio installation with MSBuild was not found"
}
$msbuild = Join-Path $installation "MSBuild\Current\Bin\MSBuild.exe"
if (-not (Test-Path -LiteralPath $msbuild -PathType Leaf)) {
    throw "MSBuild.exe was not found at $msbuild"
}

& $msbuild (Join-Path $driverRoot "maperlur-workplace.vcxproj") /m:1 /p:Configuration=$Configuration /p:Platform=x64 /v:minimal
if ($LASTEXITCODE -ne 0) {
    throw "Driver build failed with exit code $LASTEXITCODE"
}
