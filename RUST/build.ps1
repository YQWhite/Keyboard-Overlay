param([switch]$Offline, [switch]$SkipChecks)
$ErrorActionPreference = 'Stop'
$projectRoot = $PSScriptRoot
Push-Location -LiteralPath $projectRoot
$bridgeProcess = $null
try {
    $localCargo = Join-Path $projectRoot '.tools/cargo/bin/cargo.exe'
    if (!(Test-Path -LiteralPath $localCargo)) {
        if (Get-Command cargo -ErrorAction SilentlyContinue) {
            $cargoExe = (Get-Command cargo).Source
        } else {
            & python (Join-Path $projectRoot 'tools/setup_rust.py')
            if ($LASTEXITCODE -ne 0) { throw 'Rust installation failed.' }
        }
    }
    if (Test-Path -LiteralPath $localCargo) {
        $env:RUSTUP_HOME = Join-Path $projectRoot '.tools/rustup'
        $env:CARGO_HOME = Join-Path $projectRoot '.tools/cargo'
        $cargoExe = $localCargo
    }
    $env:CARGO_NET_OFFLINE = if ($Offline) { 'true' } else { 'false' }
    $env:HTTP_PROXY = ''
    $env:HTTPS_PROXY = ''
    $env:ALL_PROXY = ''
    $configPath = Join-Path $projectRoot '.tools/cargo/config.toml'
    if (!$Offline -and (Test-Path -LiteralPath $configPath) -and ((Get-Content -LiteralPath $configPath -Raw) -match '17890')) {
        $client = New-Object System.Net.Sockets.TcpClient
        $connected = $false
        try { $client.Connect('127.0.0.1', 17890); $connected = $true } catch { } finally { $client.Dispose() }
        if (!$connected) {
            $bridgeScript = Join-Path $projectRoot 'tools/cargo_bridge.py'
            $bridgeProcess = Start-Process -FilePath (Get-Command python).Source -ArgumentList @('"' + $bridgeScript + '"') -PassThru -WindowStyle Hidden
            Start-Sleep -Milliseconds 300
        }
    }
    if (!$SkipChecks) {
        & $cargoExe test --locked
        if ($LASTEXITCODE -ne 0) { throw 'Tests failed.' }
    }
    & $cargoExe build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
    $metadata = & $cargoExe metadata --locked --offline --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cargo target directory lookup failed.' }
    $targetDirectory = ($metadata | ConvertFrom-Json).target_directory
    $dist = Join-Path $projectRoot 'dist'
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    Copy-Item -LiteralPath (Join-Path $targetDirectory 'release/keyloom.exe') -Destination (Join-Path $dist 'Keyloom.exe') -Force
    foreach ($file in @('README.md', 'LICENSE', 'THIRD-PARTY-NOTICES.md')) {
        Copy-Item -LiteralPath (Join-Path $projectRoot $file) -Destination $dist -Force
    }
    Copy-Item -LiteralPath (Join-Path $projectRoot 'assets/keyloom.ico') -Destination $dist -Force
    & python (Join-Path $projectRoot 'tools/collect_licenses.py')
    if ($LASTEXITCODE -ne 0) { throw 'Dependency license collection failed.' }
    Get-FileHash -LiteralPath (Join-Path $dist 'Keyloom.exe') -Algorithm SHA256 | Format-List
    Write-Host "Ready: $dist/Keyloom.exe" -ForegroundColor Green
} finally {
    if ($null -ne $bridgeProcess -and !$bridgeProcess.HasExited) { Stop-Process -Id $bridgeProcess.Id }
    Pop-Location
}
