$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$release = Invoke-RestMethod 'https://api.github.com/repos/Sefdi/Rustycord/releases/latest' -Headers @{ 'User-Agent' = 'rustycord-install' }
$asset = $release.assets | Where-Object { $_.name -eq 'rustycord-setup.exe' } | Select-Object -First 1
if (-not $asset) {
    throw 'The latest Rustycord release has no rustycord-setup.exe.'
}

$setup = Join-Path $env:TEMP 'rustycord-setup.exe'
Write-Host "Downloading Rustycord $($release.tag_name)..."
Invoke-WebRequest $asset.browser_download_url -OutFile $setup -UseBasicParsing

if ($asset.digest) {
    $expected = $asset.digest -replace '^sha256:', ''
    $actual = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
    if ($actual -ne $expected) {
        Remove-Item $setup -Force
        throw 'The download does not match the checksum of the release.'
    }
}

Write-Host 'Starting the installer...'
Start-Process $setup
