<#
.SYNOPSIS
    Stages built FillJournal Windows installers, generates and verifies SHA-256
    checksums, inspects package contents, and runs clean-environment installer
    and startup verification tests without Python or Node.js on PATH.
#>
[CmdletBinding()]
param(
    [string]$BundleDir = "target/release/bundle",
    [string]$OutputDir = "target/release/release-artifacts",
    [string]$ExpectedVersion = "0.1.0",
    [int]$StartupWaitSeconds = 60,
    [int]$KeepAliveSeconds = 5,
    [scriptblock]$AfterOutputDirInitialized = $null
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$script:LogLines = [System.Collections.Generic.List[string]]::new()
$script:CreatedDirs = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
$script:CreatedRegistryKeys = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
$script:OutputDirReady = $false

function Format-SanitizedText {
    param([AllowEmptyString()][string]$Text)
    if ($null -eq $Text) {
        return ''
    }
    $result = $Text
    if ($env:USERPROFILE) {
        $result = [regex]::Replace($result, [regex]::Escape($env:USERPROFILE), '<USERPROFILE>', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
    }
    if ($env:USERNAME) {
        $result = [regex]::Replace($result, "(?<=[\\/: ])" + [regex]::Escape($env:USERNAME) + "(?=[\\/: ]|$)", '<USER>', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
    }
    if ($env:COMPUTERNAME) {
        $result = [regex]::Replace($result, "\b" + [regex]::Escape($env:COMPUTERNAME) + "\b", '<HOST>', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
    }
    return $result
}

function Write-Log {
    param([AllowEmptyString()][string]$Message = '')
    $sanitized = Format-SanitizedText -Text $Message
    $script:LogLines.Add($sanitized)
    Write-Host $sanitized
}

function Write-Utf8NoBomLf {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][AllowEmptyString()][AllowEmptyCollection()][string[]]$Lines
    )
    $content = ($Lines -join "`n") + "`n"
    $utf8NoBom = [System.Text.UTF8Encoding]::new($false)
    $bytes = $utf8NoBom.GetBytes($content)
    $stream = [System.IO.File]::Open(
        $Path,
        [System.IO.FileMode]::CreateNew,
        [System.IO.FileAccess]::Write,
        [System.IO.FileShare]::None
    )
    try {
        $stream.Write($bytes, 0, $bytes.Length)
        $stream.Flush()
    } finally {
        $stream.Dispose()
    }
}

function Invoke-ProcessCleanEnv {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [string]$Arguments = '',
        [Parameter(Mandatory = $true)][string]$WorkingDirectory,
        [Parameter(Mandatory = $true)][string]$CleanPath
    )

    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $FilePath
    $psi.Arguments = $Arguments
    $psi.WorkingDirectory = $WorkingDirectory
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true

    $psi.Environment['PATH'] = $CleanPath
    $removePrefixes = @('PYTHON', 'NODE', 'NPM', 'NPX', 'NVM', 'CARGO', 'RUST', 'VIRTUAL_ENV', 'CONDA', 'PYENV', 'PIP')
    $keysToRemove = [System.Collections.Generic.List[string]]::new()
    foreach ($key in $psi.Environment.Keys) {
        foreach ($prefix in $removePrefixes) {
            if ($key.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)) {
                $keysToRemove.Add($key)
                break
            }
        }
    }
    foreach ($key in $keysToRemove) {
        [void]$psi.Environment.Remove($key)
    }

    $proc = [System.Diagnostics.Process]::new()
    $proc.StartInfo = $psi
    [void]$proc.Start()
    $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
    $stderrTask = $proc.StandardError.ReadToEndAsync()

    return [PSCustomObject]@{
        Process    = $proc
        StdoutTask = $stdoutTask
        StderrTask = $stderrTask
    }
}

function Get-PeImportDlls {
    param([Parameter(Mandatory = $true)][string]$ExePath)

    $bytes = [System.IO.File]::ReadAllBytes($ExePath)
    if ($bytes.Length -lt 0x40 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "Not a valid MZ executable: $ExePath"
    }

    $peOffset = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOffset -lt 0 -or ($peOffset + 24) -gt $bytes.Length) {
        throw "Invalid PE header offset in $ExePath"
    }
    if ($bytes[$peOffset] -ne 0x50 -or $bytes[$peOffset + 1] -ne 0x45 -or $bytes[$peOffset + 2] -ne 0 -or $bytes[$peOffset + 3] -ne 0) {
        throw "Missing PE signature in $ExePath"
    }

    $numSections = [BitConverter]::ToUInt16($bytes, $peOffset + 6)
    $sizeOfOptionalHeader = [BitConverter]::ToUInt16($bytes, $peOffset + 20)
    $optOffset = $peOffset + 24
    $magic = [BitConverter]::ToUInt16($bytes, $optOffset)

    if ($magic -eq 0x20B) {
        $dataDirOffset = $optOffset + 112
    } elseif ($magic -eq 0x10B) {
        $dataDirOffset = $optOffset + 96
    } else {
        throw ("Unsupported PE optional header magic: 0x{0:X}" -f $magic)
    }

    $importRva = [BitConverter]::ToUInt32($bytes, $dataDirOffset + 8)
    $importSize = [BitConverter]::ToUInt32($bytes, $dataDirOffset + 12)
    if ($importRva -eq 0 -or $importSize -eq 0) {
        return @()
    }

    $sections = [System.Collections.Generic.List[object]]::new()
    $secBase = $optOffset + $sizeOfOptionalHeader
    for ($i = 0; $i -lt $numSections; $i++) {
        $sOff = $secBase + ($i * 40)
        $virtSize = [BitConverter]::ToUInt32($bytes, $sOff + 8)
        $virtAddr = [BitConverter]::ToUInt32($bytes, $sOff + 12)
        $rawSize = [BitConverter]::ToUInt32($bytes, $sOff + 16)
        $rawPtr = [BitConverter]::ToUInt32($bytes, $sOff + 20)
        $span = [Math]::Max([uint64]$virtSize, [uint64]$rawSize)
        $sections.Add([PSCustomObject]@{
            VirtualAddress = [uint64]$virtAddr
            Span           = $span
            PointerToRaw   = [uint64]$rawPtr
        })
    }

    $rvaToOffset = {
        param([uint64]$Rva)
        foreach ($sec in $sections) {
            if ($Rva -ge $sec.VirtualAddress -and $Rva -lt ($sec.VirtualAddress + $sec.Span)) {
                return [int]($sec.PointerToRaw + ($Rva - $sec.VirtualAddress))
            }
        }
        return -1
    }

    $impOffset = & $rvaToOffset $importRva
    if ($impOffset -lt 0) {
        throw "Could not map PE import table RVA to file offset"
    }

    $dlls = [System.Collections.Generic.SortedSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    $descOffset = $impOffset
    while (($descOffset + 20) -le $bytes.Length) {
        $origFirstThunk = [BitConverter]::ToUInt32($bytes, $descOffset)
        $timeDateStamp = [BitConverter]::ToUInt32($bytes, $descOffset + 4)
        $forwarderChain = [BitConverter]::ToUInt32($bytes, $descOffset + 8)
        $nameRva = [BitConverter]::ToUInt32($bytes, $descOffset + 12)
        $firstThunk = [BitConverter]::ToUInt32($bytes, $descOffset + 16)

        if ($origFirstThunk -eq 0 -and $timeDateStamp -eq 0 -and $forwarderChain -eq 0 -and $nameRva -eq 0 -and $firstThunk -eq 0) {
            break
        }

        if ($nameRva -ne 0) {
            $nameOffset = & $rvaToOffset $nameRva
            if ($nameOffset -ge 0) {
                $endOffset = $nameOffset
                while ($endOffset -lt $bytes.Length -and $bytes[$endOffset] -ne 0) {
                    $endOffset++
                }
                $dllName = [System.Text.Encoding]::ASCII.GetString($bytes, $nameOffset, $endOffset - $nameOffset)
                if ($dllName) {
                    [void]$dlls.Add($dllName)
                }
            }
        }
        $descOffset += 20
    }

    return @($dlls)
}

function Assert-CleanInstalledTree {
    param(
        [Parameter(Mandatory = $true)][string]$InstallDir,
        [Parameter(Mandatory = $true)][string]$PackageKind
    )

    if (-not (Test-Path -LiteralPath $InstallDir -PathType Container)) {
        throw "$PackageKind install directory does not exist: $InstallDir"
    }

    $files = @(Get-ChildItem -LiteralPath $InstallDir -Recurse -File -Force | Sort-Object FullName)
    if ($files.Count -eq 0) {
        throw "$PackageKind install directory is empty: $InstallDir"
    }

    Write-Log "[$PackageKind] Installed files ($($files.Count)):"
    $allowedLowerNames = @('filljournal.exe', 'license', 'notice', 'uninstall.exe', 'uninstall filljournal.lnk', 'webview2loader.dll')
    $forbiddenExtensions = @('.sqlite', '.sqlite3', '.db', '.db-wal', '.db-shm', '.sqlite-wal', '.sqlite-shm', '.sqlite3-wal', '.sqlite3-shm', '.duckdb', '.csv', '.tsv', '.env', '.bak', '.log')

    $foundExe = $null
    $foundLicense = $false
    $foundNotice = $false

    foreach ($file in $files) {
        $rel = [System.IO.Path]::GetRelativePath($InstallDir, $file.FullName).Replace('\', '/')
        Write-Log ("  - {0} ({1} bytes)" -f $rel, $file.Length)

        $lowerRel = $rel.ToLowerInvariant()
        foreach ($ext in $forbiddenExtensions) {
            if ($lowerRel.EndsWith($ext)) {
                throw "[$PackageKind] Forbidden user-data or temporary file bundled in package: $rel"
            }
        }
        if ($lowerRel -match '(python|node\.exe|node\.dll|npm|npx|demo\.sqlite|filljournal\.sqlite)') {
            throw "[$PackageKind] Forbidden runtime or database file found in installed package: $rel"
        }
        if (-not ($allowedLowerNames -contains $lowerRel)) {
            throw "[$PackageKind] Unexpected file in installed package: $rel"
        }

        if ($lowerRel -eq 'filljournal.exe') {
            $foundExe = $file.FullName
        } elseif ($lowerRel -eq 'license') {
            $foundLicense = $true
            $licenseText = Get-Content -LiteralPath $file.FullName -Raw
            if ($licenseText -notmatch 'Apache License') {
                throw "[$PackageKind] Installed LICENSE does not contain Apache License text"
            }
        } elseif ($lowerRel -eq 'notice') {
            $foundNotice = $true
            $noticeText = Get-Content -LiteralPath $file.FullName -Raw
            if ($noticeText -notmatch 'FillJournal') {
                throw "[$PackageKind] Installed NOTICE does not reference FillJournal"
            }
        }
    }

    if (-not $foundExe) {
        throw "[$PackageKind] Main executable filljournal.exe not found in $InstallDir"
    }
    if (-not $foundLicense) {
        throw "[$PackageKind] Apache-2.0 LICENSE file missing from installed package"
    }
    if (-not $foundNotice) {
        throw "[$PackageKind] NOTICE file missing from installed package"
    }

    $imports = @(Get-PeImportDlls -ExePath $foundExe)
    Write-Log ("[$PackageKind] PE imported DLLs ({0}): {1}" -f $imports.Count, ($imports -join ', '))
    foreach ($dll in $imports) {
        if ($dll -match '(?i)(python|node|npm|sqlite3|vcruntime|msvcp)') {
            throw "[$PackageKind] Executable imports forbidden external runtime DLL: $dll"
        }
    }
    Write-Log "[$PackageKind] Package hygiene & native-runtime import check: PASS (zero user data, zero Python/Node/external SQLite/dynamic VC++ DLL imports)"

    return $foundExe
}

function Verify-CreatedDatabaseReadOnly {
    param(
        [Parameter(Mandatory = $true)][string]$DbPath,
        [Parameter(Mandatory = $true)][string]$AppDataDir,
        [Parameter(Mandatory = $true)][string]$VerifierPythonPath,
        [Parameter(Mandatory = $true)][string]$ScratchDir,
        [Parameter(Mandatory = $true)][string]$PackageKind
    )

    if (-not (Test-Path -LiteralPath $DbPath -PathType Leaf)) {
        throw "[$PackageKind] Expected SQLite database was not created at $DbPath"
    }

    $demoDir = Join-Path $AppDataDir 'demo'
    if (Test-Path -LiteralPath $demoDir) {
        throw "[$PackageKind] Unexpected demo directory created on clean first launch: $demoDir"
    }

    # Verify SQLite magic header directly before invoking read-only SQLite verifier.
    $headerBytes = [byte[]]::new(16)
    $fs = [System.IO.File]::OpenRead($DbPath)
    try {
        $read = $fs.Read($headerBytes, 0, 16)
        if ($read -ne 16) {
            throw "[$PackageKind] Created database file is smaller than 16 bytes"
        }
    } finally {
        $fs.Dispose()
    }
    $magic = [System.Text.Encoding]::ASCII.GetString($headerBytes, 0, 15)
    if ($magic -ne 'SQLite format 3' -or $headerBytes[15] -ne 0) {
        throw "[$PackageKind] Created file does not have a valid SQLite format 3 header"
    }

    $inspectDir = Join-Path $ScratchDir ("db-inspect-$PackageKind-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
    New-Item -ItemType Directory -Path $inspectDir -Force | Out-Null
    try {
        [System.IO.File]::Copy($DbPath, (Join-Path $inspectDir 'filljournal.sqlite3'), $false)
        foreach ($suffix in @('-wal', '-shm')) {
            $sidecar = $DbPath + $suffix
            if (Test-Path -LiteralPath $sidecar -PathType Leaf) {
                [System.IO.File]::Copy($sidecar, (Join-Path $inspectDir ('filljournal.sqlite3' + $suffix)), $false)
            }
        }

        $pyScript = @'
import json
import sqlite3
import sys

db_file = sys.argv[1]
conn = sqlite3.connect(db_file)
try:
    app_id = conn.execute("PRAGMA application_id;").fetchone()[0]
    user_version = conn.execute("PRAGMA user_version;").fetchone()[0]
    journal_mode = conn.execute("PRAGMA journal_mode;").fetchone()[0]
    integrity = [row[0] for row in conn.execute("PRAGMA integrity_check;").fetchall()]
    fk_errors = conn.execute("PRAGMA foreign_key_check;").fetchall()
    migrations = [row[0] for row in conn.execute("SELECT version FROM schema_migrations ORDER BY version;").fetchall()]

    user_tables = [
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
    ]
    row_counts = {}
    for table in user_tables:
        row_counts[table] = conn.execute(f'SELECT COUNT(*) FROM "{table}";').fetchone()[0]

    summary = {
        "application_id": app_id,
        "application_id_hex": f"0x{app_id:08X}",
        "user_version": user_version,
        "journal_mode": journal_mode,
        "integrity_check": integrity,
        "foreign_key_errors": len(fk_errors),
        "schema_migrations": migrations,
        "user_table_row_counts": row_counts,
    }
    print(json.dumps(summary, sort_keys=True))

    if app_id != 0x464A524E:
        raise RuntimeError(f"Unexpected application_id: {app_id}")
    if user_version != 4:
        raise RuntimeError(f"Unexpected user_version: {user_version}")
    if str(journal_mode).lower() != "wal":
        raise RuntimeError(f"Unexpected journal_mode: {journal_mode}")
    if integrity != ["ok"]:
        raise RuntimeError(f"Integrity check failed: {integrity}")
    if len(fk_errors) != 0:
        raise RuntimeError(f"Foreign key errors: {fk_errors}")
    if migrations != [1, 2, 3, 4]:
        raise RuntimeError(f"Unexpected schema_migrations: {migrations}")
    non_empty = {k: v for k, v in row_counts.items() if v != 0}
    if non_empty:
        raise RuntimeError(f"Expected empty user tables on clean start, found: {non_empty}")
finally:
    conn.close()
'@
        $inspectDb = Join-Path $inspectDir 'filljournal.sqlite3'
        $pyFile = Join-Path $inspectDir 'verify_db.py'
        Write-Utf8NoBomLf -Path $pyFile -Lines ($pyScript -split "`r?`n")
        $pyOutput = & $VerifierPythonPath $pyFile $inspectDb 2>&1
        if ($LASTEXITCODE -ne 0) {
            throw "[$PackageKind] SQLite verification failed (exit $LASTEXITCODE): $($pyOutput -join "`n")"
        }
        Write-Log "[$PackageKind] SQLite database verification (host verifier post-exit): $($pyOutput -join ' ')"
    } finally {
        Remove-Item -LiteralPath $inspectDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

function Test-CleanAppStartup {
    param(
        [Parameter(Mandatory = $true)][string]$ExePath,
        [Parameter(Mandatory = $true)][string]$InstallDir,
        [Parameter(Mandatory = $true)][string]$CleanPath,
        [Parameter(Mandatory = $true)][string]$VerifierPythonPath,
        [Parameter(Mandatory = $true)][string]$ScratchDir,
        [Parameter(Mandatory = $true)][string]$PackageKind
    )

    $roamingAppData = [Environment]::GetFolderPath('ApplicationData')
    $localAppData = [Environment]::GetFolderPath('LocalApplicationData')
    $appDataDir = Join-Path $roamingAppData 'app.filljournal.desktop'
    $localAppDir = Join-Path $localAppData 'app.filljournal.desktop'
    $dbPath = Join-Path $appDataDir 'filljournal.sqlite3'

    if (Test-Path -LiteralPath $appDataDir) {
        throw "[$PackageKind] Environment is not clean: roaming app data directory already exists at $appDataDir"
    }
    if (Test-Path -LiteralPath $localAppDir) {
        throw "[$PackageKind] Environment is not clean: local app data directory already exists at $localAppDir"
    }

    $running = @(Get-Process -Name 'filljournal' -ErrorAction SilentlyContinue)
    if ($running.Count -gt 0) {
        throw "[$PackageKind] Unexpected filljournal process already running before launch"
    }

    Write-Log "[$PackageKind] Launching installed executable in clean environment (no Python/Node/Rust on PATH): $ExePath"
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $launch = Invoke-ProcessCleanEnv -FilePath $ExePath -WorkingDirectory $InstallDir -CleanPath $CleanPath
    $proc = $launch.Process

    $dbReady = $false
    $windowObserved = $false
    $windowTitle = ''
    $webviewReady = $false

    try {
        while ($sw.Elapsed.TotalSeconds -lt $StartupWaitSeconds) {
            if ($proc.HasExited) {
                $stdout = $launch.StdoutTask.GetAwaiter().GetResult()
                $stderr = $launch.StderrTask.GetAwaiter().GetResult()
                throw "[$PackageKind] FillJournal exited prematurely during startup (exit code $($proc.ExitCode)). stdout='$stdout' stderr='$stderr'"
            }

            if (Test-Path -LiteralPath $appDataDir) {
                [void]$script:CreatedDirs.Add($appDataDir)
            }
            if (Test-Path -LiteralPath $localAppDir) {
                [void]$script:CreatedDirs.Add($localAppDir)
            }

            if (-not $dbReady -and (Test-Path -LiteralPath $dbPath -PathType Leaf)) {
                $len = (Get-Item -LiteralPath $dbPath).Length
                if ($len -ge 4096) {
                    $dbReady = $true
                    Write-Log "[$PackageKind] Initialized local SQLite database in $([int]$sw.ElapsedMilliseconds)ms ($len bytes)"
                }
            }

            $proc.Refresh()
            if (-not $windowObserved -and $proc.MainWindowHandle -ne [IntPtr]::Zero -and $proc.MainWindowTitle -eq 'FillJournal') {
                $windowObserved = $true
                $windowTitle = $proc.MainWindowTitle
                Write-Log "[$PackageKind] Main window handle observed at $([int]$sw.ElapsedMilliseconds)ms (title='$windowTitle')"
            }

            if (-not $webviewReady -and (Test-Path -LiteralPath (Join-Path $localAppDir 'EBWebView') -PathType Container)) {
                $webviewReady = $true
                Write-Log "[$PackageKind] WebView2 user data directory initialized at $([int]$sw.ElapsedMilliseconds)ms"
            }

            if ($dbReady -and $windowObserved -and $webviewReady) {
                break
            }

            Start-Sleep -Milliseconds 500
        }

        if (Test-Path -LiteralPath $appDataDir) {
            [void]$script:CreatedDirs.Add($appDataDir)
        }
        if (Test-Path -LiteralPath $localAppDir) {
            [void]$script:CreatedDirs.Add($localAppDir)
        }

        if (-not $dbReady) {
            throw "[$PackageKind] Timed out after ${StartupWaitSeconds}s waiting for initial SQLite database creation at $dbPath"
        }
        if (-not $windowObserved) {
            $proc.Refresh()
            throw "[$PackageKind] Timed out after ${StartupWaitSeconds}s without observing main window 'FillJournal' (MainWindowHandle=$($proc.MainWindowHandle), MainWindowTitle='$($proc.MainWindowTitle)')"
        }
        if (-not $webviewReady) {
            throw "[$PackageKind] Timed out after ${StartupWaitSeconds}s without observing WebView2 initialization under $localAppDir"
        }

        Write-Log "[$PackageKind] Running keep-alive stability check for ${KeepAliveSeconds}s..."
        for ($sec = 0; $sec -lt $KeepAliveSeconds; $sec++) {
            Start-Sleep -Seconds 1
            if ($proc.HasExited) {
                $stdout = $launch.StdoutTask.GetAwaiter().GetResult()
                $stderr = $launch.StderrTask.GetAwaiter().GetResult()
                throw "[$PackageKind] FillJournal exited unexpectedly during stability check (exit code $($proc.ExitCode)). stdout='$stdout' stderr='$stderr'"
            }
            $proc.Refresh()
            if ($proc.MainWindowHandle -eq [IntPtr]::Zero) {
                throw "[$PackageKind] Main window handle disappeared during stability check"
            }
        }

        Write-Log ("[$PackageKind] Process healthy after {0:N1}s (PID={1}, windowObserved={2}, windowTitle='{3}', webviewInitialized={4})" -f $sw.Elapsed.TotalSeconds, $proc.Id, $windowObserved, $windowTitle, $webviewReady)

        $sentClose = $proc.CloseMainWindow()
        if (-not $sentClose) {
            throw "[$PackageKind] CloseMainWindow returned false (no responsive top-level window); refusing to pass via force-termination"
        }
        if (-not $proc.WaitForExit(15000)) {
            throw "[$PackageKind] FillJournal did not exit within 15s after CloseMainWindow and had to be force-terminated"
        }
        $exitCode = $proc.ExitCode
        Write-Log "[$PackageKind] Graceful CloseMainWindow shutdown succeeded (exit code $exitCode)"
        if ($exitCode -ne 0) {
            throw "[$PackageKind] Non-zero exit code after graceful close: $exitCode"
        }

        $stdout = ($launch.StdoutTask.GetAwaiter().GetResult()).Trim()
        $stderr = ($launch.StderrTask.GetAwaiter().GetResult()).Trim()
        if ($stdout) {
            Write-Log "[$PackageKind] Captured stdout: $stdout"
        }
        if ($stderr) {
            Write-Log "[$PackageKind] Captured stderr: $stderr"
            throw "[$PackageKind] Unexpected stderr output during clean startup: $stderr"
        }
        Write-Log "[$PackageKind] Captured stdout/stderr: empty (zero runtime errors)"
    } finally {
        if (-not $proc.HasExited) {
            try { $proc.Kill($true) } catch {}
            [void]$proc.WaitForExit(5000)
        }
        if (Test-Path -LiteralPath $appDataDir) {
            [void]$script:CreatedDirs.Add($appDataDir)
        }
        if (Test-Path -LiteralPath $localAppDir) {
            [void]$script:CreatedDirs.Add($localAppDir)
        }
        $proc.Dispose()
    }

    Verify-CreatedDatabaseReadOnly `
        -DbPath $dbPath `
        -AppDataDir $appDataDir `
        -VerifierPythonPath $VerifierPythonPath `
        -ScratchDir $ScratchDir `
        -PackageKind $PackageKind

    Write-Log "[$PackageKind] Clean-environment startup check: PASS"
}

function Initialize-SafeOutputDirectory {
    param(
        [Parameter(Mandatory = $true)][string]$ResolvedOutputDir
    )

    $root = [System.IO.Path]::GetPathRoot($ResolvedOutputDir)
    if ($root -and $ResolvedOutputDir.TrimEnd('\', '/') -eq $root.TrimEnd('\', '/')) {
        throw "Refusing to use filesystem root as OutputDir: $ResolvedOutputDir"
    }
    foreach ($protected in @(
        [Environment]::GetFolderPath('UserProfile'),
        [Environment]::GetFolderPath('Windows'),
        [Environment]::GetFolderPath('ProgramFiles'),
        [Environment]::GetFolderPath('ProgramFilesX86'),
        [Environment]::GetFolderPath('ApplicationData'),
        [Environment]::GetFolderPath('LocalApplicationData')
    )) {
        if ($protected -and $ResolvedOutputDir.TrimEnd('\', '/') -ieq $protected.TrimEnd('\', '/')) {
            throw "Refusing to use protected system/user directory as OutputDir: $ResolvedOutputDir"
        }
    }

    $existingItem = Get-Item -LiteralPath $ResolvedOutputDir -Force -ErrorAction SilentlyContinue
    if ($null -eq $existingItem) {
        New-Item -ItemType Directory -Path $ResolvedOutputDir -Force | Out-Null
        return
    }

    if (($existingItem.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Refusing to write into symlink/reparse-point OutputDir: $ResolvedOutputDir"
    }

    if (-not $existingItem.PSIsContainer) {
        throw "OutputDir points to an existing file rather than a directory: $ResolvedOutputDir"
    }

    $existingEntries = @(Get-ChildItem -LiteralPath $ResolvedOutputDir -Force)
    if ($existingEntries.Count -gt 0) {
        $names = ($existingEntries | Select-Object -First 5 | ForEach-Object { $_.Name }) -join ', '
        throw "Refusing to use non-empty OutputDir '$ResolvedOutputDir' ($($existingEntries.Count) existing entries: $names). Specify a new or empty output directory; pre-existing files are never deleted or overwritten."
    }
}

function Assert-CleanPreconditions {
    param([Parameter(Mandatory = $true)][string]$StageLabel)

    $roamingDir = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'app.filljournal.desktop'
    $localDir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'app.filljournal.desktop'
    $defaultMsiDir = Join-Path $env:ProgramFiles 'FillJournal'

    foreach ($check in @(
        @{ Label = 'roaming app data directory'; Path = $roamingDir },
        @{ Label = 'local app data directory'; Path = $localDir },
        @{ Label = 'default MSI install directory'; Path = $defaultMsiDir },
        @{ Label = 'HKCU FillJournal registry key'; Path = 'HKCU:\Software\FillJournal' },
        @{ Label = 'HKLM FillJournal registry key'; Path = 'HKLM:\Software\FillJournal' }
    )) {
        if (Test-Path -LiteralPath $check.Path) {
            throw "[$StageLabel] Environment is not clean: $($check.Label) already exists at $($check.Path). Refusing to overwrite or delete pre-existing state."
        }
    }

    $running = @(Get-Process -Name 'filljournal' -ErrorAction SilentlyContinue)
    if ($running.Count -gt 0) {
        throw "[$StageLabel] Environment is not clean: filljournal process is already running"
    }
}

function Remove-VerifierCreatedState {
    param(
        [string]$KeepDir = '',
        [switch]$BestEffort
    )

    $dirsSnapshot = @($script:CreatedDirs)
    foreach ($dir in $dirsSnapshot) {
        if ($KeepDir -and ($dir -ieq $KeepDir)) {
            continue
        }
        for ($attempt = 1; $attempt -le 10; $attempt++) {
            if (-not (Test-Path -LiteralPath $dir)) {
                [void]$script:CreatedDirs.Remove($dir)
                break
            }
            try {
                $item = Get-Item -LiteralPath $dir -Force
                if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
                    throw "Refusing to recursively remove reparse point: $dir"
                }
                Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction Stop
                [void]$script:CreatedDirs.Remove($dir)
                break
            } catch {
                if ($attempt -eq 10) {
                    if ($BestEffort) {
                        Write-Log "Best-effort cleanup warning for verifier-created dir '$dir': $($_.Exception.Message)"
                        break
                    }
                    throw
                }
                Start-Sleep -Milliseconds 500
            }
        }
    }

    $keysSnapshot = @($script:CreatedRegistryKeys)
    foreach ($regKey in $keysSnapshot) {
        if (-not (Test-Path -LiteralPath $regKey)) {
            [void]$script:CreatedRegistryKeys.Remove($regKey)
            continue
        }
        try {
            Remove-Item -LiteralPath $regKey -Recurse -Force -ErrorAction Stop
            [void]$script:CreatedRegistryKeys.Remove($regKey)
        } catch {
            if ($BestEffort) {
                Write-Log "Best-effort cleanup warning for verifier-created registry key '$regKey': $($_.Exception.Message)"
            } else {
                throw
            }
        }
    }
}

if ($MyInvocation.InvocationName -eq '.') {
    return
}

$resolvedOutputDir = [System.IO.Path]::GetFullPath($OutputDir)
Initialize-SafeOutputDirectory -ResolvedOutputDir $resolvedOutputDir
$script:OutputDirReady = $true
if ($null -ne $AfterOutputDirInitialized) {
    & $AfterOutputDirInitialized $resolvedOutputDir
}

$resolvedBundleDir = (Resolve-Path -LiteralPath $BundleDir).Path

$scratchBase = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
$scratchDir = Join-Path $scratchBase ("fj-win-verify-" + [guid]::NewGuid().ToString('N').Substring(0, 8))
if (Test-Path -LiteralPath $scratchDir) {
    throw "Unexpected collision creating verifier scratch directory: $scratchDir"
}
New-Item -ItemType Directory -Path $scratchDir -Force | Out-Null
[void]$script:CreatedDirs.Add($scratchDir)

try {
    Write-Log "=== FillJournal v$ExpectedVersion Windows Installer & Clean-Environment Startup Verification ==="
    Write-Log ("OS: {0} (64-bit={1})" -f [System.Environment]::OSVersion.VersionString, [Environment]::Is64BitOperatingSystem)

    # 1. Check WebView2 Runtime availability.
    $wv2Version = $null
    foreach ($regPath in @(
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
        'HKCU:\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    )) {
        if (Test-Path -LiteralPath $regPath) {
            $pv = (Get-ItemProperty -LiteralPath $regPath -Name 'pv' -ErrorAction SilentlyContinue).pv
            if ($pv -and $pv -ne '0.0.0.0') {
                $wv2Version = $pv
                break
            }
        }
    }
    if (-not $wv2Version) {
        throw "Microsoft Edge WebView2 Runtime is not installed on this runner"
    }
    Write-Log "WebView2 Runtime version: $wv2Version"

    # 2. Locate verifier Python (used strictly post-exit for SQLite PRAGMA verification, never in app env).
    $pyCmd = Get-Command python -ErrorAction SilentlyContinue
    if (-not $pyCmd) { $pyCmd = Get-Command python3 -ErrorAction SilentlyContinue }
    if (-not $pyCmd) {
        throw "Host verifier requires Python sqlite3 module to inspect the generated database post-exit"
    }
    $verifierPythonPath = $pyCmd.Source

    # 3. Verify initial machine & user profile have zero pre-existing FillJournal directories or registry keys
    #    before staging any artifacts or invoking any installer.
    Assert-CleanPreconditions -StageLabel 'Pre-flight'
    Write-Log "Initial clean-environment precondition check: PASS (roaming/local app data, default MSI dir, HKCU/HKLM FillJournal keys all absent)"

    # 4. Locate built NSIS and MSI installers and generate SHA256SUMS.txt.
    $nsisBundleDir = Join-Path $resolvedBundleDir 'nsis'
    $msiBundleDir = Join-Path $resolvedBundleDir 'msi'

    $nsisCandidates = @(Get-ChildItem -LiteralPath $nsisBundleDir -Filter '*.exe' -File -Force)
    if ($nsisCandidates.Count -ne 1) {
        throw "Expected exactly 1 NSIS installer under $nsisBundleDir, found $($nsisCandidates.Count)"
    }
    $msiCandidates = @(Get-ChildItem -LiteralPath $msiBundleDir -Filter '*.msi' -File -Force)
    if ($msiCandidates.Count -ne 1) {
        throw "Expected exactly 1 MSI installer under $msiBundleDir, found $($msiCandidates.Count)"
    }

    $stagedPackages = [System.Collections.Generic.List[System.IO.FileInfo]]::new()
    foreach ($pkg in @($nsisCandidates[0], $msiCandidates[0])) {
        if ($pkg.Name -notlike "*${ExpectedVersion}*") {
            throw "Built installer filename does not contain expected version '$ExpectedVersion': $($pkg.Name)"
        }
        $dest = Join-Path $resolvedOutputDir $pkg.Name
        [System.IO.File]::Copy($pkg.FullName, $dest, $false)
        $stagedPackages.Add((Get-Item -LiteralPath $dest))
    }

    $stagedSorted = @($stagedPackages | Sort-Object Name)
    $checksumLines = [System.Collections.Generic.List[string]]::new()
    Write-Log ""
    Write-Log "--- Built Windows Packages & SHA-256 Checksums ---"
    foreach ($pkg in $stagedSorted) {
        $hash = (Get-FileHash -LiteralPath $pkg.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        $line = "$hash  $($pkg.Name)"
        $checksumLines.Add($line)
        Write-Log ("  {0} ({1} bytes) sha256={2}" -f $pkg.Name, $pkg.Length, $hash)
    }

    $sumsPath = Join-Path $resolvedOutputDir 'SHA256SUMS.txt'
    Write-Utf8NoBomLf -Path $sumsPath -Lines $checksumLines.ToArray()

    # Re-verify SHA256SUMS.txt right away.
    foreach ($line in (Get-Content -LiteralPath $sumsPath)) {
        if ($line -notmatch '^([0-9a-f]{64})  (.+)$') {
            throw "Invalid SHA256SUMS.txt line: $line"
        }
        $expectedHash = $Matches[1]
        $fileName = $Matches[2]
        $actualHash = (Get-FileHash -LiteralPath (Join-Path $resolvedOutputDir $fileName) -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -ne $expectedHash) {
            throw "SHA-256 verification mismatch for ${fileName}: expected $expectedHash, got $actualHash"
        }
    }
    Write-Log "SHA256SUMS.txt verification: PASS ($($checksumLines.Count) files verified)"

    $stagedNsis = ($stagedSorted | Where-Object { $_.Extension -eq '.exe' })[0].FullName
    $stagedMsi = ($stagedSorted | Where-Object { $_.Extension -eq '.msi' })[0].FullName

    # 5. Construct scrubbed Windows-only PATH (no Python, Node.js, npm, Cargo, or Rust).
    $cleanPath = "$env:SystemRoot\System32;$env:SystemRoot;$env:SystemRoot\System32\Wbem;$env:SystemRoot\System32\WindowsPowerShell\v1.0"
    Write-Log ""
    Write-Log "--- Clean Environment Verification (No Python / Node.js / Rust on PATH) ---"
    Write-Log "Scrubbed PATH: $cleanPath"
    foreach ($tool in @('python', 'python3', 'node', 'npm', 'cargo')) {
        $probe = Invoke-ProcessCleanEnv -FilePath "$env:SystemRoot\System32\cmd.exe" -Arguments "/c where $tool" -WorkingDirectory $scratchDir -CleanPath $cleanPath
        [void]$probe.Process.WaitForExit(10000)
        $exitCode = $probe.Process.ExitCode
        $probeOut = ($probe.StdoutTask.GetAwaiter().GetResult()).Trim()
        $probe.Process.Dispose()
        if ($exitCode -eq 0) {
            throw "Tool '$tool' unexpectedly found in scrubbed clean PATH: $probeOut"
        }
        Write-Log "  where $tool -> not found (exit $exitCode)"
    }

    # 5. Test A: NSIS Installer (silent install -> package audit -> clean startup -> DB verify -> silent uninstall).
    Write-Log ""
    Write-Log "--- Test A: NSIS Installer ($([System.IO.Path]::GetFileName($stagedNsis))) ---"
    $nsisInstallDir = Join-Path $scratchDir 'nsis-install'
    $nsisRun = Invoke-ProcessCleanEnv -FilePath $stagedNsis -Arguments "/S /D=$nsisInstallDir" -WorkingDirectory $scratchDir -CleanPath $cleanPath
    [void]$nsisRun.Process.WaitForExit(120000)
    if (-not $nsisRun.Process.HasExited) {
        $nsisRun.Process.Kill($true)
        throw "NSIS silent install timed out after 120s"
    }
    $nsisExit = $nsisRun.Process.ExitCode
    $nsisRun.Process.Dispose()
    if (Test-Path -LiteralPath 'HKCU:\Software\FillJournal') {
        [void]$script:CreatedRegistryKeys.Add('HKCU:\Software\FillJournal')
    }
    Write-Log "[NSIS] Silent install exit code: $nsisExit"
    if ($nsisExit -ne 0) {
        throw "NSIS silent install failed with exit code $nsisExit"
    }

    $nsisExe = Assert-CleanInstalledTree -InstallDir $nsisInstallDir -PackageKind 'NSIS'
    Test-CleanAppStartup `
        -ExePath $nsisExe `
        -InstallDir $nsisInstallDir `
        -CleanPath $cleanPath `
        -VerifierPythonPath $verifierPythonPath `
        -ScratchDir $scratchDir `
        -PackageKind 'NSIS'

    $nsisUninstaller = Join-Path $nsisInstallDir 'uninstall.exe'
    if (-not (Test-Path -LiteralPath $nsisUninstaller -PathType Leaf)) {
        throw "[NSIS] Expected uninstaller not found at $nsisUninstaller"
    }
    $uninstRun = Invoke-ProcessCleanEnv -FilePath $nsisUninstaller -Arguments '/S' -WorkingDirectory $scratchDir -CleanPath $cleanPath
    [void]$uninstRun.Process.WaitForExit(60000)
    $uninstExit = $uninstRun.Process.ExitCode
    $uninstRun.Process.Dispose()
    Write-Log "[NSIS] Silent uninstall exit code: $uninstExit"
    if ($uninstExit -ne 0) {
        throw "NSIS silent uninstall failed with exit code $uninstExit"
    }
    # NSIS spawns a detached temp copy to delete itself; poll until main binary disappears.
    $removed = $false
    for ($i = 0; $i -lt 30; $i++) {
        if (-not (Test-Path -LiteralPath $nsisExe)) {
            $removed = $true
            break
        }
        Start-Sleep -Milliseconds 500
    }
    if (-not $removed) {
        throw "[NSIS] filljournal.exe still exists after silent uninstall: $nsisExe"
    }
    Write-Log "[NSIS] Silent uninstall verification: PASS (filljournal.exe removed)"

    # Clean up ONLY directories and registry keys created during Test A before starting Test B.
    Remove-VerifierCreatedState -KeepDir $scratchDir
    Assert-CleanPreconditions -StageLabel 'Pre-MSI'

    # 6. Test B: WiX MSI Installer (silent install -> package audit -> clean startup -> DB verify -> silent uninstall).
    Write-Log ""
    Write-Log "--- Test B: WiX MSI Installer ($([System.IO.Path]::GetFileName($stagedMsi))) ---"
    $defaultMsiInstallDir = Join-Path $env:ProgramFiles 'FillJournal'
    $msiInstallLog = Join-Path $scratchDir 'msi-install.log'
    $msiUninstallLog = Join-Path $scratchDir 'msi-uninstall.log'

    $msiArgs = "/i `"$stagedMsi`" /qn /norestart /L*v `"$msiInstallLog`""
    $msiRun = Invoke-ProcessCleanEnv -FilePath "$env:SystemRoot\System32\msiexec.exe" -Arguments $msiArgs -WorkingDirectory $scratchDir -CleanPath $cleanPath
    [void]$msiRun.Process.WaitForExit(180000)
    if (-not $msiRun.Process.HasExited) {
        $msiRun.Process.Kill($true)
        throw "MSI silent install timed out after 180s"
    }
    $msiExit = $msiRun.Process.ExitCode
    $msiRun.Process.Dispose()
    foreach ($regKey in @('HKLM:\Software\FillJournal', 'HKCU:\Software\FillJournal')) {
        if (Test-Path -LiteralPath $regKey) {
            [void]$script:CreatedRegistryKeys.Add($regKey)
        }
    }
    Write-Log "[MSI] Silent install exit code: $msiExit"
    if ($msiExit -ne 0) {
        if (Test-Path -LiteralPath $msiInstallLog) {
            $tail = (Get-Content -LiteralPath $msiInstallLog -Tail 40) -join "`n"
            Write-Log "[MSI] Install log tail:`n$tail"
        }
        throw "MSI silent install failed with exit code $msiExit"
    }

    $msiInstallDir = $defaultMsiInstallDir
    foreach ($regKey in @(
        'HKLM:\Software\FillJournal\FillJournal',
        'HKCU:\Software\FillJournal\FillJournal'
    )) {
        if (Test-Path -LiteralPath $regKey) {
            $regDir = (Get-ItemProperty -LiteralPath $regKey -Name 'InstallDir' -ErrorAction SilentlyContinue).InstallDir
            if ($regDir) {
                $msiInstallDir = $regDir.TrimEnd('\')
                break
            }
        }
    }
    Write-Log "[MSI] Resolved install directory: $msiInstallDir"

    $msiExe = Assert-CleanInstalledTree -InstallDir $msiInstallDir -PackageKind 'MSI'
    Test-CleanAppStartup `
        -ExePath $msiExe `
        -InstallDir $msiInstallDir `
        -CleanPath $cleanPath `
        -VerifierPythonPath $verifierPythonPath `
        -ScratchDir $scratchDir `
        -PackageKind 'MSI'

    $msiUninstArgs = "/x `"$stagedMsi`" /qn /norestart /L*v `"$msiUninstallLog`""
    $msiUninstRun = Invoke-ProcessCleanEnv -FilePath "$env:SystemRoot\System32\msiexec.exe" -Arguments $msiUninstArgs -WorkingDirectory $scratchDir -CleanPath $cleanPath
    [void]$msiUninstRun.Process.WaitForExit(120000)
    $msiUninstExit = $msiUninstRun.Process.ExitCode
    $msiUninstRun.Process.Dispose()
    Write-Log "[MSI] Silent uninstall exit code: $msiUninstExit"
    if ($msiUninstExit -ne 0) {
        throw "MSI silent uninstall failed with exit code $msiUninstExit"
    }
    if (Test-Path -LiteralPath $msiExe) {
        throw "[MSI] filljournal.exe still exists after silent uninstall: $msiExe"
    }
    Write-Log "[MSI] Silent uninstall verification: PASS (filljournal.exe removed)"

    # Clean up ONLY directories and registry keys created during this verifier run.
    Remove-VerifierCreatedState

    Write-Log ""
    Write-Log "WINDOWS INSTALLER AND CLEAN-ENVIRONMENT STARTUP TEST: PASS"
} finally {
    Remove-VerifierCreatedState -BestEffort
    if ($script:OutputDirReady) {
        $logOutPath = Join-Path $resolvedOutputDir 'windows-installer-startup-test.log'
        Write-Utf8NoBomLf -Path $logOutPath -Lines $script:LogLines.ToArray()
    }
}
