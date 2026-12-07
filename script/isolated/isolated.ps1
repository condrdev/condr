# A Condr Server and GUI apart from the ones in use, for trying a build by hand: the
# Windows isolated.sh. Every command runs with the user profile and Condr's directories
# under one directory, without the CONDR_* a Pane passes down, so nothing reaches this
# machine's own Server.
#
#   script\isolated\isolated.ps1 start        start the Server, then the GUI
#   script\isolated\isolated.ps1 stop         close that GUI and stop that Server
#   script\isolated\isolated.ps1 <command>    run a command there, e.g. condr workspace list
#
# $env:CONDR_ISOLATED is the directory (default %TEMP%\condr-isolated; delete it for a
# fresh Session), $env:CONDR_ISOLATED_BIN where condr and condr-gui are (default
# target\debug). Not apart, as Condr writes them to the real registry and profile whatever
# the environment says: Autostart, agent hooks, and the notification icon, which the GUI
# in use sets back when it next starts.
$ErrorActionPreference = 'Stop'

if ($args.Count -eq 0) {
  Get-Content $PSCommandPath -TotalCount 14 | ForEach-Object { $_ -replace '^# ?' }
  exit 2
}
$command = $args[0]
$rest = @($args | Select-Object -Skip 1)

$dir = if ($env:CONDR_ISOLATED) { $env:CONDR_ISOLATED } else { Join-Path $env:TEMP 'condr-isolated' }
$bin = if ($env:CONDR_ISOLATED_BIN) { $env:CONDR_ISOLATED_BIN } else { Join-Path $PSScriptRoot '..\..\target\debug' }
foreach ($binary in 'condr.exe', 'condr-gui.exe') {
  if (-not (Test-Path -LiteralPath (Join-Path $bin $binary) -PathType Leaf)) { throw "no $bin\${binary}: run cargo build first" }
}
$bin = (Get-Item -LiteralPath $bin).FullName
$dir = (New-Item -ItemType Directory -Force $dir).FullName
# Windows names no AppData directory that does not exist.
New-Item -ItemType Directory -Force "$dir\AppData\Local", "$dir\AppData\Roaming" | Out-Null

$pidFile = "$dir\gui.pid"
# The GUI `start` left running; the path check is for a PID Windows has since reused.
function Get-IsolatedGui {
  if (Test-Path -LiteralPath $pidFile) {
    Get-Process -Id (Get-Content -LiteralPath $pidFile) -ErrorAction SilentlyContinue |
      Where-Object Path -EQ "$bin\condr-gui.exe"
  }
}

# A script shares its environment with the shell that called it, so put it back after.
$saved = [Environment]::GetEnvironmentVariables()
try {
  # A Pane's CONDR_PANE_ID or CONDR_BIN_PATH would lead back to the Server in use; the
  # log filter is the one worth keeping.
  Get-ChildItem Env:CONDR_* | Where-Object Name -NE 'CONDR_LOG' | Remove-Item
  # The GUI's state file and the Snapshot have no variable of their own and follow
  # USERPROFILE. The rest are named outright: where AppData is redirected by policy it
  # does not follow, and `stop` must never reach the Server in use.
  $env:USERPROFILE = $env:HOME = $dir
  $env:LOCALAPPDATA = "$dir\AppData\Local"
  $env:APPDATA = "$dir\AppData\Roaming"
  $env:CONDR_CONFIG_DIR = "$dir\AppData\Roaming\condr"
  $env:CONDR_DATA_DIR = $env:CONDR_LOG_DIR = "$dir\AppData\Local\condr"
  $env:CONDR_SOCKET_PATH = "$dir\AppData\Local\condr\runtime\condr.sock"
  $env:PATH = "$bin;$env:PATH"

  switch ($command) {
    'start' {
      condr server start
      if ($LASTEXITCODE) { exit $LASTEXITCODE }
      if (-not (Get-IsolatedGui)) {
        (Start-Process "$bin\condr-gui.exe" -PassThru).Id | Set-Content -LiteralPath $pidFile
      }
      "isolated Condr in $dir, its logs in $env:CONDR_LOG_DIR"
    }
    'stop' {
      Get-IsolatedGui | Stop-Process -Force
      Remove-Item -LiteralPath $pidFile -ErrorAction SilentlyContinue
      condr server stop
      exit $LASTEXITCODE
    }
    default {
      & $command @rest
      exit $LASTEXITCODE
    }
  }
} finally {
  Get-ChildItem Env: | Where-Object { -not $saved.Contains($_.Name) } | Remove-Item
  foreach ($name in $saved.Keys) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
}
