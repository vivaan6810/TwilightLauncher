$ErrorActionPreference = 'Stop'
$from = $env:TWILIGHT_UPDATE_FROM
$to = $env:TWILIGHT_UPDATE_TO
$failure = $env:TWILIGHT_UPDATE_FAILURE
# A process exit releases this cross-instance lock even after an interrupted update.
$lock = [IO.File]::Open($env:TWILIGHT_UPDATE_LOCK, 'OpenOrCreate', 'ReadWrite', 'None')
$name = [IO.Path]::GetFileNameWithoutExtension($to)
# Every window from this installation holds the executable open, not only the one
# that started the update. Replacing it while another one runs fails, so the helper
# waits for all of them and gives up long after a person would have closed them.
function Holders {
    @(Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object {
        try { $_.Path -eq $to } catch { $false }
    })
}
try {
    [IO.File]::WriteAllText($failure, 'Replacement did not complete.')
    [Console]::WriteLine('ready')
    [Console]::Out.Flush()
    Wait-Process -Id $env:TWILIGHT_UPDATE_PID -ErrorAction SilentlyContinue
    $deadline = (Get-Date).AddMinutes(10)
    while ((Get-Date) -lt $deadline -and (Holders).Count -gt 0) {
        Start-Sleep -Seconds 1
    }
    if ((Get-FileHash -LiteralPath $from -Algorithm SHA256).Hash -ne $env:TWILIGHT_UPDATE_DIGEST) {
        throw 'Staged update verification failed.'
    }
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        try {
            [IO.File]::Replace($from, $to, [NullString]::Value)
            break
        } catch [System.IO.IOException] {
            if ($attempt -eq 29) { throw }
            Start-Sleep -Seconds 1
        }
    }
    [IO.File]::Delete($failure)
} catch {
    # A failed attempt must not leave a full binary behind for every retry.
    if (Test-Path -LiteralPath $from) {
        Remove-Item -LiteralPath $from -Force -ErrorAction SilentlyContinue
    }
    exit 1
} finally {
    $lock.Dispose()
}
