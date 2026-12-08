param(
  [Parameter(Mandatory=$true)][string]$InputPath,
  [Parameter(Mandatory=$true)][string]$OutputPath,
  [int]$Bitrate = 2400000
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Runtime.WindowsRuntime

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
  $_.Name -eq "AsTask" -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq "IAsyncOperation``1"
})[0]

$asTaskProg = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
  $_.Name -eq "AsTask" -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq "IAsyncActionWithProgress``1"
})[0]

function AwaitOp($WinRtTask, $ResultType) {
  $m = $asTaskGeneric.MakeGenericMethod($ResultType)
  $t = $m.Invoke($null, @($WinRtTask))
  $t.Wait(-1) | Out-Null
  return $t.Result
}

function AwaitProg($WinRtTask) {
  $m = $asTaskProg.MakeGenericMethod([double])
  $t = $m.Invoke($null, @($WinRtTask))
  $t.Wait(-1) | Out-Null
}

[Windows.Storage.Streams.IRandomAccessStream, Windows.Storage.Streams, ContentType=WindowsRuntime] | Out-Null
[Windows.Media.MediaProperties.MediaEncodingProfile, Windows.Media.MediaProperties, ContentType=WindowsRuntime] | Out-Null
[Windows.Media.Transcoding.MediaTranscoder, Windows.Media.Transcoding, ContentType=WindowsRuntime] | Out-Null

$inFull = [System.IO.Path]::GetFullPath($InputPath)
$outFull = [System.IO.Path]::GetFullPath($OutputPath)
$tmpOut = $outFull + ".tmp"

$inFs = [System.IO.File]::Open($inFull, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
$outFs = [System.IO.File]::Open($tmpOut, [System.IO.FileMode]::Create, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::ReadWrite)
try {
  $inRas = [System.IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($inFs)
  $outRas = [System.IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($outFs)

  $profile = [Windows.Media.MediaProperties.MediaEncodingProfile]::CreateMp4([Windows.Media.MediaProperties.VideoEncodingQuality]::HD1080p)
  $profile.Audio = $null
  $profile.Video.Width = 1920
  $profile.Video.Height = 1080
  $profile.Video.Bitrate = $Bitrate
  $profile.Video.FrameRate.Numerator = 30
  $profile.Video.FrameRate.Denominator = 1

  $tc = [Windows.Media.Transcoding.MediaTranscoder]::new()
  $prep = AwaitOp ($tc.PrepareStreamTranscodeAsync($inRas, $outRas, $profile)) ([Windows.Media.Transcoding.PrepareTranscodeResult])
  if (-not $prep.CanTranscode) {
    throw "MediaTranscoder failed: $($prep.FailureReason)"
  }
  AwaitProg ($prep.TranscodeAsync())
  $outFs.Flush()
} finally {
  $inFs.Dispose()
  $outFs.Dispose()
}
Move-Item -Force -LiteralPath $tmpOut -Destination $outFull
$len = (Get-Item $outFull).Length
Write-Output ("TRANSCODED_OK " + [math]::Round($len / 1024) + " KB")
