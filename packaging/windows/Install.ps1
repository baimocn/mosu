param([string]$Destination = (Join-Path $env:LOCALAPPDATA 'Programs\Mosu'))
$ErrorActionPreference = 'Stop'
$versionLine = Get-Content (Join-Path $PSScriptRoot 'BUILD-INFO.txt') | Where-Object { $_.StartsWith('version=') }
$version = $versionLine.Substring(8)
$versionDirectory = Join-Path $Destination $version
New-Item -ItemType Directory -Force -Path $versionDirectory | Out-Null
Copy-Item -Path (Join-Path $PSScriptRoot '*') -Destination $versionDirectory -Recurse -Force
$menuDirectory = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
New-Item -ItemType Directory -Force -Path $menuDirectory | Out-Null
$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut((Join-Path $menuDirectory 'Mosu.lnk'))
$shortcut.TargetPath = Join-Path $versionDirectory 'mosu-gui.exe'
$shortcut.WorkingDirectory = $versionDirectory
$shortcut.IconLocation = Join-Path $versionDirectory 'mosu.ico'
$shortcut.Description = 'Mosu local chat workbench'
$shortcut.Save()
Write-Output "Installed Mosu $version to $versionDirectory"
