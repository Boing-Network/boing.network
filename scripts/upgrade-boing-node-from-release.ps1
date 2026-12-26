# Replace target\release\boing-node.exe (and optional boing CLI) from an official GitHub release zip.
# Run on the **tunnel origin** (the PC where boing-node listens on the port cloudflared forwards to).
#
# Prerequisite: stop the running boing-node so the .exe is not locked.
# Cloudflare / cloudflared do **not** deploy binaries; this script only updates files on this machine.
#
# Usage (from repo root, PowerShell):
#   .\scripts\upgrade-boing-node-from-release.ps1
#   .\scripts\upgrade-boing-node-from-release.ps1 -Tag testnet-v0.1.40 -ExpectedSha256 <64-hex-of-zip>
#
param(
    [string]$Tag = "testnet-v0.1.40",
    [string]$ExpectedSha256 = "",
    [switch]$WithCli,
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $RepoRoot

# Built-in SHA for testnet-v0.1.8 Windows zip (see website/functions/api/networks.js BOING_ZIP_SHA.windows).
$BuiltinSha = @{
    "testnet-v0.1.40" = "454068210d5e6e95e4eec71d7aee29abafd4426c64479152893c741c3663eccb"
    "testnet-v0.1.39" = "62912f8a6d1f27e001b7d5e7fc1f5995f49c8752eaee2ed40830fe336359ba86"
    "testnet-v0.1.38" = "8996f12e0983742a16fae84c8397e7005377e5dcf8d9a114076be09196d8d93b"
    "testnet-v0.1.37" = "e233aa22b50411a9c143974ca80898b3cd774afff80b2237641c34bf96cb1361"
    "testnet-v0.1.36" = "dbbdff35c70346b3dbd2f0d25b69f56a2173ec6822ac9f47241e5b04f72afec6"
    "testnet-v0.1.35" = "954073dd6882f1d7beefa52e0474d05978cddbf749e174ccea69d648006bfcb0"
    "testnet-v0.1.34" = "f7b294ee9f7e58a5cbbf09ea3c5bf3802b0b6978d1049fdfdaf9d56884ad3458"
    "testnet-v0.1.33" = "899b85ad9aae455982446b51ba451f290a2f3d41e346a28bb56a13924b5f3bb1"
    "testnet-v0.1.32" = "7d889f8ffcb9f65b854459a5cfaad26b4f630d6d437794dd3a3afa82a5effd42"
    "testnet-v0.1.31" = "0bc3ae0c3e3aff23d3d5ea9cad024f431b290fd4c9789307c7f3f06ca6bd0f04"
    "testnet-v0.1.30" = "1396f72254d34426e47213dceaf183a28558091127b09e559559eb41e4a53d73"
    "testnet-v0.1.29" = "fcc864baadbde7a6df609052e5d2107bdd04c4726630e4023d690fb6aba9efc1"
    "testnet-v0.1.28" = "18af06923907953bbba3d56dc2f9ce4e4f2ac15700691d31ebd07681a0b0f723"
    "testnet-v0.1.27" = "4cf10f423812603fd1d84ead8aa8d419142afa058a9515395a53587522a80beb"
    "testnet-v0.1.26" = "8b4b29bb0d3ea6fa0b6c71645ad5749a32541a16058963c6afb3f2018a879917"
    "testnet-v0.1.25" = "dbb08fa8130e5a4adde1ee8f5775180a502d943472ee14e909ebc32dfbbad043"
    "testnet-v0.1.24" = "9c31f9c9d58c5312960ab5ded97f13564eb640f4d291098bc33e848c2264df19"
    "testnet-v0.1.23" = "e97d8e80e24260a35bc5924e542c4c23b06b6223a7a280e8b70a1aaa842fdc46"
    "testnet-v0.1.22" = "c829e6c132eff99fe9fcdf10c30e0999400e80d704c6296cedb3b89d94393770"
    "testnet-v0.1.21" = "6b15c32deee46a6e17b252fac0050a992994c96c1447c930013f180bb4081a5f"
    "testnet-v0.1.8" = "2cea7a6f093990c02bf405a20caf3b68bb59b434b69421449ab6bb4fec96a16a"
}

$ZipName = "release-windows-x86_64.zip"
$NodeInZip = "boing-node-windows-x86_64.exe"
$CliInZip = "boing-windows-x86_64.exe"

$expect = $ExpectedSha256
if (-not $expect) {
    if ($BuiltinSha.ContainsKey($Tag)) {
        $expect = $BuiltinSha[$Tag]
    } else {
        Write-Error "No built-in SHA for tag '$Tag'. Pass -ExpectedSha256 (full zip SHA256) or use a pinned tag."
    }
}

$url = "https://github.com/Boing-Network/boing.network/releases/download/$Tag/$ZipName"
$stage = Join-Path ([System.IO.Path]::GetTempPath()) ("boing-upgrade-" + [Guid]::NewGuid().ToString("n"))
New-Item -ItemType Directory -Path $stage | Out-Null
$zipPath = Join-Path $stage $ZipName

try {
    if (-not $Force) {
        Write-Host "This will replace $RepoRoot\target\release\boing-node.exe (tag: $Tag)."
        Write-Host "Stop boing-node first. Press Enter to continue."
        Read-Host | Out-Null
    }

    Write-Host "Downloading $url ..."
    Invoke-WebRequest -Uri $url -OutFile $zipPath -UseBasicParsing

    $hash = (Get-FileHash -Algorithm SHA256 -Path $zipPath).Hash.ToLowerInvariant()
    if ($hash -ne $expect.ToLowerInvariant()) {
        Write-Error "SHA256 mismatch for $ZipName`n  expected: $expect`n  actual:   $hash"
    }

    $extract = Join-Path $stage "extract"
    New-Item -ItemType Directory -Path $extract | Out-Null
    Expand-Archive -LiteralPath $zipPath -DestinationPath $extract -Force

    $nodeSrc = Join-Path $extract $NodeInZip
    if (-not (Test-Path -LiteralPath $nodeSrc)) {
        Write-Error "Zip did not contain $NodeInZip"
    }

    $targetDir = Join-Path $RepoRoot "target\release"
    New-Item -ItemType Directory -Path $targetDir -Force | Out-Null
    $dest = Join-Path $targetDir "boing-node.exe"
    if (Test-Path -LiteralPath $dest) {
        $bak = "$dest.bak." + (Get-Date -Format "yyyyMMddHHmmss")
        Copy-Item -LiteralPath $dest -Destination $bak -Force
    }
    Copy-Item -LiteralPath $nodeSrc -Destination $dest -Force
    Write-Host "Installed: $dest"

    if ($WithCli) {
        $cliSrc = Join-Path $extract $CliInZip
        if (-not (Test-Path -LiteralPath $cliSrc)) {
            Write-Warning "Zip did not contain $CliInZip"
        } else {
            $cliDest = Join-Path $targetDir "boing.exe"
            if (Test-Path -LiteralPath $cliDest) {
                $bakc = "$cliDest.bak." + (Get-Date -Format "yyyyMMddHHmmss")
                Copy-Item -LiteralPath $cliDest -Destination $bakc -Force
            }
            Copy-Item -LiteralPath $cliSrc -Destination $cliDest -Force
            Write-Host "Installed: $cliDest"
        }
    }
}
finally {
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host "Done. Restart boing-node (e.g. scripts\start-bootnode-1.bat). cloudflared unchanged if RPC stays on 8545."
