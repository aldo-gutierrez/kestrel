[CmdletBinding()]
param(
    [string]$GccPath
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$originalPath = $env:PATH
Push-Location $repoRoot

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [string[]]$ArgumentList = @(),
        [Parameter(Mandatory = $true)][string]$Label
    )

    $previousErrorActionPreference = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        $output = & $FilePath @ArgumentList 2>&1
        $exitCode = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previousErrorActionPreference
    }
    $text = (($output | ForEach-Object { "$_" }) -join "`n")
    if ($exitCode -ne 0) {
        throw "$Label failed with exit code ${exitCode}:`n$text"
    }
    return $text
}

function Normalize-Output {
    param([string]$Text)
    $normalized = $Text.Replace("`r`n", "`n")
    while ($normalized.EndsWith("`n")) {
        $normalized = $normalized.Substring(0, $normalized.Length - 1)
    }
    return $normalized
}

function Get-ResultFingerprint {
    param(
        [string]$Output,
        [string]$Label
    )

    $match = [regex]::Match($Output, '(?m)^result=([0-9a-fA-F]{1,16})\s*$')
    if (-not $match.Success) {
        throw "$Label did not print a result= fingerprint:`n$Output"
    }
    return ([Convert]::ToUInt64($match.Groups[1].Value, 16)).ToString('x16')
}

function Get-KbcFingerprint {
    param([string]$Output)

    $match = [regex]::Match($Output, '(?m)^r0\s*=\s*(\d+)\s*$')
    if (-not $match.Success) {
        throw "KBC interpreter did not print r0:`n$Output"
    }
    return ([Convert]::ToUInt64($match.Groups[1].Value, 10)).ToString('x16')
}

try {
    if (-not $GccPath) {
        $gccCommand = Get-Command gcc.exe -ErrorAction SilentlyContinue
        if ($gccCommand) {
            $GccPath = $gccCommand.Source
        } else {
            $gccFile = Get-ChildItem `
                -Path 'C:\Program Files\JetBrains\CLion*\bin\mingw\bin\gcc.exe' `
                -File -ErrorAction SilentlyContinue |
                Select-Object -First 1
            if ($gccFile) {
                $GccPath = $gccFile.FullName
            }
        }
    }

    if (-not $GccPath -or -not (Test-Path -LiteralPath $GccPath -PathType Leaf)) {
        throw 'A C compiler is required. Install/use MinGW GCC or pass -GccPath <path-to-gcc.exe>.'
    }
    $GccPath = (Resolve-Path -LiteralPath $GccPath).Path
    $env:PATH = "$(Split-Path -Parent $GccPath);$env:PATH"

    $null = Invoke-Checked -FilePath 'cargo' -ArgumentList @('build', '--bin', 'kbc') -Label 'Building the KBC CLI'
    $null = Invoke-Checked -FilePath 'rustc' -ArgumentList @('--version') -Label 'Checking rustc'
    $kbcExe = Join-Path $repoRoot 'target\debug\kbc.exe'
    $programDir = Join-Path $repoRoot 'examples\programs'
    $buildDir = Join-Path $repoRoot 'target\cross-language-parity'
    New-Item -ItemType Directory -Force -Path $buildDir | Out-Null

    $standalonePrograms = @(
        'rle_codec',
        'ppm_image_pipeline',
        'quantized_mlp',
        'particle_simulation',
        'cpu_instruction_conformance'
    )
    $fullOutputPrograms = @(
        'rle_codec',
        'ppm_image_pipeline',
        'quantized_mlp'
    )

    foreach ($name in $standalonePrograms) {
        Write-Host "Building and comparing $name..."
        $sourceC = Join-Path $programDir "$name.c"
        $sourceRs = Join-Path $programDir "$name.rs"
        $sourceAsm = Join-Path $programDir "$name.kasm"
        $cExe = Join-Path $buildDir "${name}_c.exe"
        $rsExe = Join-Path $buildDir "${name}_rs.exe"
        $kbcFile = Join-Path $buildDir "$name.kbc"
        $aotC = Join-Path $buildDir "${name}_aot.c"
        $aotExe = Join-Path $buildDir "${name}_aot.exe"

        $cArgs = @('-std=c11', '-O2', '-Wall', '-Wextra', '-Wpedantic')
        if ($name -eq 'particle_simulation') {
            $cArgs += '-ffp-contract=off'
        }
        $cArgs += @($sourceC, '-lm', '-o', $cExe)
        $null = Invoke-Checked -FilePath $GccPath -ArgumentList $cArgs -Label "Compiling $name C reference"

        $null = Invoke-Checked -FilePath 'rustc' `
            -ArgumentList @('--edition=2024', '-O', $sourceRs, '-o', $rsExe) `
            -Label "Compiling $name Rust reference"
        $null = Invoke-Checked -FilePath $kbcExe `
            -ArgumentList @('asm', $sourceAsm, '-o', $kbcFile) `
            -Label "Assembling $name KBC"
        $null = Invoke-Checked -FilePath $kbcExe `
            -ArgumentList @('aot', $sourceAsm, '-o', $aotC) `
            -Label "Generating $name AOT C"

        $aotArgs = @('-std=c11', '-O2', '-mavx2', '-mfma', '-mf16c')
        if ($name -eq 'particle_simulation') {
            $aotArgs += '-ffp-contract=off'
        }
        $aotArgs += @($aotC, '-lm', '-o', $aotExe)
        $null = Invoke-Checked -FilePath $GccPath -ArgumentList $aotArgs -Label "Compiling $name AOT C"

        $cOutput = Invoke-Checked -FilePath $cExe -Label "Running $name C reference"
        $rsOutput = Invoke-Checked -FilePath $rsExe -Label "Running $name Rust reference"
        $kbcOutput = Invoke-Checked -FilePath $kbcExe `
            -ArgumentList @('run', $kbcFile) -Label "Running $name in the KBC interpreter"
        $aotOutput = Invoke-Checked -FilePath $aotExe -Label "Running $name AOT executable"

        $cResult = Get-ResultFingerprint $cOutput "$name C"
        $rsResult = Get-ResultFingerprint $rsOutput "$name Rust"
        $kbcResult = Get-KbcFingerprint $kbcOutput
        $aotResult = Get-ResultFingerprint $aotOutput "$name AOT"
        foreach ($result in @($rsResult, $kbcResult, $aotResult)) {
            if ($result -cne $cResult) {
                throw "$name result mismatch: C=$cResult Rust=$rsResult KBC=$kbcResult AOT=$aotResult"
            }
        }

        if ($fullOutputPrograms -contains $name) {
            if ((Normalize-Output $cOutput) -cne (Normalize-Output $rsOutput)) {
                throw "$name C and Rust reference output differs."
            }
        }
        Write-Host "  matched result=$cResult (C, Rust, KBC interpreter, AOT C)"
    }

    Write-Host 'Building and comparing portable i32/GPR-f32 lowerings...'
    $typedAsm = Join-Path $programDir 'gpr_type_conformance.kasm'
    $typedKbc = Join-Path $buildDir 'gpr_type_conformance.kbc'
    $typedC = Join-Path $buildDir 'gpr_type_conformance_aot.c'
    $typedExe = Join-Path $buildDir 'gpr_type_conformance_aot.exe'
    $null = Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('asm', $typedAsm, '-o', $typedKbc) `
        -Label 'Assembling portable i32/GPR-f32 fixture'
    $null = Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('aot', $typedAsm, '-o', $typedC) `
        -Label 'Generating portable i32/GPR-f32 AOT C'
    $null = Invoke-Checked -FilePath $GccPath `
        -ArgumentList @('-std=c11', '-O2', '-mavx2', '-mfma', '-mf16c', $typedC, '-lm', '-o', $typedExe) `
        -Label 'Compiling portable i32/GPR-f32 AOT C'
    $typedKbcResult = Get-KbcFingerprint (Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('run', $typedKbc) -Label 'Running portable i32/GPR-f32 interpreter fixture')
    $typedAotResult = Get-ResultFingerprint (Invoke-Checked -FilePath $typedExe `
        -Label 'Running portable i32/GPR-f32 AOT fixture') 'Portable i32/GPR-f32 AOT'
    if ($typedKbcResult -cne $typedAotResult) {
        throw "Portable i32/GPR-f32 result mismatch: KBC=$typedKbcResult AOT=$typedAotResult"
    }
    Write-Host "  matched result=$typedKbcResult (KBC interpreter, AOT C)"

    Write-Host 'Building and comparing V128 width-mode lowerings...'
    $v128Asm = Join-Path $programDir 'v128_width.kasm'
    $v128Kbc = Join-Path $buildDir 'v128_width.kbc'
    $v128C = Join-Path $buildDir 'v128_width_aot.c'
    $v128Exe = Join-Path $buildDir 'v128_width_aot.exe'
    $null = Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('asm', $v128Asm, '-o', $v128Kbc) `
        -Label 'Assembling V128 width-mode fixture'
    $null = Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('aot', $v128Asm, '-o', $v128C) `
        -Label 'Generating V128 width-mode AOT C'
    $null = Invoke-Checked -FilePath $GccPath `
        -ArgumentList @('-std=c11', '-O2', '-mavx2', '-mfma', '-mf16c', $v128C, '-lm', '-o', $v128Exe) `
        -Label 'Compiling V128 width-mode AOT C'
    $v128KbcResult = Get-KbcFingerprint (Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('run', $v128Kbc) -Label 'Running V128 width-mode interpreter fixture')
    $v128AotResult = Get-ResultFingerprint (Invoke-Checked -FilePath $v128Exe `
        -Label 'Running V128 width-mode AOT fixture') 'V128 width-mode AOT'
    if ($v128KbcResult -cne '0000000000000239' -or $v128AotResult -cne $v128KbcResult) {
        throw "V128 width-mode result mismatch: KBC=$v128KbcResult AOT=$v128AotResult"
    }
    Write-Host "  matched result=$v128KbcResult (KBC interpreter, AOT C)"

    Write-Host 'Building and comparing the TLS/EH AOT regression...'
    $capAsm = Join-Path $programDir 'aot_tls_eh.kasm'
    $capKbc = Join-Path $buildDir 'aot_tls_eh.kbc'
    $capC = Join-Path $buildDir 'aot_tls_eh_aot.c'
    $capExe = Join-Path $buildDir 'aot_tls_eh_aot.exe'
    $null = Invoke-Checked -FilePath $kbcExe -ArgumentList @('asm', $capAsm, '-o', $capKbc) -Label 'Assembling TLS/EH regression'
    $null = Invoke-Checked -FilePath $kbcExe -ArgumentList @('aot', $capAsm, '-o', $capC) -Label 'Generating TLS/EH AOT C'
    $null = Invoke-Checked -FilePath $GccPath `
        -ArgumentList @('-std=c11', '-O2', '-mavx2', '-mfma', '-mf16c', $capC, '-lm', '-o', $capExe) `
        -Label 'Compiling TLS/EH AOT C'
    $capKbcResult = Get-KbcFingerprint (Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('run', $capKbc) -Label 'Running TLS/EH in the KBC interpreter')
    $capAotResult = Get-ResultFingerprint (Invoke-Checked -FilePath $capExe -Label 'Running TLS/EH AOT') 'TLS/EH AOT'
    if ($capKbcResult -cne '000000000000002a' -or $capAotResult -cne $capKbcResult) {
        throw "TLS/EH result mismatch: KBC=$capKbcResult AOT=$capAotResult"
    }
    Write-Host "  matched result=$capKbcResult (KBC interpreter, AOT C)"

    Write-Host 'Building and comparing the host-integration references...'
    $hostC = Join-Path $programDir 'host_integration.c'
    $hostRs = Join-Path $programDir 'host_integration.rs'
    $hostAsm = Join-Path $programDir 'host_integration.kasm'
    $hostCExe = Join-Path $buildDir 'host_integration_c.exe'
    $hostRsExe = Join-Path $buildDir 'host_integration_rs.exe'
    $hostKbc = Join-Path $buildDir 'host_integration.kbc'
    $null = Invoke-Checked -FilePath $GccPath `
        -ArgumentList @('-std=c11', '-O2', '-Wall', '-Wextra', '-Wpedantic', '-pthread', $hostC, '-o', $hostCExe) `
        -Label 'Compiling host integration C reference'
    $null = Invoke-Checked -FilePath 'rustc' `
        -ArgumentList @('--edition=2024', '-O', $hostRs, '-o', $hostRsExe) `
        -Label 'Compiling host integration Rust reference'
    $null = Invoke-Checked -FilePath $kbcExe `
        -ArgumentList @('asm', $hostAsm, '-o', $hostKbc) `
        -Label 'Assembling host integration KBC'
    $hostCOutput = Invoke-Checked -FilePath $hostCExe -Label 'Running host integration C reference'
    $hostRsOutput = Invoke-Checked -FilePath $hostRsExe -Label 'Running host integration Rust reference'
    $hostCResult = Get-ResultFingerprint $hostCOutput 'Host integration C'
    $hostRsResult = Get-ResultFingerprint $hostRsOutput 'Host integration Rust'
    if ($hostCResult -cne '5bcc1cfc24d89136' -or $hostRsResult -cne $hostCResult) {
        throw "Host integration reference mismatch: C=$hostCResult Rust=$hostRsResult"
    }
    if ((Normalize-Output $hostCOutput) -cne (Normalize-Output $hostRsOutput)) {
        throw 'Host integration C and Rust reference output differs.'
    }

    $null = Invoke-Checked -FilePath 'cargo' -ArgumentList @('test') -Label 'Running the Rust/KBC test suite'
    Write-Host '  matched host integration result=5bcc1cfc24d89136; Rust/KBC test suite passed'
    Write-Host "All cross-language outputs match. Build artifacts: $buildDir"
} finally {
    $env:PATH = $originalPath
    Pop-Location
}
