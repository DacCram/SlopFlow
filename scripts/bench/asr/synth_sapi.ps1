# Synthesize entity sentences with the built-in Windows SAPI voices -> 16 kHz mono 16-bit WAV.
# SYNTHETIC speech. Usage: synth_sapi.ps1 -Sentences <json> -OutDir <dir>
param([Parameter(Mandatory)][string]$Sentences, [Parameter(Mandatory)][string]$OutDir)
Add-Type -AssemblyName System.Speech
New-Item -ItemType Directory -Force $OutDir | Out-Null
$data = Get-Content -Raw -Encoding UTF8 $Sentences | ConvertFrom-Json
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voices = $s.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -like 'en-*' } | ForEach-Object { $_.VoiceInfo.Name }
$manifest = @()
foreach ($v in $voices) {
  $s.SelectVoice($v)
  $short = ($v -replace 'Microsoft ', '' -replace ' Desktop', '' -replace '\W', '').ToLower()
  for ($i = 0; $i -lt $data.sentences.Count; $i++) {
    $name = ('ent_{0}_{1:D2}.wav' -f $short, $i)
    $s.SetOutputToWaveFile((Join-Path $OutDir $name), $fmt)
    $s.Speak($data.sentences[$i])
    $s.SetOutputToNull()
    $manifest += [pscustomobject]@{ file = $name; voice = $v; text = $data.sentences[$i] }
  }
}
$manifest | ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $OutDir 'manifest.json')
Write-Host ("synthesized {0} clips with voices: {1}" -f $manifest.Count, ($voices -join ', '))
