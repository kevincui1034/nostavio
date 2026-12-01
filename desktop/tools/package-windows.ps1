<#
.SYNOPSIS
  Build the Windows installer: Nostavio_<version>_x64-setup.exe (NSIS, per user, no admin), and,
  when the updater signing key is available, its signature (.sig) and the update manifest
  latest.json beside it.

.DESCRIPTION
  0. checks the release configuration: one version (Cargo.toml's workspace version; Tauri reads
     it, tauri.conf.json has none), and the updater settings in the merged configuration are the
     release ones (the GitHub endpoint only, the release public key, no `dangerous*` switch, no
     downgrades, no extra installer arguments, signed versions required);
  1. builds the UI (ui/dist, which nostavio.exe embeds);
  2. builds nostavio-host.exe in release and stages it as
     crates/nv-shell/binaries/nostavio-host-<target triple>.exe (git-ignored);
  3. runs the pinned Tauri CLI (desktop/ui devDependency) with crates/nv-shell/tauri.packaging.json
     merged over tauri.conf.json: it builds nostavio.exe in release and bundles both programs
     with the template and hooks in crates/nv-shell/nsis/, and signs the installer for the
     updater (bundle > createUpdaterArtifacts) when a key is available;
  4. checks the generated installer script (default folder %LOCALAPPDATA%\Programs\Nostavio,
     no recursive delete) and the versions of both programs and the installer, writes
     latest.json, then prints the installer's path, size and SHA-256, and the signature.

  The updater key: TAURI_SIGNING_PRIVATE_KEY (the key's text or its path; its password, if any,
  in TAURI_SIGNING_PRIVATE_KEY_PASSWORD) when set, else the file
  %USERPROFILE%\.tauri\nostavio-updater.key. With neither, the installer is built WITHOUT update
  artifacts and a loud warning says so (-Release fails instead). The script never prints the key.

  Any failing step stops the script with an error and a non-zero exit code.

  Why an overlay: tauri-build copies every bundle > externalBin at compile time and fails when
  it is missing, so externalBin lives only in tauri.packaging.json; plain `cargo build` and
  `cargo test` of nv-shell never need the host staged or a key.

  The bundler's tools (NSIS 3.13 and nsis_tauri_utils.dll, downloaded from GitHub and checked
  against pinned SHA-1 sums on the first run) are cached in <target dir>/.tauri
  (bundle > useLocalToolsDir).

.PARAMETER Ci
  Run `npm ci` in ui/ first (a fresh checkout).

.PARAMETER Release
  A release build: fail unless the installer is signed for the updater.

.PARAMETER Unsigned
  Build without update artifacts even when a key is available (the key is not looked for).

.PARAMETER Notes
  A text file whose contents become latest.json's `notes` (the release notes the app shows).

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File tools\package-windows.ps1
  powershell -ExecutionPolicy Bypass -File tools\package-windows.ps1 -Release -Notes notes.txt
#>
param(
    [switch]$Ci,
    [switch]$Release,
    [switch]$Unsigned,
    [string]$Notes = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$desktop = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ui = Join-Path $desktop "ui"
$shell = Join-Path $desktop "crates\nv-shell"
$overlay = Join-Path $shell "tauri.packaging.json"

# The release update settings (nv-shell src/updates.rs RELEASE_ENDPOINT, RELEASE_PUBKEY).
$ReleaseRepo = "kevincui1034/nostavio"
$ReleaseEndpoint = "https://github.com/$ReleaseRepo/releases/latest/download/latest.json"
$ReleasePubkey = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDQyNTU5MTFFMzNGMkIzMDQKUldRRXMvSXpIcEZWUW10ZCtabGlISUFOcFdYOGI1Z0pxQW1ZTlBtL0lFRkxaN0twT25HcmJlTTAK"
$DefaultKeyPath = Join-Path $env:USERPROFILE ".tauri\nostavio-updater.key"

function Write-Step([string]$text) {
    Write-Host ""
    Write-Host "==> $text" -ForegroundColor Cyan
}

function Write-Loud([string[]]$lines) {
    Write-Host ""
    Write-Host ("!" * 78) -ForegroundColor Yellow
    foreach ($l in $lines) { Write-Host "!! $l" -ForegroundColor Yellow }
    Write-Host ("!" * 78) -ForegroundColor Yellow
    Write-Host ""
}

# Runs a native command in $dir and throws when it exits non-zero. Native stderr (cargo's
# progress lines) is left alone: only the exit code decides.
function Invoke-Native([string]$dir, [string]$exe, [string[]]$arguments) {
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    Push-Location $dir
    try {
        & $exe @arguments
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
        $ErrorActionPreference = $previous
    }
    if ($code -ne 0) {
        throw "FAILED (exit code $code): $exe $($arguments -join ' ')"
    }
}

# Like Invoke-Native, returning the command's standard output as one string.
function Get-NativeOutput([string]$dir, [string]$exe, [string[]]$arguments) {
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    Push-Location $dir
    try {
        $out = & $exe @arguments
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
        $ErrorActionPreference = $previous
    }
    if ($code -ne 0) {
        throw "FAILED (exit code $code): $exe $($arguments -join ' ')"
    }
    return ($out -join "`n")
}

# JSON merge patch (RFC 7396), as the Tauri CLI merges --config files over tauri.conf.json.
function Merge-Json($target, $patch) {
    if ($patch -isnot [System.Management.Automation.PSCustomObject]) { return $patch }
    if ($target -isnot [System.Management.Automation.PSCustomObject]) { $target = [pscustomobject]@{} }
    foreach ($p in $patch.PSObject.Properties) {
        if ($null -eq $p.Value) {
            $target.PSObject.Properties.Remove($p.Name)
        } elseif ($target.PSObject.Properties[$p.Name]) {
            $target.($p.Name) = Merge-Json $target.($p.Name) $p.Value
        } else {
            $target | Add-Member -NotePropertyName $p.Name -NotePropertyValue (Merge-Json $null $p.Value)
        }
    }
    return $target
}

# The updater settings of a release build, or the first problem with them.
function Test-ReleaseUpdater($merged) {
    $plugins = $merged.PSObject.Properties["plugins"]
    if (-not $plugins -or -not $plugins.Value.PSObject.Properties["updater"]) { return "plugins > updater is missing" }
    $u = $plugins.Value.updater
    $endpoints = @($u.endpoints)
    if ($endpoints.Count -ne 1 -or $endpoints[0] -ne $ReleaseEndpoint) {
        return "the updater endpoints are not exactly [$ReleaseEndpoint]: $($endpoints -join ', ')"
    }
    if ($u.pubkey -ne $ReleasePubkey) { return "the updater public key is not the release key" }
    foreach ($p in $u.PSObject.Properties) {
        if (($p.Name -like "dangerous*" -or $p.Name -eq "allowDowngrades") -and $p.Value -ne $false) {
            return "plugins > updater > $($p.Name) is set (insecure or downgrading switches are for tests only)"
        }
    }
    if (-not $u.PSObject.Properties["requireSignedVersion"] -or $u.requireSignedVersion -ne $true) {
        return "plugins > updater > requireSignedVersion must be true"
    }
    if ($u.PSObject.Properties["windows"] -and $u.windows.PSObject.Properties["installerArgs"] -and @($u.windows.installerArgs).Count -gt 0) {
        return "plugins > updater > windows > installerArgs is set"
    }
    return $null
}

$saved = @{}
function Set-EnvFor([string]$name, $value) {
    if (-not $saved.ContainsKey($name)) { $saved[$name] = [Environment]::GetEnvironmentVariable($name, "Process") }
    [Environment]::SetEnvironmentVariable($name, $value, "Process")
}

try {
    if ($Release -and $Unsigned) { throw "-Release and -Unsigned cannot be used together" }
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        $cargoBin = Join-Path $HOME ".cargo\bin"
        if (Test-Path (Join-Path $cargoBin "cargo.exe")) {
            $env:Path = "$cargoBin;$env:Path"
        } else {
            throw "cargo not found (not on PATH, not in $cargoBin)"
        }
    }
    foreach ($tool in @("npm", "npx", "rustc")) {
        if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool not found on PATH" }
    }
    $notesText = ""
    if ($Notes) {
        if (-not (Test-Path -PathType Leaf $Notes)) { throw "-Notes: no such file: $Notes" }
        $notesText = (Get-Content -Raw -Encoding UTF8 -Path $Notes).Trim()
    }

    Write-Step "0/4 release configuration"
    $metadata = Get-NativeOutput $desktop "cargo" @("metadata", "--format-version", "1", "--no-deps", "--locked") | ConvertFrom-Json
    $targetDir = $metadata.target_directory
    $pkg = @($metadata.packages | Where-Object { $_.name -eq "nv-shell" })
    if ($pkg.Count -ne 1) { throw "cargo metadata does not list nv-shell" }
    $version = $pkg[0].version
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "nv-shell's version is not MAJOR.MINOR.PATCH: $version" }

    if ($env:TAURI_CONFIG) { throw "TAURI_CONFIG is set: it would be merged into the release configuration" }
    foreach ($platformFile in @("tauri.windows.conf.json", "tauri.windows.conf.json5", "Tauri.windows.toml")) {
        if (Test-Path (Join-Path $shell $platformFile)) { throw "$platformFile exists: the CLI would merge it into the release configuration" }
    }
    $conf = Get-Content -Raw -Path (Join-Path $shell "tauri.conf.json") | ConvertFrom-Json
    $product = $conf.productName
    if (-not $product) { throw "tauri.conf.json has no productName" }
    $overlays = @($overlay)
    $merged = Get-Content -Raw -Path (Join-Path $shell "tauri.conf.json") | ConvertFrom-Json
    $merged = Merge-Json $merged (Get-Content -Raw -Path $overlay | ConvertFrom-Json)
    if ($merged.PSObject.Properties["version"] -and $merged.version -ne $version) {
        throw "the Tauri configuration says version $($merged.version) but Cargo.toml says $version (keep the version in Cargo.toml only)"
    }
    $problem = Test-ReleaseUpdater $merged
    if ($problem) { throw "release configuration: $problem" }
    Write-Host "Nostavio $version (Cargo.toml), updater endpoint $ReleaseEndpoint, release public key"

    # The updater key: the variable, else the owner's key file. Never printed.
    $signing = $false
    if ($Unsigned) {
        foreach ($n in @("TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PATH", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD")) { Set-EnvFor $n $null }
    } elseif ($env:TAURI_SIGNING_PRIVATE_KEY) {
        $signing = $true
        Write-Host "updater key: TAURI_SIGNING_PRIVATE_KEY"
    } elseif (Test-Path -PathType Leaf $DefaultKeyPath) {
        Set-EnvFor "TAURI_SIGNING_PRIVATE_KEY" $DefaultKeyPath
        $signing = $true
        Write-Host "updater key: $DefaultKeyPath"
    }
    if (-not $signing) {
        if ($Release) { throw "-Release: no updater key (set TAURI_SIGNING_PRIVATE_KEY, or put the key at $DefaultKeyPath)" }
        $noArtifacts = Join-Path $targetDir "nostavio-no-updater-artifacts.json"
        New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
        Set-Content -Encoding ascii -Path $noArtifacts -Value '{ "bundle": { "createUpdaterArtifacts": false } }'
        $overlays += $noArtifacts
        Write-Loud @(
            "NO UPDATER KEY$(if ($Unsigned) { ' (-Unsigned)' }): building WITHOUT update artifacts.",
            "No .sig and no latest.json: installed copies cannot update to this build.",
            "Set TAURI_SIGNING_PRIVATE_KEY or put the key at %USERPROFILE%\.tauri\nostavio-updater.key."
        )
    }
    # A key without a password needs no TAURI_SIGNING_PRIVATE_KEY_PASSWORD: with --ci the CLI
    # takes an empty one instead of asking.

    $hostLine = (Get-NativeOutput $desktop "rustc" @("-vV")) -split "`n" | Where-Object { $_ -like "host: *" }
    if (-not $hostLine) { throw "cannot read the target triple from rustc -vV" }
    $triple = ($hostLine -replace "^host: ", "").Trim()
    if ($triple -notlike "*-windows-msvc") { throw "this script builds the Windows installer; rustc's host is $triple" }
    Write-Host "$triple, target folder $targetDir"

    # The website this build links to with Web view (nv-core reads it at compile time). A
    # packaged build always carries the production address unless another one is given.
    if (-not $env:NOSTAVIO_SITE_URL) { $env:NOSTAVIO_SITE_URL = "https://nostavio.com" }
    if ($env:NOSTAVIO_SITE_URL -notmatch '^https://[a-z0-9.-]+$') { throw "NOSTAVIO_SITE_URL must be an https origin with no path: $($env:NOSTAVIO_SITE_URL)" }
    Write-Host "website address built in: $($env:NOSTAVIO_SITE_URL)"

    # Release binaries carry the source paths of panic locations; for dependencies those are
    # under CARGO_HOME (C:\Users\<name>\.cargo\registry\...), i.e. the builder's Windows user
    # name. Remap them (and this folder) for both builds. CARGO_ENCODED_RUSTFLAGS (0x1f-separated)
    # because the paths may contain spaces. Earlier flags are kept.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
    $sep = [string][char]0x1f
    $flags = @()
    if ($env:CARGO_ENCODED_RUSTFLAGS) {
        $flags += $env:CARGO_ENCODED_RUSTFLAGS -split $sep
    } elseif ($env:RUSTFLAGS) {
        $flags += $env:RUSTFLAGS -split "\s+" | Where-Object { $_ }
    }
    $flags += "--remap-path-prefix=$cargoHome=cargo-home"
    $flags += "--remap-path-prefix=$desktop=desktop"
    # Link the C runtime into both programs, so a PC without the Visual C++ runtime
    # (VCRUNTIME140.dll is not part of Windows) can run them: setup then has nothing to install
    # but WebView2. Checked in step 4.
    if (-not ($flags | Where-Object { $_ -match 'crt-static' })) { $flags += "-Ctarget-feature=+crt-static" }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join $sep
    Remove-Item Env:\RUSTFLAGS -ErrorAction SilentlyContinue

    if ($Ci) {
        Write-Step "npm ci (ui)"
        Invoke-Native $ui "npm" @("ci")
    }

    Write-Step "1/4 UI: npm run build (ui/dist)"
    Invoke-Native $ui "npm" @("run", "build")
    if (-not (Test-Path (Join-Path $ui "dist\index.html"))) { throw "ui/dist/index.html missing after the UI build" }

    Write-Step "2/4 host: cargo build --release -p nv-host --bin nostavio-host"
    Invoke-Native $desktop "cargo" @("build", "--release", "--locked", "-p", "nv-host", "--bin", "nostavio-host")
    $hostExe = Join-Path $targetDir "release\nostavio-host.exe"
    if (-not (Test-Path $hostExe)) { throw "$hostExe missing after the host build" }
    $binaries = Join-Path $shell "binaries"
    New-Item -ItemType Directory -Force -Path $binaries | Out-Null
    $staged = Join-Path $binaries "nostavio-host-$triple.exe"
    if (Test-Path $staged) { Remove-Item -Force $staged }
    Copy-Item -Path $hostExe -Destination $staged
    if ((Get-FileHash $hostExe).Hash -ne (Get-FileHash $staged).Hash) { throw "staging the host failed: $staged differs from $hostExe" }
    Write-Host "staged $staged"

    # Artifacts of an earlier run must not be taken for this one's.
    $bundleDir = Join-Path $targetDir "release\bundle\nsis"
    if (Test-Path $bundleDir) {
        Get-ChildItem -Path $bundleDir -File | Where-Object { $_.Name -like "*.sig" -or $_.Name -eq "latest.json" } | Remove-Item -Force
    }

    Write-Step "3/4 window and installer: tauri build --bundles nsis (pinned CLI from ui/node_modules)"
    $env:TAURI_APP_PATH = $shell
    $cliArgs = @("--no-install", "tauri", "build", "--ci", "--bundles", "nsis")
    foreach ($o in $overlays) { $cliArgs += @("--config", $o) }
    $cliArgs += @("--", "--locked")
    try {
        Invoke-Native $ui "npx" $cliArgs
    } finally {
        Remove-Item Env:\TAURI_APP_PATH -ErrorAction SilentlyContinue
    }

    Write-Step "4/4 checks"
    $nsi = Join-Path $targetDir "release\nsis\x64\installer.nsi"
    if (-not (Test-Path $nsi)) { throw "the generated installer script is missing: $nsi" }
    $script = Get-Content -Raw -Path $nsi
    if (-not $script.Contains('StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"')) {
        throw "the generated installer script does not default to %LOCALAPPDATA%\Programs\$product (is bundle > windows > nsis > template set?): $nsi"
    }
    if ($script -match '(?im)^\s*RmDir\s+/r') {
        throw "the generated installer script deletes a folder recursively (RmDir /r): $nsi"
    }
    if (-not $script.Contains('"/oname=nostavio-host.exe"')) {
        throw "the generated installer script does not install nostavio-host.exe: $nsi"
    }
    if (-not $script.Contains("!define VERSION `"$version`"")) {
        throw "the generated installer script is not for version $version"
    }

    # The shipped programs should not carry this PC's user profile path (the Windows user name).
    # The Rust remapping above removes it from Rust code; C code compiled by a dependency's build
    # script keeps its __FILE__ paths (today aws-lc-sys, under CARGO_HOME), which rustc flags
    # cannot reach. Reported, not fatal: a CI build only carries the runner's profile path.
    $userProfile = [Environment]::GetFolderPath("UserProfile")
    $windowExe = Join-Path $targetDir "release\nostavio.exe"
    foreach ($exe in @($windowExe, $staged)) {
        $text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($exe))
        # Neither program may need a runtime that Windows does not ship (the names of the DLLs a
        # program imports are stored in it as plain text).
        foreach ($dll in @("VCRUNTIME140", "MSVCP140")) {
            if ($text.IndexOf($dll, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "$(Split-Path -Leaf $exe) needs the Visual C++ runtime ($dll): it would not start on a PC without it"
            }
        }
        $hits = 0
        $at = $text.IndexOf($userProfile, [StringComparison]::OrdinalIgnoreCase)
        while ($at -ge 0) { $hits++; $at = $text.IndexOf($userProfile, $at + 1, [StringComparison]::OrdinalIgnoreCase) }
        if ($hits -gt 0) {
            Write-Host "WARNING: $(Split-Path -Leaf $exe) contains this PC's user profile path $hits times (C dependencies' source paths); build on CI for a release" -ForegroundColor Yellow
        }
    }

    $installerName = "$($product)_$($version)_x64-setup.exe"
    $installer = Join-Path $bundleDir $installerName
    if (-not (Test-Path $installer)) { throw "the installer is missing: $installer" }

    # One version everywhere: Cargo.toml, the window, the installer.
    foreach ($file in @($windowExe, $installer)) {
        $pv = (Get-Item $file).VersionInfo.ProductVersion
        if (-not $pv -or ($pv -replace '(\.0)+$', '') -ne ($version -replace '(\.0)+$', '')) {
            throw "$(Split-Path -Leaf $file) says version '$pv', Cargo.toml says $version"
        }
    }

    $item = Get-Item $installer
    $sha = (Get-FileHash -Algorithm SHA256 -Path $installer).Hash.ToLowerInvariant()
    $sigPath = "$installer.sig"
    $manifestPath = Join-Path $bundleDir "latest.json"
    if ($signing) {
        if (-not (Test-Path $sigPath)) { throw "the installer was not signed for the updater: $sigPath is missing" }
        $signature = (Get-Content -Raw -Path $sigPath).Trim()
        $url = "https://github.com/$ReleaseRepo/releases/download/v$version/$installerName"
        $manifest = [ordered]@{
            version   = $version
            notes     = $notesText
            pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
            platforms = [ordered]@{
                "windows-x86_64" = [ordered]@{ signature = $signature; url = $url }
            }
        }
        $json = $manifest | ConvertTo-Json -Depth 5
        [System.IO.File]::WriteAllText($manifestPath, $json, (New-Object System.Text.UTF8Encoding($false)))
    } elseif (Test-Path $sigPath) {
        throw "a signature appeared although no key was given: $sigPath"
    }

    Write-Host ""
    Write-Host "Installer: $($item.FullName)" -ForegroundColor Green
    Write-Host "Size:      $($item.Length) bytes"
    Write-Host "SHA-256:   $sha"
    if ($signing) {
        Write-Host "Signature: $sigPath" -ForegroundColor Green
        Write-Host "Manifest:  $manifestPath (url $url)" -ForegroundColor Green
    } else {
        Write-Loud @("UNSIGNED FOR THE UPDATER: no .sig, no latest.json. Do not publish this build as an update.")
    }
    if ($env:GITHUB_OUTPUT) {
        Add-Content -Path $env:GITHUB_OUTPUT -Value "installer=$($item.FullName)"
        Add-Content -Path $env:GITHUB_OUTPUT -Value "sha256=$sha"
        Add-Content -Path $env:GITHUB_OUTPUT -Value "version=$version"
        if ($signing) {
            Add-Content -Path $env:GITHUB_OUTPUT -Value "signature=$sigPath"
            Add-Content -Path $env:GITHUB_OUTPUT -Value "manifest=$manifestPath"
        }
    }
} catch {
    Write-Host ""
    Write-Host "PACKAGING FAILED: $($_.Exception.Message)" -ForegroundColor Red
    exit 1
} finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k], "Process") }
}
