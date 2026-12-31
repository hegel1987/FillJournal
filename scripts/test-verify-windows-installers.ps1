<#
.SYNOPSIS
    Behavioral regression tests for scripts/verify-windows-installers.ps1.
    Uses disposable temporary directories and sentinel files (including
    pre-existing SHA256SUMS.txt and installer-named files) to prove that
    pre-existing files, directories, and registry keys are never deleted,
    overwritten, or modified on rejected verification runs.
#>
[CmdletBinding()]
param(
    [switch]$RequireProfileTests
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$verifierScript = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot 'verify-windows-installers.ps1')).Path
$pwshExe = (Get-Process -Id $PID).Path
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

function Invoke-VerifierSubprocess {
    param(
        [Parameter(Mandatory = $true)][string]$BundleDir,
        [Parameter(Mandatory = $true)][string]$OutputDir,
        [string]$ExpectedVersion = '0.1.0'
    )

    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $pwshExe
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    foreach ($arg in @(
        '-NoProfile',
        '-NonInteractive',
        '-File', $verifierScript,
        '-BundleDir', $BundleDir,
        '-OutputDir', $OutputDir,
        '-ExpectedVersion', $ExpectedVersion
    )) {
        [void]$psi.ArgumentList.Add($arg)
    }

    $proc = [System.Diagnostics.Process]::new()
    $proc.StartInfo = $psi
    [void]$proc.Start()
    $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
    $stderrTask = $proc.StandardError.ReadToEndAsync()
    if (-not $proc.WaitForExit(60000)) {
        $proc.Kill($true)
        throw "Verifier subprocess timed out after 60s"
    }
    $exitCode = $proc.ExitCode
    $stdout = $stdoutTask.GetAwaiter().GetResult()
    $stderr = $stderrTask.GetAwaiter().GetResult()
    $proc.Dispose()

    return [PSCustomObject]@{
        ExitCode = $exitCode
        Stdout   = $stdout
        Stderr   = $stderr
        Combined = ($stdout + "`n" + $stderr).Trim()
    }
}

function Invoke-VerifierWithConcurrentFile {
    param(
        [Parameter(Mandatory = $true)][string]$BundleDir,
        [Parameter(Mandatory = $true)][string]$OutputDir,
        [Parameter(Mandatory = $true)][string]$InjectFileName,
        [Parameter(Mandatory = $true)][string]$InjectContent,
        [string]$ExpectedVersion = '0.1.0'
    )

    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $pwshExe
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $psi.Environment['FJ_TEST_VERIFIER'] = $verifierScript
    $psi.Environment['FJ_TEST_BUNDLE_DIR'] = $BundleDir
    $psi.Environment['FJ_TEST_OUTPUT_DIR'] = $OutputDir
    $psi.Environment['FJ_TEST_VERSION'] = $ExpectedVersion
    $psi.Environment['FJ_TEST_INJECT_NAME'] = $InjectFileName
    $psi.Environment['FJ_TEST_INJECT_CONTENT'] = $InjectContent

    $cmd = @'
$ErrorActionPreference = 'Stop'
$utf8 = [System.Text.UTF8Encoding]::new($false)
$hook = {
    param([string]$ResolvedDir)
    $target = Join-Path $ResolvedDir $env:FJ_TEST_INJECT_NAME
    [System.IO.File]::WriteAllText($target, $env:FJ_TEST_INJECT_CONTENT, $utf8)
}
& $env:FJ_TEST_VERIFIER `
    -BundleDir $env:FJ_TEST_BUNDLE_DIR `
    -OutputDir $env:FJ_TEST_OUTPUT_DIR `
    -ExpectedVersion $env:FJ_TEST_VERSION `
    -AfterOutputDirInitialized $hook
'@
    foreach ($arg in @('-NoProfile', '-NonInteractive', '-Command', $cmd)) {
        [void]$psi.ArgumentList.Add($arg)
    }

    $proc = [System.Diagnostics.Process]::new()
    $proc.StartInfo = $psi
    [void]$proc.Start()
    $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
    $stderrTask = $proc.StandardError.ReadToEndAsync()
    if (-not $proc.WaitForExit(60000)) {
        $proc.Kill($true)
        throw "Verifier concurrent-file subprocess timed out after 60s"
    }
    $exitCode = $proc.ExitCode
    $stdout = $stdoutTask.GetAwaiter().GetResult()
    $stderr = $stderrTask.GetAwaiter().GetResult()
    $proc.Dispose()

    return [PSCustomObject]@{
        ExitCode = $exitCode
        Stdout   = $stdout
        Stderr   = $stderr
        Combined = ($stdout + "`n" + $stderr).Trim()
    }
}

function Assert-ExactFileContent {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$ExpectedText
    )
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Expected sentinel file to survive intact, but it is missing: $Path"
    }
    $actual = [System.IO.File]::ReadAllText($Path, $utf8NoBom)
    if ($actual -cne $ExpectedText) {
        throw "Sentinel file content changed at '$Path': expected '$ExpectedText', got '$actual'"
    }
}

function Assert-ExactChildNames {
    param(
        [Parameter(Mandatory = $true)][string]$Directory,
        [Parameter(Mandatory = $true)][string[]]$ExpectedNames
    )
    $actual = @(Get-ChildItem -LiteralPath $Directory -Force | Select-Object -ExpandProperty Name | Sort-Object)
    $expectedSorted = @($ExpectedNames | Sort-Object)
    if (($actual -join '|') -cne ($expectedSorted -join '|')) {
        throw "Unexpected directory contents in '$Directory': expected [$($expectedSorted -join ', ')], got [$($actual -join ', ')]"
    }
}

$tempBase = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
$testRoot = Join-Path $tempBase ("fj-verifier-tests-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $testRoot -Force | Out-Null
$junctionsToRemove = [System.Collections.Generic.List[string]]::new()

try {
    # Prepare disposable fake bundle directories (never executed as real installers).
    $fakeBundleDir = Join-Path $testRoot 'fake-bundle'
    New-Item -ItemType Directory -Path (Join-Path $fakeBundleDir 'nsis') -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $fakeBundleDir 'msi') -Force | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $fakeBundleDir 'nsis\FillJournal_0.1.0_x64-setup.exe'), 'dummy-nsis-payload', $utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $fakeBundleDir 'msi\FillJournal_0.1.0_x64_en-US.msi'), 'dummy-msi-payload', $utf8NoBom)

    $emptyBundleDir = Join-Path $testRoot 'empty-bundle'
    New-Item -ItemType Directory -Path (Join-Path $emptyBundleDir 'nsis') -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $emptyBundleDir 'msi') -Force | Out-Null

    Write-Host "=== Behavioral Tests: scripts/verify-windows-installers.ps1 ==="

    # Case 1: Pre-existing SHA256SUMS.txt in OutputDir must cause rejection and survive byte-for-byte unchanged.
    $case1Out = Join-Path $testRoot 'case1-preexisting-sha256sums'
    New-Item -ItemType Directory -Path $case1Out -Force | Out-Null
    $case1SentinelPath = Join-Path $case1Out 'SHA256SUMS.txt'
    $case1SentinelText = "deadbeef  preexisting-sentinel-entry`n"
    [System.IO.File]::WriteAllText($case1SentinelPath, $case1SentinelText, $utf8NoBom)

    $r1 = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir $case1Out
    if ($r1.ExitCode -eq 0 -or $r1.Combined -notmatch 'non-empty OutputDir') {
        throw "Case 1 failed: expected non-empty OutputDir rejection, got exit=$($r1.ExitCode) output=$($r1.Combined)"
    }
    Assert-ExactChildNames -Directory $case1Out -ExpectedNames @('SHA256SUMS.txt')
    Assert-ExactFileContent -Path $case1SentinelPath -ExpectedText $case1SentinelText
    Write-Host "  [PASS] Case 1: Pre-existing SHA256SUMS.txt rejected and preserved unchanged"

    # Case 2: Pre-existing installer-named and log-named sentinel files in OutputDir must survive unchanged.
    $case2Out = Join-Path $testRoot 'case2-preexisting-artifact-names'
    New-Item -ItemType Directory -Path $case2Out -Force | Out-Null
    $case2Sentinels = @{
        'FillJournal_0.1.0_x64-setup.exe'     = 'sentinel-nsis-do-not-delete'
        'FillJournal_0.1.0_x64_en-US.msi'     = 'sentinel-msi-do-not-delete'
        'SHA256SUMS.txt'                      = 'sentinel-sums-do-not-delete'
        'windows-installer-startup-test.log'  = 'sentinel-log-do-not-overwrite'
    }
    foreach ($kv in $case2Sentinels.GetEnumerator()) {
        [System.IO.File]::WriteAllText((Join-Path $case2Out $kv.Key), $kv.Value, $utf8NoBom)
    }

    $r2 = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir $case2Out
    if ($r2.ExitCode -eq 0 -or $r2.Combined -notmatch 'non-empty OutputDir') {
        throw "Case 2 failed: expected non-empty OutputDir rejection, got exit=$($r2.ExitCode) output=$($r2.Combined)"
    }
    Assert-ExactChildNames -Directory $case2Out -ExpectedNames @($case2Sentinels.Keys)
    foreach ($kv in $case2Sentinels.GetEnumerator()) {
        Assert-ExactFileContent -Path (Join-Path $case2Out $kv.Key) -ExpectedText $kv.Value
    }
    Write-Host "  [PASS] Case 2: Pre-existing installer/checksum/log sentinel files rejected and preserved unchanged"

    # Case 3: Pre-existing unrelated file and nested subdirectory in OutputDir survive unchanged.
    $case3Out = Join-Path $testRoot 'case3-unrelated-and-subdir'
    $case3Sub = Join-Path $case3Out 'keep-dir'
    New-Item -ItemType Directory -Path $case3Sub -Force | Out-Null
    $case3File = Join-Path $case3Out 'user-notes.txt'
    $case3Nested = Join-Path $case3Sub 'nested.txt'
    [System.IO.File]::WriteAllText($case3File, 'keep-user-notes', $utf8NoBom)
    [System.IO.File]::WriteAllText($case3Nested, 'keep-nested-notes', $utf8NoBom)

    $r3 = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir $case3Out
    if ($r3.ExitCode -eq 0 -or $r3.Combined -notmatch 'non-empty OutputDir') {
        throw "Case 3 failed: expected non-empty OutputDir rejection, got exit=$($r3.ExitCode) output=$($r3.Combined)"
    }
    Assert-ExactChildNames -Directory $case3Out -ExpectedNames @('keep-dir', 'user-notes.txt')
    Assert-ExactFileContent -Path $case3File -ExpectedText 'keep-user-notes'
    Assert-ExactFileContent -Path $case3Nested -ExpectedText 'keep-nested-notes'
    Write-Host "  [PASS] Case 3: Pre-existing unrelated file and subdirectory rejected and preserved unchanged"

    # Case 4: OutputDir pointing to an existing regular file is rejected and file survives unchanged.
    $case4File = Join-Path $testRoot 'case4-existing-file.txt'
    [System.IO.File]::WriteAllText($case4File, 'sentinel-regular-file', $utf8NoBom)

    $r4 = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir $case4File
    if ($r4.ExitCode -eq 0 -or $r4.Combined -notmatch 'existing file rather than a directory') {
        throw "Case 4 failed: expected existing-file rejection, got exit=$($r4.ExitCode) output=$($r4.Combined)"
    }
    Assert-ExactFileContent -Path $case4File -ExpectedText 'sentinel-regular-file'
    Write-Host "  [PASS] Case 4: Existing regular file passed as OutputDir rejected and preserved unchanged"

    # Case 5: OutputDir pointing to a directory junction (reparse point) is rejected and target survives unchanged.
    $case5Target = Join-Path $testRoot 'case5-junction-target'
    New-Item -ItemType Directory -Path $case5Target -Force | Out-Null
    $case5Sentinel = Join-Path $case5Target 'target-sentinel.txt'
    [System.IO.File]::WriteAllText($case5Sentinel, 'sentinel-behind-junction', $utf8NoBom)
    $case5Link = Join-Path $testRoot 'case5-junction-link'
    New-Item -ItemType Junction -Path $case5Link -Target $case5Target | Out-Null
    $junctionsToRemove.Add($case5Link)

    $r5 = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir $case5Link
    if ($r5.ExitCode -eq 0 -or $r5.Combined -notmatch 'reparse-point') {
        throw "Case 5 failed: expected reparse-point rejection, got exit=$($r5.ExitCode) output=$($r5.Combined)"
    }
    Assert-ExactChildNames -Directory $case5Target -ExpectedNames @('target-sentinel.txt')
    Assert-ExactFileContent -Path $case5Sentinel -ExpectedText 'sentinel-behind-junction'
    Write-Host "  [PASS] Case 5: Junction/reparse-point OutputDir rejected and target sentinel preserved unchanged"

    # Case 6: Protected directory (UserProfile) passed as OutputDir is rejected immediately.
    $r6 = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir ([Environment]::GetFolderPath('UserProfile'))
    if ($r6.ExitCode -eq 0 -or $r6.Combined -notmatch 'protected system/user directory') {
        throw "Case 6 failed: expected protected-directory rejection, got exit=$($r6.ExitCode) output=$($r6.Combined)"
    }
    Write-Host "  [PASS] Case 6: Protected UserProfile OutputDir rejected"

    # Case 7: Existing empty OutputDir is accepted by Initialize-SafeOutputDirectory.
    $case7Out = Join-Path $testRoot 'case7-existing-empty'
    New-Item -ItemType Directory -Path $case7Out -Force | Out-Null

    $r7 = Invoke-VerifierSubprocess -BundleDir $emptyBundleDir -OutputDir $case7Out
    if ($r7.ExitCode -eq 0 -or $r7.Combined -match 'non-empty OutputDir' -or $r7.Combined -notmatch 'Expected exactly 1 NSIS installer') {
        throw "Case 7 failed: expected existing empty OutputDir to pass directory check and fail at empty bundle check, got exit=$($r7.ExitCode) output=$($r7.Combined)"
    }
    Write-Host "  [PASS] Case 7: Existing empty OutputDir accepted"

    # Case 9c: Concurrent startup log appearing after empty OutputDir is accepted causes finally write to fail without overwriting it.
    $case9cOut = Join-Path $testRoot 'case9c-concurrent-log'
    New-Item -ItemType Directory -Path $case9cOut -Force | Out-Null
    $case9cSentinelText = "concurrent-startup-log-sentinel`n"
    $r9c = Invoke-VerifierWithConcurrentFile `
        -BundleDir $emptyBundleDir `
        -OutputDir $case9cOut `
        -InjectFileName 'windows-installer-startup-test.log' `
        -InjectContent $case9cSentinelText
    if ($r9c.ExitCode -eq 0 -or $r9c.Combined -notmatch 'already exists' -or $r9c.Combined -notmatch 'windows-installer-startup-test\.log') {
        throw "Case 9c failed: expected exclusive-create failure on concurrent windows-installer-startup-test.log, got exit=$($r9c.ExitCode) output=$($r9c.Combined)"
    }
    Assert-ExactChildNames -Directory $case9cOut -ExpectedNames @('windows-installer-startup-test.log')
    Assert-ExactFileContent -Path (Join-Path $case9cOut 'windows-installer-startup-test.log') -ExpectedText $case9cSentinelText
    Write-Host "  [PASS] Case 9c: Concurrent windows-installer-startup-test.log fails exclusive-create write and survives unchanged"

    # Case 8: Pre-existing LocalAppData directory and HKCU:\Software\FillJournal key survive rejected runs unchanged.
    $roamingDir = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'app.filljournal.desktop'
    $localDir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'app.filljournal.desktop'
    $defaultMsiDir = Join-Path $env:ProgramFiles 'FillJournal'
    $hkcuKey = 'HKCU:\Software\FillJournal'
    $hklmKey = 'HKLM:\Software\FillJournal'

    $profileAlreadyDirty = (Test-Path -LiteralPath $roamingDir) -or
        (Test-Path -LiteralPath $localDir) -or
        (Test-Path -LiteralPath $defaultMsiDir) -or
        (Test-Path -LiteralPath $hkcuKey) -or
        (Test-Path -LiteralPath $hklmKey)

    if ($profileAlreadyDirty) {
        if ($RequireProfileTests) {
            throw "Case 8 required a clean profile (-RequireProfileTests), but FillJournal profile state already exists"
        }
        Write-Host "  [SKIP] Case 8: Profile already contains FillJournal state; skipping disposable profile-sentinel tests without touching existing state"
    } else {
        # Case 8a: Pre-existing local app data sentinel survives rejected run unchanged.
        $case8aOut = Join-Path $testRoot 'case8a-out'
        $localSentinel = Join-Path $localDir 'preexisting-local-sentinel.txt'
        New-Item -ItemType Directory -Path $localDir -Force | Out-Null
        try {
            [System.IO.File]::WriteAllText($localSentinel, 'keep-local-appdata-sentinel', $utf8NoBom)
            $r8a = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir $case8aOut
            if ($r8a.ExitCode -eq 0 -or $r8a.Combined -notmatch 'local app data directory already exists') {
                throw "Case 8a failed: expected pre-existing local app data rejection, got exit=$($r8a.ExitCode) output=$($r8a.Combined)"
            }
            Assert-ExactFileContent -Path $localSentinel -ExpectedText 'keep-local-appdata-sentinel'
            if (Test-Path -LiteralPath (Join-Path $case8aOut 'SHA256SUMS.txt')) {
                throw "Case 8a failed: verifier should not stage packages or SHA256SUMS.txt when pre-flight preconditions fail"
            }
            Write-Host "  [PASS] Case 8a: Pre-existing local app data sentinel rejected and preserved unchanged"
        } finally {
            Remove-Item -LiteralPath $localDir -Recurse -Force -ErrorAction SilentlyContinue
        }

        # Case 8b: Pre-existing HKCU:\Software\FillJournal registry sentinel survives rejected run unchanged.
        $case8bOut = Join-Path $testRoot 'case8b-out'
        New-Item -Path $hkcuKey -Force | Out-Null
        try {
            New-ItemProperty -Path $hkcuKey -Name 'PreExistingSentinel' -Value 'keep-registry-sentinel' -PropertyType String -Force | Out-Null
            $r8b = Invoke-VerifierSubprocess -BundleDir $fakeBundleDir -OutputDir $case8bOut
            if ($r8b.ExitCode -eq 0 -or $r8b.Combined -notmatch 'HKCU FillJournal registry key already exists') {
                throw "Case 8b failed: expected pre-existing HKCU registry key rejection, got exit=$($r8b.ExitCode) output=$($r8b.Combined)"
            }
            $val = (Get-ItemProperty -LiteralPath $hkcuKey -Name 'PreExistingSentinel' -ErrorAction Stop).PreExistingSentinel
            if ($val -cne 'keep-registry-sentinel') {
                throw "Case 8b failed: registry sentinel value changed: got '$val'"
            }
            Write-Host "  [PASS] Case 8b: Pre-existing HKCU:\Software\FillJournal sentinel rejected and preserved unchanged"
        } finally {
            Remove-Item -LiteralPath $hkcuKey -Recurse -Force -ErrorAction SilentlyContinue
        }

        # Case 9a: Concurrent installer file appearing after empty OutputDir is accepted fails [IO.File]::Copy(..., $false) and survives unchanged.
        $case9aOut = Join-Path $testRoot 'case9a-concurrent-nsis'
        New-Item -ItemType Directory -Path $case9aOut -Force | Out-Null
        $case9aSentinelText = 'concurrent-nsis-sentinel-bytes'
        $r9a = Invoke-VerifierWithConcurrentFile `
            -BundleDir $fakeBundleDir `
            -OutputDir $case9aOut `
            -InjectFileName 'FillJournal_0.1.0_x64-setup.exe' `
            -InjectContent $case9aSentinelText
        if ($r9a.ExitCode -eq 0 -or $r9a.Combined -notmatch 'already exists') {
            throw "Case 9a failed: expected exclusive copy failure on concurrent installer file, got exit=$($r9a.ExitCode) output=$($r9a.Combined)"
        }
        Assert-ExactFileContent -Path (Join-Path $case9aOut 'FillJournal_0.1.0_x64-setup.exe') -ExpectedText $case9aSentinelText
        if (Test-Path -LiteralPath (Join-Path $case9aOut 'SHA256SUMS.txt')) {
            throw "Case 9a failed: SHA256SUMS.txt should not have been written after copy collision"
        }
        Write-Host "  [PASS] Case 9a: Concurrent installer destination file fails exclusive copy and survives unchanged"

        # Case 9b: Concurrent SHA256SUMS.txt appearing after empty OutputDir is accepted fails CreateNew and survives unchanged.
        $case9bOut = Join-Path $testRoot 'case9b-concurrent-sha256sums'
        New-Item -ItemType Directory -Path $case9bOut -Force | Out-Null
        $case9bSentinelText = "concurrent-sha256sums-sentinel`n"
        $r9b = Invoke-VerifierWithConcurrentFile `
            -BundleDir $fakeBundleDir `
            -OutputDir $case9bOut `
            -InjectFileName 'SHA256SUMS.txt' `
            -InjectContent $case9bSentinelText
        if ($r9b.ExitCode -eq 0 -or $r9b.Combined -notmatch 'already exists') {
            throw "Case 9b failed: expected exclusive-create failure on concurrent SHA256SUMS.txt, got exit=$($r9b.ExitCode) output=$($r9b.Combined)"
        }
        Assert-ExactFileContent -Path (Join-Path $case9bOut 'SHA256SUMS.txt') -ExpectedText $case9bSentinelText
        Write-Host "  [PASS] Case 9b: Concurrent SHA256SUMS.txt fails exclusive-create write and survives unchanged"
    }

    # Case 10: Database verification rejects user data even with PYTHONOPTIMIZE=1 (and accepts clean empty DB).
    $pyCmd = Get-Command python -ErrorAction SilentlyContinue
    if (-not $pyCmd) { $pyCmd = Get-Command python3 -ErrorAction SilentlyContinue }
    if (-not $pyCmd) {
        throw "Case 10 requires host Python with sqlite3 support"
    }
    $hostPython = $pyCmd.Source

    $createTestDbPy = @'
import sqlite3
import sys

db_path = sys.argv[1]
insert_user_row = sys.argv[2] == "1"

conn = sqlite3.connect(db_path)
try:
    conn.execute("PRAGMA application_id = 1179275854;")
    conn.execute("PRAGMA user_version = 4;")
    conn.execute("PRAGMA journal_mode = WAL;")
    conn.execute("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY);")
    conn.executemany("INSERT INTO schema_migrations (version) VALUES (?);", [(1,), (2,), (3,), (4,)])
    for table in [
        "accounts",
        "instruments",
        "fills",
        "trade_risks",
        "trades",
        "trade_legs",
        "positions",
        "import_mappings",
        "import_batches",
        "import_batch_accounts",
        "tags",
        "trade_tags",
        "trade_notes",
    ]:
        conn.execute(f'CREATE TABLE "{table}" (id TEXT PRIMARY KEY);')
    if insert_user_row:
        conn.execute("INSERT INTO accounts (id) VALUES ('DEMO-SYNTHETIC-LEAK');")
    conn.commit()
finally:
    conn.close()
'@
    $createDbScript = Join-Path $testRoot 'create_test_db.py'
    [System.IO.File]::WriteAllText($createDbScript, $createTestDbPy, $utf8NoBom)

    function Invoke-DbVerifierUnderOptimize {
        param(
            [Parameter(Mandatory = $true)][string]$AppDataDir,
            [Parameter(Mandatory = $true)][string]$DbPath,
            [Parameter(Mandatory = $true)][string]$ScratchDir
        )
        $psi = [System.Diagnostics.ProcessStartInfo]::new()
        $psi.FileName = $pwshExe
        $psi.UseShellExecute = $false
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $psi.CreateNoWindow = $true
        $psi.Environment['PYTHONOPTIMIZE'] = '1'
        $psi.Environment['FJ_TEST_VERIFIER'] = $verifierScript
        $psi.Environment['FJ_TEST_DB_PATH'] = $DbPath
        $psi.Environment['FJ_TEST_APPDATA_DIR'] = $AppDataDir
        $psi.Environment['FJ_TEST_PYTHON'] = $hostPython
        $psi.Environment['FJ_TEST_SCRATCH'] = $ScratchDir

        $cmd = @'
$ErrorActionPreference = 'Stop'
. $env:FJ_TEST_VERIFIER
Verify-CreatedDatabaseReadOnly `
    -DbPath $env:FJ_TEST_DB_PATH `
    -AppDataDir $env:FJ_TEST_APPDATA_DIR `
    -VerifierPythonPath $env:FJ_TEST_PYTHON `
    -ScratchDir $env:FJ_TEST_SCRATCH `
    -PackageKind 'TEST'
'@
        foreach ($arg in @('-NoProfile', '-NonInteractive', '-Command', $cmd)) {
            [void]$psi.ArgumentList.Add($arg)
        }
        $proc = [System.Diagnostics.Process]::new()
        $proc.StartInfo = $psi
        [void]$proc.Start()
        $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
        $stderrTask = $proc.StandardError.ReadToEndAsync()
        if (-not $proc.WaitForExit(60000)) {
            $proc.Kill($true)
            throw "Database verifier subprocess timed out after 60s"
        }
        $exitCode = $proc.ExitCode
        $stdout = $stdoutTask.GetAwaiter().GetResult()
        $stderr = $stderrTask.GetAwaiter().GetResult()
        $proc.Dispose()
        return [PSCustomObject]@{
            ExitCode = $exitCode
            Stdout   = $stdout
            Stderr   = $stderr
            Combined = ($stdout + "`n" + $stderr).Trim()
        }
    }

    # Case 10a: Database containing user data must be rejected under PYTHONOPTIMIZE=1.
    $case10aAppData = Join-Path $testRoot 'case10a-appdata'
    $case10aScratch = Join-Path $testRoot 'case10a-scratch'
    New-Item -ItemType Directory -Path $case10aAppData -Force | Out-Null
    New-Item -ItemType Directory -Path $case10aScratch -Force | Out-Null
    $case10aDb = Join-Path $case10aAppData 'filljournal.sqlite3'
    & $hostPython $createDbScript $case10aDb '1'
    if ($LASTEXITCODE -ne 0) {
        throw "Case 10a setup failed to create temporary SQLite database"
    }
    $r10a = Invoke-DbVerifierUnderOptimize -AppDataDir $case10aAppData -DbPath $case10aDb -ScratchDir $case10aScratch
    if ($r10a.ExitCode -eq 0 -or $r10a.Combined -notmatch 'Expected empty user tables on clean start' -or $r10a.Combined -notmatch 'accounts') {
        throw "Case 10a failed: database containing user data must be rejected under PYTHONOPTIMIZE=1, got exit=$($r10a.ExitCode) output=$($r10a.Combined)"
    }
    Write-Host "  [PASS] Case 10a: Database containing user data rejected under PYTHONOPTIMIZE=1"

    # Case 10b: Positive control — valid empty FillJournal database passes under PYTHONOPTIMIZE=1.
    $case10bAppData = Join-Path $testRoot 'case10b-appdata'
    $case10bScratch = Join-Path $testRoot 'case10b-scratch'
    New-Item -ItemType Directory -Path $case10bAppData -Force | Out-Null
    New-Item -ItemType Directory -Path $case10bScratch -Force | Out-Null
    $case10bDb = Join-Path $case10bAppData 'filljournal.sqlite3'
    & $hostPython $createDbScript $case10bDb '0'
    if ($LASTEXITCODE -ne 0) {
        throw "Case 10b setup failed to create temporary SQLite database"
    }
    $r10b = Invoke-DbVerifierUnderOptimize -AppDataDir $case10bAppData -DbPath $case10bDb -ScratchDir $case10bScratch
    if ($r10b.ExitCode -ne 0) {
        throw "Case 10b failed: valid empty FillJournal database should pass under PYTHONOPTIMIZE=1, got exit=$($r10b.ExitCode) output=$($r10b.Combined)"
    }
    Write-Host "  [PASS] Case 10b: Clean empty FillJournal database accepted under PYTHONOPTIMIZE=1"

    # Case 11: Hidden file inside installed package directory must be detected and rejected by Assert-CleanInstalledTree.
    $case11InstallDir = Join-Path $testRoot 'case11-hidden-file'
    New-Item -ItemType Directory -Path $case11InstallDir -Force | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $case11InstallDir 'filljournal.exe'), 'dummy-exe', $utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $case11InstallDir 'LICENSE'), 'Apache License', $utf8NoBom)
    [System.IO.File]::WriteAllText((Join-Path $case11InstallDir 'NOTICE'), 'FillJournal', $utf8NoBom)
    $case11Hidden = Join-Path $case11InstallDir '.hidden-user.sqlite3'
    [System.IO.File]::WriteAllText($case11Hidden, 'hidden-user-data', $utf8NoBom)
    [System.IO.File]::SetAttributes($case11Hidden, ([System.IO.File]::GetAttributes($case11Hidden) -bor [System.IO.FileAttributes]::Hidden))

    $psi11 = [System.Diagnostics.ProcessStartInfo]::new()
    $psi11.FileName = $pwshExe
    $psi11.UseShellExecute = $false
    $psi11.RedirectStandardOutput = $true
    $psi11.RedirectStandardError = $true
    $psi11.CreateNoWindow = $true
    $psi11.Environment['FJ_TEST_VERIFIER'] = $verifierScript
    $psi11.Environment['FJ_TEST_INSTALL_DIR'] = $case11InstallDir
    $cmd11 = @'
$ErrorActionPreference = 'Stop'
. $env:FJ_TEST_VERIFIER
Assert-CleanInstalledTree -InstallDir $env:FJ_TEST_INSTALL_DIR -PackageKind 'TEST'
'@
    foreach ($arg in @('-NoProfile', '-NonInteractive', '-Command', $cmd11)) {
        [void]$psi11.ArgumentList.Add($arg)
    }
    $proc11 = [System.Diagnostics.Process]::new()
    $proc11.StartInfo = $psi11
    [void]$proc11.Start()
    $stdout11 = $proc11.StandardOutput.ReadToEndAsync()
    $stderr11 = $proc11.StandardError.ReadToEndAsync()
    if (-not $proc11.WaitForExit(60000)) {
        $proc11.Kill($true)
        throw "Hidden-file test subprocess timed out after 60s"
    }
    $exit11 = $proc11.ExitCode
    $combined11 = ($stdout11.GetAwaiter().GetResult() + "`n" + $stderr11.GetAwaiter().GetResult()).Trim()
    $proc11.Dispose()
    if ($exit11 -eq 0 -or $combined11 -notmatch '\.hidden-user\.sqlite3') {
        throw "Case 11 failed: hidden file in installed tree must be rejected, got exit=$exit11 output=$combined11"
    }
    Write-Host "  [PASS] Case 11: Hidden file in installed package directory detected and rejected"

    Write-Host "BEHAVIORAL VERIFIER SAFETY TESTS: PASS"
} finally {
    foreach ($junc in $junctionsToRemove) {
        if (Test-Path -LiteralPath $junc) {
            [System.IO.Directory]::Delete($junc)
        }
    }
    Remove-Item -LiteralPath $testRoot -Recurse -Force -ErrorAction SilentlyContinue
}
