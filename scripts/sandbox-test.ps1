# Acceptance test of a release deckd.exe in Windows Sandbox (fresh Windows: no Ulanzi Studio, no deck,
# no NVIDIA, no network). Usage: .\scripts\sandbox-test.ps1 [-Exe path\to\deckd.exe]
# Opens a Sandbox window, runs the checks inside, closes it and prints results.txt.
param([string]$Exe = (Join-Path (Split-Path $PSScriptRoot -Parent) 'target-release\release\deckd.exe'))
$ErrorActionPreference = 'Stop'
$work = Join-Path $env:TEMP "deckd-sandbox-$PID"
New-Item -ItemType Directory -Force $work | Out-Null
Copy-Item $Exe "$work\deckd.exe"
Copy-Item -Recurse (Join-Path (Split-Path $PSScriptRoot -Parent) 'tests\fixtures\ulanzi') "$work\ulanzi"

@'
$here = $PSScriptRoot
$out = Join-Path $here 'results.txt'
function Note($s) { Add-Content -Path $out -Value $s }
Set-Content -Path $out -Value "== deckd sandbox test $(Get-Date -Format s)"
$log = "$env:LOCALAPPDATA\deckd\deckd.log"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
function Proc { Get-Process deckd -ErrorAction SilentlyContinue | Select-Object -First 1 }

# 1. First start by hand, no Ulanzi profile, no deckd.toml: tray + setup server, waits for a profile.
$p = Start-Process (Join-Path $here 'deckd.exe') -PassThru
Start-Sleep 6
Note "1 first start: running=$(-not $p.HasExited)"
$listen = Get-NetTCPConnection -OwningProcess $p.Id -State Listen -ErrorAction SilentlyContinue | Where-Object LocalAddress -eq '127.0.0.1'
Note "  setup server on 127.0.0.1: $([bool]$listen) port=$($listen.LocalPort)"
if ($listen) {
    try { Invoke-WebRequest "http://127.0.0.1:$($listen.LocalPort)/" -UseBasicParsing | Out-Null; Note '  GET / without token: 200 (WRONG)' }
    catch { Note "  GET / without token: $($_.Exception.Response.StatusCode.value__)" }
    try { Invoke-WebRequest "http://127.0.0.1:$($listen.LocalPort)/api/status" -UseBasicParsing | Out-Null; Note '  GET /api/status without token: 200 (WRONG)' }
    catch { Note "  GET /api/status without token: $($_.Exception.Response.StatusCode.value__)" }
}
Note ((Get-Content $log -Tail 3) -join "`n")

# 2. A profile appears while deckd waits (user set up Ulanzi Studio): deckd picks it up without restart.
$ulz = "$env:APPDATA\Ulanzi\UlanziDeck"
New-Item -ItemType Directory -Force $ulz | Out-Null
Copy-Item -Recurse -Force (Join-Path $here 'ulanzi\*') $ulz
Start-Sleep 8
$mem = if (-not $p.HasExited) { [math]::Round((Get-Process -Id $p.Id).WorkingSet64 / 1MB, 1) } else { 'exited' }
Note "2 profile appears: running=$(-not $p.HasExited) memMB=$mem"
Note ((Get-Content $log -Tail 4) -join "`n")

# 3. Second start (by hand) exits at once, one deckd stays.
$p2 = Start-Process (Join-Path $here 'deckd.exe') -PassThru -Wait
Note "3 second instance: exit $($p2.ExitCode); deckd processes=$(@(Get-Process deckd -ErrorAction SilentlyContinue).Count)"
Stop-Process -Id $p.Id -Force

# 4. Autostart entry carries --autostart; uninstall restores Ulanzi's entry.
New-ItemProperty -Path $run -Name UlanziDeck -Value '"C:\Program Files (x86)\Ulanzi Studio\UlanziDeck.exe" --autorun' -Force | Out-Null
Start-Process (Join-Path $here 'deckd.exe') -ArgumentList '--install' -Wait
Note "4 install: deckd=$((Get-ItemProperty $run).deckd); UlanziDeck present=$([bool](Get-ItemProperty $run).UlanziDeck)"
Start-Process "$env:LOCALAPPDATA\deckd\deckd.exe" -ArgumentList '--uninstall' -Wait
Note "  uninstall: deckd present=$([bool](Get-ItemProperty $run).deckd); UlanziDeck=$((Get-ItemProperty $run).UlanziDeck)"
Note '== done'
Stop-Computer -Force
'@ | Set-Content "$work\test.ps1" -Encoding utf8

@"
<Configuration>
  <Networking>Disable</Networking>
  <vGPU>Disable</vGPU>
  <MappedFolders><MappedFolder><HostFolder>$work</HostFolder><SandboxFolder>C:\sbx</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder></MappedFolders>
  <LogonCommand><Command>powershell -ExecutionPolicy Bypass -File C:\sbx\test.ps1</Command></LogonCommand>
</Configuration>
"@ | Set-Content "$work\test.wsb" -Encoding utf8

Start-Process "$work\test.wsb"
$r = "$work\results.txt"
for ($i = 0; $i -lt 60; $i++) {
    if ((Test-Path $r) -and (Select-String -Path $r -Pattern '== done' -Quiet)) { break }
    Start-Sleep 5
}
Get-Content $r
# The Sandbox releases the mapped folder a few seconds after it closed.
for ($i = 0; $i -lt 12 -and (Test-Path $work); $i++) { Start-Sleep 5; Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
