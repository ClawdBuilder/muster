# Installs muster for the current user on Windows. No administrator rights.
#
#   irm https://raw.githubusercontent.com/ClawdBuilder/muster/main/install.ps1 | iex
#
# It downloads the newest release, checks the file against SHA256SUMS, puts it
# in ~\.local\bin and adds that folder to your user PATH when it is missing.
# Run it again to update.
#
# Settings (environment variables):
#   MUSTER_INSTALL_DIR     the folder to install into
#   MUSTER_VERSION         a release tag such as v0.1.1; the newest when unset
#   MUSTER_NO_MODIFY_PATH  set to 1 to leave PATH alone
#   MUSTER_BASE_URL        where the files are fetched from (mirrors, tests)

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    # Adds a folder to the PATH value under a registry key. The value is read
    # and written unexpanded, so entries such as %USERPROFILE%\bin stay as they
    # are. Returns $true when the value was changed.
    function Add-MusterToUserPath([string]$Folder, [string]$KeyPath = 'HKCU:\Environment') {
        $key = Get-Item -LiteralPath $KeyPath
        $raw = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
        $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
        $want = $Folder.TrimEnd('\')
        foreach ($entry in ($raw -split ';')) {
            if ([Environment]::ExpandEnvironmentVariables($entry).TrimEnd('\') -ieq $want) { return $false }
        }
        $next = if (-not $raw) { $Folder } elseif ($raw.EndsWith(';')) { "$raw$Folder" } else { "$raw;$Folder" }
        Set-ItemProperty -LiteralPath $KeyPath -Name Path -Value $next -Type $kind
        return $true
    }

    # One line that is drawn again and again while a download runs, so the
    # person watching sees it move. Nothing is drawn when the output is not a
    # console (a log, a pipe).
    $state = @{ Drawn = 0; Frame = 0 }
    $live = $false
    try { $live = ($Host.Name -eq 'ConsoleHost') -and -not [Console]::IsOutputRedirected } catch { $live = $false }

    function Show-MusterLine([string]$Text) {
        if (-not $live) { return }
        $room = [Math]::Max(20, [Console]::WindowWidth - 1)
        if ($Text.Length -gt $room) { $Text = $Text.Substring(0, $room) }
        $pad = ' ' * [Math]::Max(0, $state.Drawn - $Text.Length)
        Write-Host -NoNewline ([char]13 + $Text + $pad)
        $state.Drawn = $Text.Length
    }

    function Clear-MusterLine {
        if ($live -and $state.Drawn -gt 0) { Write-Host -NoNewline ([char]13 + (' ' * $state.Drawn) + [char]13) }
        $state.Drawn = 0
    }

    function Get-MusterSpin {
        $state.Frame = ($state.Frame + 1) % 4
        return '|/-\'[$state.Frame]
    }

    function Format-MusterProgress([long]$Got, $Total) {
        if (-not $Total) { return ('  {0} {1:N1} MB' -f (Get-MusterSpin), ($Got / 1MB)) }
        $width = 24
        $done = [int][Math]::Floor($width * $Got / $Total)
        $bar = ([string][char]0x2588) * $done + ([string][char]0x2591) * ($width - $done)
        return ('  {0}  {1,3}%  {2:N1} of {3:N1} MB' -f $bar, [int][Math]::Floor(100 * $Got / $Total), ($Got / 1MB), ($Total / 1MB))
    }

    # Waits for a task. While it waits it draws the line that $Line gives, and
    # it gives up when the server is silent for a minute.
    function Wait-MusterTask($Task, [scriptblock]$Line) {
        $until = [DateTime]::UtcNow.AddSeconds(60)
        while (-not ([IAsyncResult]$Task).AsyncWaitHandle.WaitOne(80)) {
            Show-MusterLine (& $Line)
            if ([DateTime]::UtcNow -gt $until) { throw 'the server did not answer for 60 seconds' }
        }
        return $Task.GetAwaiter().GetResult()
    }

    # Downloads one file and returns its size in bytes.
    function Get-MusterFile($Client, [string]$Url, [string]$Path) {
        $response = $null; $in = $null; $out = $null
        try {
            $site = ([Uri]$Url).Host
            $response = Wait-MusterTask ($Client.GetAsync($Url, [Net.Http.HttpCompletionOption]::ResponseHeadersRead)) { '  ' + (Get-MusterSpin) + ' Connecting to ' + $site }
            if (-not $response.IsSuccessStatusCode) { throw ('the server answered {0}' -f [int]$response.StatusCode) }
            $total = $response.Content.Headers.ContentLength
            $in = $response.Content.ReadAsStreamAsync().GetAwaiter().GetResult()
            $out = [IO.File]::Create($Path)
            $buffer = New-Object byte[] 81920
            $got = [long]0
            $drawnAt = [DateTime]::MinValue
            while ($true) {
                $count = Wait-MusterTask ($in.ReadAsync($buffer, 0, $buffer.Length)) { Format-MusterProgress $got $total }
                if ($count -le 0) { break }
                $out.Write($buffer, 0, $count)
                $got += $count
                if (([DateTime]::UtcNow - $drawnAt).TotalMilliseconds -ge 80) {
                    Show-MusterLine (Format-MusterProgress $got $total)
                    $drawnAt = [DateTime]::UtcNow
                }
            }
            if ($total -and $got -ne $total) { throw ('it stopped after {0} of {1} bytes' -f $got, $total) }
            return $got
        } catch {
            $reason = $_.Exception
            while ($reason.InnerException) { $reason = $reason.InnerException }
            throw ('Could not download {0}: {1}. Nothing was installed.' -f $Url, $reason.Message.TrimEnd('.'))
        } finally {
            Clear-MusterLine
            if ($out) { $out.Dispose() }
            if ($in) { $in.Dispose() }
            if ($response) { $response.Dispose() }
        }
    }

    $repo = 'ClawdBuilder/muster'
    $asset = 'muster-windows-x86_64.exe'

    $arch = if ($env:PROCESSOR_ARCHITEW6432) { $env:PROCESSOR_ARCHITEW6432 } else { $env:PROCESSOR_ARCHITECTURE }
    if ($arch -ne 'AMD64' -and $arch -ne 'ARM64') {
        throw "muster has no build for Windows on $arch. Build it from source: https://github.com/$repo#build"
    }

    $base = if ($env:MUSTER_BASE_URL) { $env:MUSTER_BASE_URL.TrimEnd('/') }
        elseif ($env:MUSTER_VERSION) { "https://github.com/$repo/releases/download/$($env:MUSTER_VERSION)" }
        else { "https://github.com/$repo/releases/latest/download" }
    $dir = if ($env:MUSTER_INSTALL_DIR) { $env:MUSTER_INSTALL_DIR } else { Join-Path $HOME '.local\bin' }

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('muster-install-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        $new = Join-Path $tmp $asset
        $sums = Join-Path $tmp 'SHA256SUMS'
        Add-Type -AssemblyName System.Net.Http
        $client = New-Object System.Net.Http.HttpClient
        $client.DefaultRequestHeaders.UserAgent.ParseAdd('muster-install')
        try {
            Write-Host "Downloading $base/$asset"
            $size = Get-MusterFile $client "$base/$asset" $new
            Write-Host ('  Downloaded {0:N1} MB.' -f ($size / 1MB))
            $null = Get-MusterFile $client "$base/SHA256SUMS" $sums
        } finally {
            $client.Dispose()
        }

        $want = $null
        foreach ($line in (Get-Content -LiteralPath $sums)) {
            if ($line -match '^([0-9a-fA-F]{64})\s+\*?(\S+)\s*$' -and $Matches[2] -eq $asset) { $want = $Matches[1] }
        }
        if (-not $want) { throw "SHA256SUMS has no line for $asset. Nothing was installed." }
        $got = (Get-FileHash -LiteralPath $new -Algorithm SHA256).Hash
        if ($got -ne $want) { throw "The checksum of $asset does not match SHA256SUMS (got $got, expected $want). Nothing was installed." }
        Write-Host '  Checked against SHA256SUMS.'

        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        $dir = (Resolve-Path -LiteralPath $dir).ProviderPath
        $target = Join-Path $dir 'muster.exe'
        $old = "$target.old"
        $had = Test-Path -LiteralPath $target
        try {
            # Windows lets a running program be renamed but not overwritten.
            if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Force }
            if ($had) { Move-Item -LiteralPath $target -Destination $old }
            Move-Item -LiteralPath $new -Destination $target
        } catch {
            if ($had -and -not (Test-Path -LiteralPath $target) -and (Test-Path -LiteralPath $old)) {
                Move-Item -LiteralPath $old -Destination $target
            }
            throw "Could not put muster at $target. Close any running muster and run this again. ($_)"
        }
        Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    $version = (& $target --version | Select-Object -First 1)
    Write-Host "$version is installed at $target"

    $onPath = $false
    foreach ($entry in ($env:Path -split ';')) {
        if ($entry.TrimEnd('\') -ieq $dir.TrimEnd('\')) { $onPath = $true }
    }
    if ($env:MUSTER_NO_MODIFY_PATH -eq '1') {
        if (-not $onPath) { Write-Host "$dir is not on your PATH. Add it, or run muster by its full path." }
    } elseif (Add-MusterToUserPath $dir) {
        # Setting and removing a variable tells Explorer the environment
        # changed, so terminals opened from now on see the new PATH.
        $probe = 'MUSTER_INSTALL_' + [Guid]::NewGuid().ToString('N')
        [Environment]::SetEnvironmentVariable($probe, '1', 'User')
        [Environment]::SetEnvironmentVariable($probe, [NullString]::Value, 'User')
        if (-not $onPath) { $env:Path = "$($env:Path.TrimEnd(';'));$dir" }
        Write-Host "Added $dir to your user PATH. Terminals that are already open need a restart."
    }
    Write-Host 'Run: muster'
}
