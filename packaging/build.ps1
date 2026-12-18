# Genera target\EduTerminal-<versión>.msi. Necesita WiX 5: dotnet tool install -g wix --version 5.0.2
#                                                     wix extension add -g WixToolset.UI.wixext/5.0.2
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
  $version = (Select-String -Path ..\Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
  cargo build --release
  if ($LASTEXITCODE) { exit $LASTEXITCODE }
  wix build eduterminal.wxs -arch x64 -culture es-ES -ext WixToolset.UI.wixext -d Version=$version -o "..\target\EduTerminal-$version.msi"
  exit $LASTEXITCODE
} finally { Pop-Location }
