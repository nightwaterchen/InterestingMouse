# Start outside the deployment shell's Windows job tree. No resident launcher.
function Start-IndependentApplication {
    param(
        [Parameter(Mandatory=$true)][string]$Executable,
        [string]$Arguments = ''
    )
    $Executable = [IO.Path]::GetFullPath($Executable)
    $taskName = 'InterestingMouse-Rust-Launch-' + [guid]::NewGuid().ToString('N')
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $actionOptions = @{Execute=$Executable; WorkingDirectory=(Split-Path -Parent $Executable)}
    if ($Arguments) { $actionOptions.Argument = $Arguments }
    $action = New-ScheduledTaskAction @actionOptions
    $principal = New-ScheduledTaskPrincipal -UserId $sid -LogonType Interactive -RunLevel Highest
    $settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([timespan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -Priority 5
    $registered = $false
    try {
        Register-ScheduledTask -TaskName $taskName -Action $action -Principal $principal -Settings $settings -ErrorAction Stop | Out-Null
        $registered = $true
        $started = Get-Date
        Start-ScheduledTask -TaskName $taskName -ErrorAction Stop
        $deadline = $started.AddSeconds(20)
        $name = [IO.Path]::GetFileName($Executable)
        do {
            $matches = @(Get-CimInstance Win32_Process -Filter "Name = '$name'" | Where-Object {
                $_.ExecutablePath -eq $Executable -and $_.CreationDate -ge $started -and
                $_.CommandLine -notmatch '(?:^|\s)--watchdog(?:\s|$)' -and
                (-not $Arguments -or $_.CommandLine.EndsWith($Arguments, [StringComparison]::Ordinal))
            })
            if ($matches.Count -eq 1) { return $matches[0] }
            if ($matches.Count -gt 1) { throw 'Ambiguous independently launched application.' }
            Start-Sleep -Milliseconds 200
        } while ((Get-Date) -lt $deadline)
        throw 'Independent application did not start within 20 seconds.'
    } finally {
        # Deleting the task definition does not stop its running action.
        if ($registered) { Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction Stop }
    }
}
