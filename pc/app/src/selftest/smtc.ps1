# Talks to the Windows media panel (GlobalSystemMediaTransportControlsSessionManager), the way
# the volume overlay and the keyboard's media keys do. Used by the media-panel-live self-test.
# Usage: smtc.ps1 <info|pause|play|next> <output file>
# Only MediaDrop's own session is described; for other apps only their id is listed.
param([string]$Action, [string]$Out)
$ErrorActionPreference = 'Stop'
try {
  Add-Type -AssemblyName System.Runtime.WindowsRuntime
  $asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
      $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
  function Await($op, [Type]$t) {
    $task = $asTask.MakeGenericMethod($t).Invoke($null, @($op))
    $task.Wait(-1) | Out-Null
    $task.Result
  }
  $null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
  $mgr = Await ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])
  $ours = $null
  $others = @()
  foreach ($s in $mgr.GetSessions()) {
    if ($s.SourceAppUserModelId -match 'mediadrop') { $ours = $s } else { $others += $s.SourceAppUserModelId }
  }
  if ($null -eq $ours) {
    $r = @{ found = $false; others = $others }
  } else {
    $done = $null
    switch ($Action) {
      'pause' { $done = Await ($ours.TryPauseAsync()) ([bool]) }
      'play'  { $done = Await ($ours.TryPlayAsync()) ([bool]) }
      'next'  { $done = Await ($ours.TrySkipNextAsync()) ([bool]) }
    }
    $p = Await ($ours.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
    $r = @{
      found = $true; app = $ours.SourceAppUserModelId; title = $p.Title; artist = $p.Artist
      status = [string]$ours.GetPlaybackInfo().PlaybackStatus; done = $done; others = $others.Count
    }
  }
} catch {
  $r = @{ error = $_.Exception.Message }
}
$r | ConvertTo-Json -Compress | Set-Content -Encoding utf8 $Out
