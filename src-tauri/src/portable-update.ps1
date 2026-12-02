$ErrorActionPreference = 'Stop'
$from = $env:TWILIGHT_UPDATE_FROM
$to = $env:TWILIGHT_UPDATE_TO
$failure = $env:TWILIGHT_UPDATE_FAILURE
# A process exit releases this cross-instance lock even after an interrupted update.
$lock = [IO.File]::Open($env:TWILIGHT_UPDATE_LOCK, 'OpenOrCreate', 'ReadWrite', 'None')
try {
    [IO.File]::WriteAllText($failure, 'Portable replacement did not complete.')
    [Console]::WriteLine('ready')
    [Console]::Out.Flush()
    Wait-Process -Id $env:TWILIGHT_UPDATE_PID -ErrorAction SilentlyContinue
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
    exit 1
} finally {
    $lock.Dispose()
}
