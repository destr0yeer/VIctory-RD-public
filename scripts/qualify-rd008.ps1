[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Launcher,
    [Parameter(Mandatory)][string]$Candidate,
    [string]$Baseline,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$DataSeed,
    [Parameter(Mandatory)][string]$BcpackTables,
    [Parameter(Mandatory)][string]$Route,
    [string]$CacheSeed,
    [string]$Streamline,
    [string]$OutputDirectory = (Join-Path $env:LOCALAPPDATA 'victory\qualification'),
    [ValidateSet('Native','Dlaa','Quality','QualityFG','BalancedFG')][string[]]$Modes = @('Native','Quality','QualityFG'),
    [ValidateRange(10,900)][int]$StartupTimeout = 240,
    [switch]$IncludeIntegratedProfile,
    [switch]$CompleteStartupInputs,
    [switch]$PrepareOnly
)
$ErrorActionPreference = 'Stop'
$clock = [Diagnostics.Stopwatch]
$frequency = $clock::Frequency
$culture = [Globalization.CultureInfo]::InvariantCulture

function ItemPath([string]$Path) { (Get-Item -LiteralPath $Path -Force).FullName }

function Copy-Seed([string]$Source, [string]$Destination) {
    $item = Get-Item -LiteralPath $Source -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Seed contains a link: $Source" }
    if ($item.PSIsContainer) {
        [void][IO.Directory]::CreateDirectory($Destination)
        foreach ($child in Get-ChildItem -LiteralPath $Source -Force) {
            Copy-Seed $child.FullName (Join-Path $Destination $child.Name)
        }
    } else {
        [IO.File]::Copy($Source, $Destination)
        $attributes = [IO.File]::GetAttributes($Destination)
        [IO.File]::SetAttributes($Destination, ($attributes -band (-bnot [IO.FileAttributes]::ReadOnly)))
    }
}

function Write-Report($Record, [string]$Path) {
    $Record | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath $Path -Encoding utf8
}

function Percentile([double[]]$Values, [double]$Fraction) {
    if ($Values.Count -eq 0) { return $null }
    [Array]::Sort($Values)
    $Values[[Math]::Max(0, [int][Math]::Ceiling($Values.Count * $Fraction) - 1)]
}

function Read-Telemetry([string[]]$Lines) {
    foreach ($line in $Lines) {
        try { ConvertFrom-Json -InputObject $line -ErrorAction Stop }
        catch { continue } # the writer may still be finishing the last line
    }
}

function Send-RouteInput([string]$Path, [string[]]$Lines) {
    $bytes = [Text.Encoding]::ASCII.GetBytes(($Lines -join "`n") + "`n")
    for ($attempt = 0; ; $attempt++) {
        try {
            $stream = [IO.File]::Open($Path, 'Append', 'Write', 'ReadWrite')
            try { $stream.Write($bytes, 0, $bytes.Length) } finally { $stream.Dispose() }
            return
        } catch [IO.IOException] {
            if ($attempt -ge 20) { throw }
            Start-Sleep -Milliseconds 25
        }
    }
}

$launcherPath = ItemPath $Launcher
$candidatePath = ItemPath $Candidate
$titlePath = ItemPath $Title
$tablesPath = ItemPath $BcpackTables
$dataPath = ItemPath $DataSeed
$routePath = ItemPath $Route
$routeSpec = Get-Content -LiteralPath $routePath -Raw | ConvertFrom-Json
$duration = [double]$routeSpec.duration_seconds
$minDraws = [double]$routeSpec.min_draws_per_present
$keyPattern = '[A-Za-z0-9]|Enter|Esc|Tab|Back|Up|Down|Left|Right'
if ($duration -lt 10 -or $duration -gt 300 -or $minDraws -le 0 -or !$routeSpec.actions) {
    throw 'Route needs duration_seconds (10 to 300), min_draws_per_present and actions.'
}
$keys = foreach ($action in $routeSpec.actions) {
    $at = [double]$action.at
    $hold = [double]$action.hold
    if ($action.key -cnotmatch "^(?:$keyPattern)$" -or
        $at -lt 0 -or $hold -le 0 -or $hold -gt 60 -or ($at + $hold) -gt $duration) {
        throw 'Invalid route action. Its key and duration must fit within the route.'
    }
    '{0} {1} {2}' -f $action.key, $hold.ToString($culture), $at.ToString($culture)
}
$startupKeys = @(foreach ($entry in ([string]$routeSpec.startup_keys -split ',')) {
    if (!$entry.Trim()) { continue }
    if ($entry.Trim() -cnotmatch "^(?<from>\d+(?:\.\d+)?)(?:-(?<to>\d+(?:\.\d+)?))?:(?<key>$keyPattern)$") {
        throw 'Invalid startup key schedule.'
    }
    $from = [double]::Parse($Matches.from, $culture)
    $hold = if ($Matches.to) { [double]::Parse($Matches.to, $culture) - $from } else { .2 }
    if ($hold -le 0 -or $hold -gt 60) { throw 'Invalid startup key hold duration.' }
    [pscustomobject]@{ at=$from; hold=$hold; line=('{0} {1}' -f $Matches.key, $hold.ToString($culture)) }
}) | Sort-Object at
$startupKeys = @($startupKeys | Where-Object { $null -ne $_ })
$seeds = @($dataPath, (Split-Path -Parent $titlePath))
if ($CacheSeed) {
    $CacheSeed = ItemPath $CacheSeed
    $seeds += $CacheSeed
}
$outputRoot = [IO.Path]::GetFullPath($OutputDirectory).TrimEnd('\')
for ($ancestor = [IO.DirectoryInfo]::new($outputRoot); $ancestor; $ancestor = $ancestor.Parent) {
    if (Test-Path -LiteralPath (Join-Path $ancestor.FullName '.victory-root')) {
        throw 'Store qualification output outside the source checkout.'
    }
}
foreach ($seed in $seeds) {
    if (($outputRoot + '\').StartsWith($seed.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw 'The output directory must be outside the title and seeds.'
    }
}
if ($Modes | Where-Object { $_ -ne 'Native' }) {
    if (!$Streamline -or !(Test-Path -LiteralPath (Join-Path $Streamline 'sl.interposer.dll') -PathType Leaf)) {
        throw 'DLSS modes require a local Streamline bin directory.'
    }
    $Streamline = ItemPath $Streamline
}
$batch = Join-Path $outputRoot ('rd008-'+[Guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($batch)
$profile = Join-Path $batch 'launcher.env'
$export = Start-Process -FilePath $launcherPath -ArgumentList ('--export-base-environment "'+$profile+'"') -WindowStyle Hidden -PassThru
if (!$export.WaitForExit(10000) -or $export.ExitCode -ne 0 -or !(Test-Path -LiteralPath $profile -PathType Leaf)) {
    if (!$export.HasExited) { $export.Kill() }
    throw 'Launcher did not export its base environment.'
}
$export.Dispose()
$base = @{}
foreach ($line in Get-Content -LiteralPath $profile) {
    if ($line -notmatch '^(VICTORY_[A-Z0-9_]+)=(.*)$' -or $base.ContainsKey($Matches[1])) {
        throw 'Malformed launcher environment export.'
    }
    $base[$Matches[1]] = $Matches[2]
}
if (!$base.Count) { throw 'Launcher exported an empty base environment.' }
$launcherHash = (Get-FileHash -LiteralPath $launcherPath).Hash
$profileHash = (Get-FileHash -LiteralPath $profile).Hash
$routeHash = (Get-FileHash -LiteralPath $routePath).Hash
$integratedSwitches = @(
    'GUARD_BATCH','CARD_BATCH','UNDER_EXACT','ENHANCED_GLOBAL','KEPT_RAW','DYNAMIC_BEST_FIT',
    'SUBMIT_SPLIT','ASK_FIRST','OFF_LINE','RD_RESIDENCY','SHARED_PRESSURE','SHADOW_OCCLUDER'
)

function Invoke-Route([string]$Variant, [string]$Runtime, [string]$Mode) {
    $folder = Join-Path $batch ($Variant + '-' + $Mode)
    $data = Join-Path $folder 'data'
    $cache = Join-Path $folder 'cache'
    $homeDir = Join-Path $folder 'home'
    foreach ($dir in $data,$cache,$homeDir) { [void][IO.Directory]::CreateDirectory($dir) }
    Copy-Seed $dataPath $data
    if ($CacheSeed) { Copy-Seed $CacheSeed $cache }
    $inputFile = Join-Path $folder 'route-input.txt'
    [IO.File]::WriteAllText($inputFile, '')

    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = $Runtime
    $info.Arguments = ('run "{0}" --console series-x --execute' -f $titlePath)
    $info.WorkingDirectory = $folder
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($key in @($info.EnvironmentVariables.Keys)) {
        if ($key -like 'VICTORY_*') { $info.EnvironmentVariables.Remove($key) }
    }
    foreach ($key in $base.Keys) { $info.EnvironmentVariables[$key] = $base[$key] }
    $envMap = @{
        VICTORY_HOME=$homeDir; VICTORY_DATA_DIR=$data; VICTORY_CACHE_DIR=$cache
        VICTORY_GAME_DIR=(Split-Path -Parent $titlePath); VICTORY_BCPACK_TABLES=$tablesPath
        VICTORY_NATIVE_1440P='1'; VICTORY_RENDER_1080P='0'; VICTORY_FSR_PATH='0'; VICTORY_FSR_FRAMEGEN='0'
        VICTORY_BVH_BUILDER='0'; VICTORY_RT_RESOLVE='0'; VICTORY_LEAVE_OUT=''
        VICTORY_RD_TELEMETRY='1'; VICTORY_LOG='info'; VICTORY_DISPLAY='windowed'
        VICTORY_KEYS_FILE=$inputFile
        VICTORY_DLSS_MODE= $(switch ($Mode) { 'Dlaa' { 'dlaa' }; 'BalancedFG' { 'balanced' }; default { 'quality' } })
        VICTORY_DLSS=([int]($Mode -ne 'Native')).ToString()
        VICTORY_FRAMEGEN=([int]($Mode -in 'QualityFG','BalancedFG')).ToString()
        VICTORY_RD_OUTPUT_TRACE=([int]($Mode -ne 'Native')).ToString()
    }
    if ($Mode -ne 'Native') { $envMap.VICTORY_STREAMLINE_DIR = $Streamline }
    if ($Variant -eq 'integrated') {
        foreach ($switch in $integratedSwitches) { $envMap['VICTORY_' + $switch] = '1' }
    }
    foreach ($key in $envMap.Keys) { $info.EnvironmentVariables[$key] = $envMap[$key] }
    $record = [ordered]@{
        variant=$Variant; mode=$Mode; runtime_sha256=(Get-FileHash -LiteralPath $Runtime).Hash
        launcher_sha256=$launcherHash; launcher_environment_sha256=$profileHash; route_sha256=$routeHash
        settings=$envMap
        start_qpc=$null; end_qpc=$null; status='prepared'; receipt=$folder
    }
    $manifest = Join-Path $folder 'run.json'
    Write-Report $record $manifest
    if ($PrepareOnly) { return [pscustomobject]$record }
    $stdout = [IO.FileStream]::new((Join-Path $folder 'stdout.log'), 'CreateNew', 'Write', 'Read', 1)
    $stderrPath = Join-Path $folder 'stderr.log'
    $stderr = [IO.FileStream]::new($stderrPath, 'CreateNew', 'Write', 'Read', 1)
    try {
        $process = [Diagnostics.Process]::Start($info)
        try {
            $copyOut = $process.StandardOutput.BaseStream.CopyToAsync($stdout)
            $copyErr = $process.StandardError.BaseStream.CopyToAsync($stderr)
            $record.status = 'waiting_for_workload'
            $limit = $clock::GetTimestamp() + $StartupTimeout * $frequency
            $telemetry = $null
            $inputQpc = 0
            $startupIndex = 0
            $startupHeldUntil = 0L
            while (!$process.HasExited -and $clock::GetTimestamp() -lt $limit) {
                if (!$telemetry) { $telemetry = Get-ChildItem -LiteralPath $folder -Filter 'victory-rd-telemetry-*.jsonl' | Select-Object -First 1 }
                $tail = @(Get-Content -LiteralPath $stderrPath -Tail 160 -ErrorAction SilentlyContinue)
                $now = $clock::GetTimestamp()
                if (!$inputQpc -and ($tail -match 'keys are read from a file as it grows')) {
                    $inputQpc = $now + [long]($frequency / 4)
                }
                $startupScheduleComplete = !$CompleteStartupInputs -or $startupIndex -eq $startupKeys.Count
                if ($startupScheduleComplete -and $inputQpc -and $telemetry -and $now -ge $startupHeldUntil) {
                    $startupWindows = @(Read-Telemetry @(Get-Content -LiteralPath $telemetry.FullName -Tail 100 -ErrorAction SilentlyContinue) |
                        Where-Object event -eq window | Select-Object -Last 3)
                    $window = $startupWindows | Select-Object -Last 1
                    if ($window -and $window.output_width -eq 2560 -and $window.output_height -eq 1440) {
                        $workload = if ($null -ne $window.draw_packets_recorded) {
                            $matching = @($startupWindows | Where-Object {
                                $_.output_width -eq 2560 -and $_.output_height -eq 1440 -and $_.present_succeeded -gt 0 -and
                                $_.draw_packets_recorded -ge $minDraws * $_.present_succeeded
                            })
                            $matching.Count -eq 3
                        } else {
                            $line = $tail | Where-Object { $_ -match '(\d+) draws/frame' } | Select-Object -Last 1
                            $window.present_succeeded -gt 0 -and $line -match '(\d+) draws/frame' -and [double]$Matches[1] -ge $minDraws
                        }
                        if ($workload -and $clock::GetTimestamp() - $window.sample_qpc -lt 3 * $frequency) {
                            $record.start_qpc = $clock::GetTimestamp()
                            $record.end_qpc = $record.start_qpc + [long]($duration * $frequency)
                            Send-RouteInput $inputFile $keys
                            $remaining = [int][Math]::Ceiling($duration * 1000)
                            $record.status = if ($process.WaitForExit($remaining)) { 'exited_during_route' } else { 'input_schedule_completed' }
                            break
                        }
                    }
                }
                if ($inputQpc -and $startupIndex -lt $startupKeys.Count) {
                    $pending = $startupKeys[$startupIndex]
                    if (($now - $inputQpc) / $frequency -ge $pending.at) {
                        Send-RouteInput $inputFile @($pending.line)
                        $startupHeldUntil = [Math]::Max($startupHeldUntil, $clock::GetTimestamp() + [long](($pending.hold + .1) * $frequency))
                        $startupIndex++
                    }
                }
                Start-Sleep -Milliseconds 250
            }
            if ($record.status -eq 'waiting_for_workload') {
                $record.status = if ($process.HasExited) { 'exited_before_route' } else { 'workload_timeout' }
            }
            $record.startup_inputs_sent = $startupIndex
        } finally {
            if (!$process.HasExited) {
                [void]$process.CloseMainWindow()
                if (!$process.WaitForExit(5000)) { $process.Kill(); $process.WaitForExit() }
            }
            $record.exit_code = $process.ExitCode
            [void]$copyOut.GetAwaiter().GetResult()
            [void]$copyErr.GetAwaiter().GetResult()
            $process.Dispose()
        }
    } finally { $stdout.Dispose(); $stderr.Dispose() }

    if ($telemetry) {
        $events = @(Read-Telemetry @(Get-Content -LiteralPath $telemetry.FullName))
        $allWindows = @($events | Where-Object event -eq window)
        $startupWindows = @($allWindows | Where-Object {
            $null -eq $record.start_qpc -or $_.sample_qpc -lt $record.start_qpc
        })
        $record.startup_descriptor_refusals = ($startupWindows | ForEach-Object {
            $_.draw_dispatch_failures.descriptor_allocation_failure
        } | Measure-Object -Sum).Sum
        $record.startup_draw_packets_in_windows_without_a_present = ($startupWindows | Where-Object {
            $_.present_succeeded -eq 0
        } | ForEach-Object { $_.draw_packets_recorded } | Measure-Object -Sum).Sum
        $record.gpu_errors = @($events | Where-Object event -eq gpu_error).Count
    }
    if ($telemetry -and $null -ne $record.start_qpc) {
        $windows = @($allWindows | Where-Object {
            $_.sample_qpc -le $record.end_qpc -and
            ($_.sample_qpc - $_.window_us * $frequency / 1e6) -ge $record.start_qpc
        })
        $accepted = ($windows | Measure-Object -Property present_succeeded -Sum).Sum
        $elapsed = ($windows | Measure-Object -Property window_us -Sum).Sum
        $record.observed_seconds = $elapsed / 1e6
        $record.accepted_presents_per_second = if ($elapsed) { $accepted * 1e6 / $elapsed } else { $null }
        $record.p95_accepted_interval_ms = Percentile @($windows | ForEach-Object { $_.frame_intervals_us | ForEach-Object { $_ / 1000.0 } }) .95
        $record.peak_local_bytes = ($windows | Measure-Object -Property vram_local_usage_bytes -Maximum).Maximum
        $record.peak_shared_bytes = ($windows | Measure-Object -Property vram_non_local_usage_bytes -Maximum).Maximum
        $record.peak_private_bytes = ($windows | Measure-Object -Property process_private_bytes -Maximum).Maximum
        $record.descriptor_refusals = ($windows | ForEach-Object { $_.draw_dispatch_failures.descriptor_allocation_failure } | Measure-Object -Sum).Sum
        $record.failed_presents = ($windows | Measure-Object -Property present_failed -Sum).Sum
        $record.windows_without_a_present = @($windows | Where-Object present_succeeded -eq 0).Count
        $fgSamples = @($windows | Where-Object { $null -ne $_.fg_reported_presented_frames })
        $record.fg_reported_frames = if ($fgSamples.Count) {
            ($fgSamples | Measure-Object -Property fg_reported_presented_frames -Sum).Sum
        } else { $null }
        $record.fresh_base_frames = $null
        $sdkEvaluations = @($events | Where-Object {
            $_.event -eq 'sdk_output_submitted' -and $_.sample_qpc -ge $record.start_qpc -and $_.sample_qpc -le $record.end_qpc
        })
        $record.sdk_evaluations_succeeded = @($sdkEvaluations | Where-Object { $_.succeeded -eq $true }).Count
        $record.sdk_evaluations_failed = @($sdkEvaluations | Where-Object { $_.succeeded -eq $false }).Count
        $record.reflex_enabled = [bool](Select-String -LiteralPath $stderrPath -Pattern 'Reflex low latency on.*code=0(?:\D|$)' -List)
        $record.visual_review = $null
    }
    Write-Report $record $manifest
    [pscustomobject]$record
}

$locked = $false
$mutex = [Threading.Mutex]::new($false, 'Local\VIctory-RD008-Qualification')
try {
    try { $locked = $mutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $locked = $true }
    if (!$locked) { throw 'Another RD008 qualification is running.' }
    $runs = foreach ($mode in $Modes) {
        if ($Baseline) { Invoke-Route 'baseline' (ItemPath $Baseline) $mode }
        Invoke-Route 'candidate' $candidatePath $mode
        if ($IncludeIntegratedProfile) { Invoke-Route 'integrated' $candidatePath $mode }
    }
    Write-Report @($runs) (Join-Path $batch 'qualification.json')
    $runs
    "Qualification report: $batch"
} finally {
    if ($locked) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
