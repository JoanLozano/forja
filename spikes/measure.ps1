# Lanza un prototipo del spike y muestrea su memoria cada 100 ms.
# Uso: .\measure.ps1 -Exe <ruta> -Dir <carpeta> [-File <archivo>] [-Seconds 5] [-Bench]
# Sin -Bench el proceso queda en reposo y se cierra a los -Seconds segundos.
# Con -Bench se pasa SPIKE_BENCH y el prototipo se cierra solo.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [Parameter(Mandatory)] [string] $Dir,
    [string] $File = "",
    [int] $Seconds = 5,
    [switch] $Bench
)

# Compatible con Windows PowerShell 5.1 (sin ArgumentList).
$arguments = '"' + $Dir + '"'
if ($File) { $arguments += ' "' + $File + '"' }
$psi = New-Object Diagnostics.ProcessStartInfo $Exe, $arguments
$psi.UseShellExecute = $false
$psi.RedirectStandardError = $true
if ($Bench) { $psi.EnvironmentVariables['SPIKE_BENCH'] = "$Seconds" }

$p = [Diagnostics.Process]::Start($psi)
$errTask = $p.StandardError.ReadToEndAsync()
$peakWs = 0; $peakPriv = 0; $lastWs = 0; $lastPriv = 0
$deadline = (Get-Date).AddSeconds($Seconds + 30)
while (-not $p.HasExited) {
    try {
        $p.Refresh()
        $lastWs = $p.WorkingSet64; $lastPriv = $p.PrivateMemorySize64
        $peakWs = [math]::Max($peakWs, $lastWs); $peakPriv = [math]::Max($peakPriv, $lastPriv)
    } catch {}
    if (-not $Bench -and $p.StartTime.AddSeconds($Seconds) -lt (Get-Date)) { $p.Kill(); break }
    if ((Get-Date) -gt $deadline) { $p.Kill(); Write-Warning "tiempo agotado"; break }
    Start-Sleep -Milliseconds 100
}
$p.WaitForExit()
$stderr = $errTask.Result.Trim() -replace "`r?`n", " "
"{0,-12} ws_final={1,7:N1} MB ws_pico={2,7:N1} MB privada_final={3,7:N1} MB privada_pico={4,7:N1} MB | {5}" -f `
    ($(if ($File) { Split-Path $File -Leaf } else { "(vacio)" }) + $(if ($Bench) { "+bench" } else { "" })),
    ($lastWs / 1MB), ($peakWs / 1MB), ($lastPriv / 1MB), ($peakPriv / 1MB), $stderr
