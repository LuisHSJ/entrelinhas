param(
    [switch]$SkipWebUI,
    [switch]$DebugBuild
)

$ErrorActionPreference = "Stop"

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$Label,
        [Parameter(Mandatory = $true)][scriptblock]$Command
    )
    $global:LASTEXITCODE = 0
    & $Command
    if ($LASTEXITCODE -ne 0) {
        throw "$Label failed with exit code $LASTEXITCODE"
    }
}

$WinDir = Split-Path -Parent $PSScriptRoot
$RepoRoot = Split-Path -Parent $WinDir
$WebUIDir = Join-Path $RepoRoot "WebUI"
$Profile = if ($DebugBuild) { "debug" } else { "release" }
$TargetDir = Join-Path $WinDir "target\$Profile"
$DistDir = Join-Path $WinDir "dist\Entrelinhas"

$EnvLocalPath = Join-Path $RepoRoot ".env.local"
if (Test-Path $EnvLocalPath) {
    foreach ($rawLine in Get-Content $EnvLocalPath) {
        $line = $rawLine.Trim()
        if (-not $line -or $line.StartsWith("#")) { continue }
        if ($line.StartsWith("export ")) { $line = $line.Substring(7).Trim() }
        $eq = $line.IndexOf("=")
        if ($eq -le 0) { continue }
        $key = $line.Substring(0, $eq).Trim()
        $val = $line.Substring($eq + 1).Trim()
        if (($val.StartsWith('"') -and $val.EndsWith('"')) -or ($val.StartsWith("'") -and $val.EndsWith("'"))) {
            if ($val.Length -ge 2) { $val = $val.Substring(1, $val.Length - 2) }
        }
        if ([string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable($key, "Process"))) {
            [Environment]::SetEnvironmentVariable($key, $val, "Process")
        }
    }
}

if (-not $DebugBuild -and [string]::IsNullOrWhiteSpace($env:ENTRELINHAS_POSTHOG_API_KEY)) {
    $requirePostHog = "$($env:ENTRELINHAS_REQUIRE_POSTHOG_API_KEY)".ToLowerInvariant()
    if ($requirePostHog -in @("1", "true", "yes")) {
        throw "Missing ENTRELINHAS_POSTHOG_API_KEY. Export it or set it in .env.local for release builds."
    }
    Write-Warning "Building Windows release binary without ENTRELINHAS_POSTHOG_API_KEY; PostHog product analytics will be disabled at runtime."
}

if (-not $SkipWebUI) {
    Write-Host "Building WebUI single-file bundle..."
    Push-Location $WebUIDir
    try {
        Invoke-Checked "WebUI typecheck" { npm run typecheck }
        Invoke-Checked "WebUI tests" { npm test }
        Invoke-Checked "WebUI build" { npm run build }
    } finally {
        Pop-Location
    }
}

Write-Host "Building Entrelinhas for Windows ($Profile)..."
Push-Location $WinDir
try {
    if ($DebugBuild) {
        Invoke-Checked "cargo build" { cargo build }
    } else {
        Invoke-Checked "cargo build --release" { cargo build --release }
    }
} finally {
    Pop-Location
}

# Wipe staging directory so a stale artifact can never survive into packaging.
if (Test-Path $DistDir) {
    Remove-Item $DistDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $DistDir "assets") | Out-Null

$ExeSrc = Join-Path $TargetDir "entrelinhas.exe"
if (-not (Test-Path $ExeSrc)) {
    throw "Expected binary missing at $ExeSrc"
}
Copy-Item $ExeSrc (Join-Path $DistDir "entrelinhas.exe") -Force

$DmlSrc = Join-Path $TargetDir "DirectML.dll"
if (-not (Test-Path $DmlSrc)) {
    $FoundDml = Get-ChildItem "$env:LOCALAPPDATA\ort.pyke.io\dfbin\x86_64-pc-windows-msvc" -Recurse -Filter "DirectML.dll" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($FoundDml) { $DmlSrc = $FoundDml.FullName }
}
if (-not (Test-Path $DmlSrc)) {
    throw "Required DirectML.dll not found alongside binary or in ort cache."
}
Copy-Item $DmlSrc (Join-Path $DistDir "DirectML.dll") -Force

# sherpa-onnx (the live subtitles' local recognizer) is linked as DLLs and brings its own
# onnxruntime.dll; the app's own ONNX Runtime is linked in statically, so the two don't meet.
foreach ($Dll in @("sherpa-onnx-c-api.dll", "sherpa-onnx-cxx-api.dll", "onnxruntime.dll", "onnxruntime_providers_shared.dll")) {
    $DllSrc = Join-Path $TargetDir $Dll
    if (-not (Test-Path $DllSrc)) {
        throw "Required $Dll not found alongside binary (sherpa-onnx build output)."
    }
    Copy-Item $DllSrc (Join-Path $DistDir $Dll) -Force
}

# App-local Visual C++ Redistributable desktop x64 CRT DLLs (exclude OneCore
# and never fall back to an arbitrarily older System32 copy).
$RequiredCrtDlls = @(
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
    "msvcp140_1.dll"
)
$RedistCandidates = @(
    Get-ChildItem "C:\Program Files\Microsoft Visual Studio", "C:\Program Files (x86)\Microsoft Visual Studio" -Recurse -Filter "vcruntime140.dll" -ErrorAction SilentlyContinue |
        Where-Object {
            $_.FullName -match "\\x64\\Microsoft\.VC14\d\.CRT\\" -and
            $_.FullName -notmatch "\\onecore\\"
        } |
        Sort-Object FullName -Descending
)
if ($RedistCandidates.Count -eq 0) {
    throw "Desktop x64 MSVC Redistributable CRT folder (x64\Microsoft.VC14x.CRT) not found under Visual Studio. Refusing to fall back to System32."
}
$CrtSourceDir = $RedistCandidates[0].DirectoryName
Write-Host "Bundling desktop x64 VC++ CRT DLLs from: $CrtSourceDir"
foreach ($dll in $RequiredCrtDlls) {
    $dllSrc = Join-Path $CrtSourceDir $dll
    if (-not (Test-Path $dllSrc)) {
        throw "Required VC++ runtime DLL '$dll' missing from '$CrtSourceDir'."
    }
    Copy-Item $dllSrc (Join-Path $DistDir $dll) -Force
}

$AssetsSrc = Join-Path $WinDir "assets"
if (Test-Path $AssetsSrc) {
    Get-ChildItem $AssetsSrc -File | Where-Object { $_.Name -ne "app.manifest" } | ForEach-Object {
        Copy-Item $_.FullName (Join-Path (Join-Path $DistDir "assets") $_.Name) -Force
    }
}

# Stage pinned transcribe.cpp v0.6.0 Windows native runtime (transcribe.dll + ggml*.dll + licenses).
$TranscribeVersion = "0.6.0"
$TranscribeUrl = "https://github.com/handy-computer/transcribe.cpp/releases/download/v0.6.0/transcribe-native-0.6.0-windows-x86_64-cpu-vulkan.tar.gz"
$TranscribeSha256 = "d30604227513b5b6545544940806379b5d4e2349efd47265d4db6611cdab453f"
$TranscribeCacheRoot = Join-Path $WinDir ".cache\transcribe-$TranscribeVersion"
$TranscribeArchive = Join-Path $TranscribeCacheRoot "transcribe-native-$TranscribeVersion-windows-x86_64-cpu-vulkan.tar.gz"
$TranscribeExtracted = Join-Path $TranscribeCacheRoot "transcribe-native-windows-x86_64-cpu-vulkan"
$TranscribeDest = Join-Path $DistDir "transcribe"

New-Item -ItemType Directory -Force -Path $TranscribeCacheRoot | Out-Null
$needsDownload = $true
if (Test-Path $TranscribeArchive) {
    $existingHash = (Get-FileHash -Path $TranscribeArchive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($existingHash -eq $TranscribeSha256) {
        $needsDownload = $false
    } else {
        Remove-Item $TranscribeArchive -Force
    }
}
if ($needsDownload) {
    Write-Host "Downloading transcribe.cpp v$TranscribeVersion Windows runtime..."
    $tmpArchive = "$TranscribeArchive.partial"
    Remove-Item $tmpArchive -Force -ErrorAction SilentlyContinue
    Invoke-WebRequest -Uri $TranscribeUrl -OutFile $tmpArchive -UseBasicParsing -ErrorAction Stop
    $downloadedHash = (Get-FileHash -Path $tmpArchive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($downloadedHash -ne $TranscribeSha256) {
        Remove-Item $tmpArchive -Force -ErrorAction SilentlyContinue
        throw "transcribe.cpp archive SHA-256 mismatch (expected $TranscribeSha256, got $downloadedHash)"
    }
    Move-Item $tmpArchive $TranscribeArchive -Force
}

$TranscribeMarker = "$TranscribeExtracted.ok"
$ExistingMarker = if (Test-Path $TranscribeMarker) { (Get-Content $TranscribeMarker -Raw -ErrorAction SilentlyContinue).Trim() } else { "" }
if ($ExistingMarker -ne $TranscribeSha256 -or -not (Test-Path (Join-Path $TranscribeExtracted "transcribe.dll")) -or -not (Test-Path (Join-Path $TranscribeExtracted "licenses\LICENSE"))) {
    $TranscribeStaging = Join-Path $TranscribeCacheRoot ".extract-$PID"
    Remove-Item $TranscribeStaging, $TranscribeExtracted, $TranscribeMarker -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path $TranscribeStaging | Out-Null
    $TarExe = Join-Path $env:SystemRoot "System32\tar.exe"
    Invoke-Checked "Extract transcribe.cpp runtime" { & $TarExe -xzf $TranscribeArchive -C $TranscribeStaging }
    $StagedPayload = Join-Path $TranscribeStaging "transcribe-native-windows-x86_64-cpu-vulkan"
    if (-not (Test-Path (Join-Path $StagedPayload "transcribe.dll"))) {
        throw "Expected transcribe.dll missing under $StagedPayload"
    }
    if (-not (Test-Path (Join-Path $StagedPayload "licenses\LICENSE"))) {
        throw "Expected transcribe.cpp LICENSE missing under $StagedPayload\licenses"
    }
    Move-Item $StagedPayload $TranscribeExtracted -Force
    Remove-Item $TranscribeStaging -Recurse -Force -ErrorAction SilentlyContinue
    Set-Content -Path $TranscribeMarker -Value $TranscribeSha256 -Encoding ASCII -NoNewline
}
New-Item -ItemType Directory -Force -Path $TranscribeDest | Out-Null
Copy-Item (Join-Path $TranscribeExtracted "*") $TranscribeDest -Recurse -Force

# Stage pinned llama.cpp b13132 (Vulkan) for the Entrelinhas' own AI: only llama-server.exe and the
# DLLs it loads, in their own folder (its ggml*.dll differ from transcribe.cpp's).
$LlamaBuild = "b13132"
$LlamaUrl = "https://github.com/ggml-org/llama.cpp/releases/download/$LlamaBuild/llama-$LlamaBuild-bin-win-vulkan-x64.zip"
$LlamaSha256 = "19059082b3e4d7bc300a0283c15238fb0e3050d366195a4d1248df429b3c33fa"
$LlamaCacheRoot = Join-Path $WinDir ".cache\llama-$LlamaBuild"
$LlamaArchive = Join-Path $LlamaCacheRoot "llama-$LlamaBuild-bin-win-vulkan-x64.zip"
$LlamaExtracted = Join-Path $LlamaCacheRoot "extracted"
$LlamaDest = Join-Path $DistDir "llama"

New-Item -ItemType Directory -Force -Path $LlamaCacheRoot | Out-Null
if (-not (Test-Path $LlamaArchive) -or (Get-FileHash -Path $LlamaArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $LlamaSha256) {
    Write-Host "Downloading llama.cpp $LlamaBuild (Vulkan)..."
    $tmpArchive = "$LlamaArchive.partial"
    Remove-Item $tmpArchive, $LlamaArchive -Force -ErrorAction SilentlyContinue
    Invoke-WebRequest -Uri $LlamaUrl -OutFile $tmpArchive -UseBasicParsing -ErrorAction Stop
    $downloadedHash = (Get-FileHash -Path $tmpArchive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($downloadedHash -ne $LlamaSha256) {
        Remove-Item $tmpArchive -Force -ErrorAction SilentlyContinue
        throw "llama.cpp archive SHA-256 mismatch (expected $LlamaSha256, got $downloadedHash)"
    }
    Move-Item $tmpArchive $LlamaArchive -Force
    Remove-Item $LlamaExtracted -Recurse -Force -ErrorAction SilentlyContinue
}
if (-not (Test-Path (Join-Path $LlamaExtracted "llama-server.exe"))) {
    Remove-Item $LlamaExtracted -Recurse -Force -ErrorAction SilentlyContinue
    Expand-Archive -Path $LlamaArchive -DestinationPath $LlamaExtracted -Force
    if (-not (Test-Path (Join-Path $LlamaExtracted "llama-server.exe"))) {
        throw "Expected llama-server.exe missing under $LlamaExtracted"
    }
}
Remove-Item $LlamaDest -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $LlamaDest | Out-Null
Get-ChildItem $LlamaExtracted -File | Where-Object {
    $_.Name -in @("llama-server.exe", "llama-server-impl.dll", "llama.dll", "llama-common.dll", "mtmd.dll", "libomp.dll") -or
    $_.Name -like "ggml*.dll" -or $_.Name -like "LICENSE*"
} | ForEach-Object { Copy-Item $_.FullName (Join-Path $LlamaDest $_.Name) -Force }

# The licenses of everything staged above, as they ask (the MIT notice, credits, third parties).
$LicensesDest = Join-Path $DistDir "licenses"
New-Item -ItemType Directory -Force -Path $LicensesDest | Out-Null
Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $LicensesDest "LICENSE.txt") -Force
Copy-Item (Join-Path $RepoRoot "NOTICE") (Join-Path $LicensesDest "NOTICE.txt") -Force
Invoke-Checked "Third-party licenses" { node (Join-Path $PSScriptRoot "third_party_licenses.mjs") (Join-Path $LicensesDest "THIRD-PARTY.txt") }

Write-Host "Packaged Windows bundle at: $DistDir"
Get-ChildItem $DistDir | Select-Object Name, Length
