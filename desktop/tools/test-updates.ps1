<#
.SYNOPSIS
  TEST ONLY: build two debug installers (version A and a higher version B) that update from a
  loopback server with a throwaway key, plus the manifests the update scenario serves. Never
  for a release; never uses the release key.

.DESCRIPTION
  What it builds is the packaged window as the packaging script builds it, with three
  differences, all from crates/nv-shell/tauri.update-test.json and a generated overlay:
  - the updater endpoint is http://127.0.0.1:<Port>/latest.json, with the plugin's
    insecure-transport switch on (only here: a release build of the window refuses any
    configuration with a `dangerous*` switch, and package-windows.ps1 refuses to build one);
  - the updater public key is a throwaway key generated under -Out (its private half signs
    B's installer through TAURI_SIGNING_PRIVATE_KEY, given as its path);
  - the bundled nostavio-host.exe is a stand-in that exits at once (crates/nv-shell/binaries-test/,
    git-ignored): even a window started without --demo could start no real host.
  Debug bundles (`tauri build --debug`) keep WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS and
  WEBVIEW2_USER_DATA_FOLDER, so a script can drive the page through the DevTools protocol.
  The version is set in the generated overlay; Cargo.toml is not touched.

  Out folder after a run:
    keys\test.key(.pub), keys\other.key(.pub)   throwaway key pairs (delete with the folder)
    A\  B\                                      each version's installer and .sig
    serve\                                      what the loopback server serves:
      B-setup.exe, B-altered.exe                B's installer, and a copy with bytes appended
      manifest-good.json                        offers B, signed with the test key
      manifest-badsig.json                      offers B, signature from the OTHER key
      manifest-altered.json                     offers B-altered.exe with B's signature
      manifest-lower.json                       offers a version below A
  Builds go to desktop\target-update-test (its own target folder; NSIS tools copied from
  target\.tauri when there).

.PARAMETER Out
  A fresh folder for keys, installers and manifests (a scratch folder; never inside a real
  install or data folder).

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\test-updates.ps1 -Out $env:TEMP\nv-update-test-work -VersionB 0.2.0
#>
param(
    [Parameter(Mandatory = $true)][string]$Out,
    [string]$VersionB = "0.2.0",
    [string]$VersionLower = "0.0.9",
    [int]$Port = 47613,
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$desktop = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ui = Join-Path $desktop "ui"
$shell = Join-Path $desktop "crates\nv-shell"
$packaging = Join-Path $shell "tauri.packaging.json"
$testOverlay = Join-Path $shell "tauri.update-test.json"
$targetDir = Join-Path $desktop "target-update-test"

function Write-Step([string]$text) { Write-Host ""; Write-Host "==> $text" -ForegroundColor Cyan }

function Invoke-Native([string]$dir, [string]$exe, [string[]]$arguments) {
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    Push-Location $dir
    try { & $exe @arguments; $code = $LASTEXITCODE } finally { Pop-Location; $ErrorActionPreference = $previous }
    if ($code -ne 0) { throw "FAILED (exit code $code): $exe $($arguments -join ' ')" }
}

function Write-Utf8([string]$path, [string]$text) {
    [System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false)))
}

$saved = @{}
function Set-EnvFor([string]$name, $value) {
    if (-not $saved.ContainsKey($name)) { $saved[$name] = [Environment]::GetEnvironmentVariable($name, "Process") }
    [Environment]::SetEnvironmentVariable($name, $value, "Process")
}

try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:Path = "$(Join-Path $HOME '.cargo\bin');$env:Path" }
    $Out = [System.IO.Path]::GetFullPath($Out)
    $real = [System.IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA "Nostavio"))
    if ($Out.StartsWith($real, [StringComparison]::OrdinalIgnoreCase)) { throw "-Out may not be inside $real" }
    New-Item -ItemType Directory -Force -Path $Out, (Join-Path $Out "keys"), (Join-Path $Out "A"), (Join-Path $Out "B"), (Join-Path $Out "serve") | Out-Null

    $meta = (& cargo metadata --format-version 1 --no-deps --locked --manifest-path (Join-Path $desktop "Cargo.toml")) | ConvertFrom-Json
    $versionA = @($meta.packages | Where-Object { $_.name -eq "nv-shell" })[0].version
    Write-Host "A = $versionA (Cargo.toml), B = $VersionB, lower = $VersionLower, endpoint http://127.0.0.1:$Port/latest.json"
    $conf = Get-Content -Raw (Join-Path $shell "tauri.conf.json") | ConvertFrom-Json
    $product = $conf.productName

    # The release key must never be used here.
    foreach ($n in @("TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PATH", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "TAURI_CONFIG")) { Set-EnvFor $n $null }

    Write-Step "throwaway keys"
    # `test` has no password, as the release key (the build's --ci takes an empty one); `other`
    # has one, given to `signer sign` (PowerShell 5.1 cannot pass an empty argument).
    $keys = @{}
    foreach ($k in @("test", "other")) {
        $path = Join-Path $Out "keys\$k.key"
        if (-not (Test-Path $path)) {
            $gen = @("--no-install", "tauri", "signer", "generate", "--ci", "-w", $path)
            if ($k -eq "other") { $gen += @("-p", "nv-other") }
            Invoke-Native $ui "npx" $gen
        }
        $keys[$k] = @{ path = $path; pub = (Get-Content -Raw "$path.pub").Trim() }
    }
    if ($keys.test.pub -eq $keys.other.pub) { throw "the two throwaway keys are the same" }

    if (-not $SkipBuild) {
        Write-Step "stand-in host (exits at once)"
        $triple = (((& rustc -vV) | Where-Object { $_ -like "host: *" }) -replace "^host: ", "").Trim()
        $stubDir = Join-Path $shell "binaries-test"
        New-Item -ItemType Directory -Force -Path $stubDir | Out-Null
        $stubSrc = Join-Path $Out "stub-host.rs"
        Write-Utf8 $stubSrc "// Test stand-in for nostavio-host: does nothing.`nfn main() {}`n"
        Invoke-Native $Out "rustc" @("-O", "--edition", "2021", "-o", (Join-Path $stubDir "nostavio-host-$triple.exe"), $stubSrc)

        Write-Step "UI: npm run build"
        Invoke-Native $ui "npm" @("run", "build")

        $tools = Join-Path $desktop "target\.tauri"
        if ((Test-Path $tools) -and -not (Test-Path (Join-Path $targetDir ".tauri"))) {
            New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
            Copy-Item -Recurse -Path $tools -Destination (Join-Path $targetDir ".tauri")
        }

        Set-EnvFor "CARGO_TARGET_DIR" $targetDir
        Set-EnvFor "TAURI_SIGNING_PRIVATE_KEY" $keys.test.path
        Set-EnvFor "TAURI_APP_PATH" $shell
        foreach ($v in @(@{ name = "A"; version = $versionA }, @{ name = "B"; version = $VersionB })) {
            Write-Step "debug installer $($v.name) = $($v.version)"
            $gen = Join-Path $Out "overlay-$($v.name).json"
            $overlay = [ordered]@{ version = $v.version; plugins = [ordered]@{ updater = [ordered]@{ pubkey = $keys.test.pub } } }
            Write-Utf8 $gen ($overlay | ConvertTo-Json -Depth 5)
            $bundle = Join-Path $targetDir "debug\bundle\nsis"
            if (Test-Path $bundle) { Get-ChildItem $bundle -File | Remove-Item -Force }
            Invoke-Native $ui "npx" @("--no-install", "tauri", "build", "--debug", "--ci", "--bundles", "nsis", "--config", $packaging, "--config", $testOverlay, "--config", $gen)
            $name = "$($product)_$($v.version)_x64-setup.exe"
            foreach ($f in @($name, "$name.sig")) {
                if (-not (Test-Path (Join-Path $bundle $f))) { throw "missing after the build: $f" }
                Copy-Item -Force (Join-Path $bundle $f) (Join-Path $Out "$($v.name)\$f")
            }
        }
    }

    Write-Step "manifests"
    $aName = "$($product)_$($versionA)_x64-setup.exe"
    $bName = "$($product)_$($VersionB)_x64-setup.exe"
    $serve = Join-Path $Out "serve"
    Copy-Item -Force (Join-Path $Out "B\$bName") (Join-Path $serve "B-setup.exe")
    $bytes = [System.IO.File]::ReadAllBytes((Join-Path $serve "B-setup.exe"))
    [System.IO.File]::WriteAllBytes((Join-Path $serve "B-altered.exe"), $bytes + [byte[]](0x4E, 0x56, 0x0A))
    $sigB = (Get-Content -Raw (Join-Path $Out "B\$bName.sig")).Trim()
    $sigA = (Get-Content -Raw (Join-Path $Out "A\$aName.sig")).Trim()
    # B signed with the other key.
    $otherCopy = Join-Path $Out "keys\B-for-other-key.exe"
    Copy-Item -Force (Join-Path $serve "B-setup.exe") $otherCopy
    Set-EnvFor "TAURI_SIGNING_PRIVATE_KEY" $null
    Invoke-Native $ui "npx" @("--no-install", "tauri", "signer", "sign", "--private-key-path", $keys.other.path, "--password", "nv-other", "--app-version", $VersionB, $otherCopy)
    $sigOther = (Get-Content -Raw "$otherCopy.sig").Trim()

    $notes = "Applications pick up where they stopped after the PC restarts.`nFixes a sign-in step on some company sites.`n`nAll the changes: https://nostavio.example/releases/$VersionB."
    $base = "http://127.0.0.1:$Port"
    $date = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    $manifests = @{
        "manifest-good.json"    = @{ version = $VersionB; sig = $sigB; file = "B-setup.exe" }
        "manifest-badsig.json"  = @{ version = $VersionB; sig = $sigOther; file = "B-setup.exe" }
        "manifest-altered.json" = @{ version = $VersionB; sig = $sigB; file = "B-altered.exe" }
        "manifest-lower.json"   = @{ version = $VersionLower; sig = $sigA; file = "B-setup.exe" }
    }
    foreach ($m in $manifests.Keys) {
        $d = $manifests[$m]
        $doc = [ordered]@{
            version   = $d.version
            notes     = $notes
            pub_date  = $date
            platforms = [ordered]@{ "windows-x86_64" = [ordered]@{ signature = $d.sig; url = "$base/$($d.file)" } }
        }
        Write-Utf8 (Join-Path $serve $m) ($doc | ConvertTo-Json -Depth 5)
    }
    Write-Host ""
    Write-Host "A: $(Join-Path $Out "A\$aName")" -ForegroundColor Green
    Write-Host "B: $(Join-Path $Out "B\$bName")" -ForegroundColor Green
    Write-Host "Serve $serve on 127.0.0.1:$Port (latest.json = one of the manifest-*.json)." -ForegroundColor Green
} catch {
    Write-Host ""
    Write-Host "UPDATE TEST BUILD FAILED: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
} finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k], "Process") }
}
