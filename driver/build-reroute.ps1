# Builds reroute-audio.sys into driver\_build\reroute-audio (see docs\driver.md).
$ErrorActionPreference = "Stop"
$src = Join-Path $PSScriptRoot "reroute-audio\src"
$files = "adapter","basetopo","common","hw","kshelper","savedata","ToneGenerator","cable","minwavert","minwavertstream","mintopo",
         "MiniportAudioEngineNode","MiniportStreamAudioEngineNode","NewDelete","AudioModuleHelper","speakertopo","micintopo" | ForEach-Object { "$src\$_.cpp" }
& "$PSScriptRoot\tools\kmbuild.ps1" -Name "reroute-audio" -Sources $files -IncludeDirs @($src) `
  -Defines @("_USE_WAVERT_","_USE_IPortClsRuntimePower","PC_IMPLEMENTATION","DEBUG_LEVEL=DEBUGLVL_TERSE","_NEW_DELETE_OPERATORS_") `
  -OutDir (Join-Path $PSScriptRoot "_build\reroute-audio") -KeepGoing
