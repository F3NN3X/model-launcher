# Writes the manifests that winget-pkgs asks for, for an installer that is
# published as a release:
#   installer\winget.ps1 -Version 0.5.0 -Installer path\to\setup.exe
# Then look them over and hand them in with `wingetcreate submit target\winget`.
param(
    [Parameter(Mandatory)] [string] $Version,
    [Parameter(Mandatory)] [string] $Installer,
    [string] $Out = "$PSScriptRoot\..\target\winget"
)
$ErrorActionPreference = 'Stop'

$id = 'F3NN3X.ModelLauncher'
$schema = '1.10.0'
$site = 'https://github.com/F3NN3X/model-launcher'
$sha256 = (Get-FileHash $Installer -Algorithm SHA256).Hash
# As in setup.iss, where Inno Setup adds the ending.
$product = '{6E0B6C6B-3C1F-4D0B-9B8B-6A5E1C6F7D21}_is1'

if (Test-Path $Out) { Remove-Item "$Out\$id*.yaml" }
New-Item -ItemType Directory -Force $Out | Out-Null

function Write-Manifest([string] $Kind, [string] $Suffix, [string] $Body) {
    $text = @"
# yaml-language-server: `$schema=https://aka.ms/winget-manifest.$Kind.$schema.schema.json

PackageIdentifier: $id
PackageVersion: $Version
$Body
ManifestType: $Kind
ManifestVersion: $schema

"@
    # winget-pkgs wants UTF-8 without a mark, on every PowerShell.
    [IO.File]::WriteAllText("$((Resolve-Path $Out).Path)\$id$Suffix.yaml", $text)
}

Write-Manifest 'version' '' 'DefaultLocale: en-US'

Write-Manifest 'installer' '.installer' @"
InstallerType: inno
Scope: user
InstallModes:
- interactive
- silent
- silentWithProgress
UpgradeBehavior: install
MinimumOSVersion: 10.0.17763.0
ProductCode: '$product'
Installers:
- Architecture: x64
  InstallerUrl: $site/releases/download/v$Version/model-launcher-$Version-setup.exe
  InstallerSha256: $sha256
"@

Write-Manifest 'defaultLocale' '.locale.en-US' @"
PackageLocale: en-US
Publisher: F3NN3X
PublisherUrl: https://github.com/F3NN3X
PublisherSupportUrl: $site/issues
PackageName: Model Launcher
PackageUrl: $site
License: MIT
LicenseUrl: $site/blob/main/LICENSE
ShortDescription: Runs local language models and keeps your coding tools pointed at them.
Description: |-
  Installs and updates the servers Basalt, ninfer, NInfer-all, llama.cpp,
  strata-relic and Strata, gets models from Hugging Face, and serves them under names you
  choose to any app that speaks the OpenAI or Anthropic API.
Tags:
- ai
- gguf
- llama-cpp
- llm
- local-ai
ReleaseNotesUrl: $site/releases/tag/v$Version
"@
