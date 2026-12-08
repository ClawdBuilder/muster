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
        Write-Host "Downloading $base/$asset"
        Invoke-WebRequest -UseBasicParsing -Uri "$base/$asset" -OutFile $new
        Invoke-WebRequest -UseBasicParsing -Uri "$base/SHA256SUMS" -OutFile $sums

        $want = $null
        foreach ($line in (Get-Content -LiteralPath $sums)) {
            if ($line -match '^([0-9a-fA-F]{64})\s+\*?(\S+)\s*$' -and $Matches[2] -eq $asset) { $want = $Matches[1] }
        }
        if (-not $want) { throw "SHA256SUMS has no line for $asset. Nothing was installed." }
        $got = (Get-FileHash -LiteralPath $new -Algorithm SHA256).Hash
        if ($got -ne $want) { throw "The checksum of $asset does not match SHA256SUMS (got $got, expected $want). Nothing was installed." }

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
