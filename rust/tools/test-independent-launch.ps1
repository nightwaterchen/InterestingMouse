param(
    [Parameter(Mandatory=$true)][string]$ProbeExecutable,
    [Parameter(Mandatory=$true)][string]$OutputDirectory,
    [ValidateSet('test','direct','independent','service')][string]$Mode = 'test'
)
$ErrorActionPreference = 'Stop'
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
$env:TEMP = Join-Path $OutputDirectory 'temp'
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Path $env:TEMP -Force | Out-Null
$pwsh = (Get-Process -Id $PID).Path
. (Join-Path $PSScriptRoot 'start-independent.ps1')
function Runner-Arguments([string]$ChildMode, [string]$Directory) {
    '-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "'+$PSCommandPath+'" -ProbeExecutable "'+$ProbeExecutable+'" -OutputDirectory "'+$Directory+'" -Mode '+$ChildMode
}
if ($Mode -in @('direct','service')) {
    $data = Join-Path $OutputDirectory 'data with spaces'
    $main = Start-Process -FilePath $ProbeExecutable -ArgumentList @('wait',('"'+$data+'"')) -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 300
    $watchdog = Start-Process -FilePath $ProbeExecutable -ArgumentList @('--watchdog',$main.Id,'--data-dir',('"'+$data+'"')) -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 500
    [ordered]@{runnerPid=$PID;runnerParent=(Get-CimInstance Win32_Process -Filter "ProcessId=$PID").ParentProcessId;mainPid=$main.Id;watchdogPid=$watchdog.Id} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutputDirectory 'ready.json') -Encoding utf8
    Start-Sleep -Seconds 55
    exit
}
if ($Mode -eq 'independent') {
    Start-IndependentApplication -Executable $pwsh -Arguments (Runner-Arguments service $OutputDirectory) | Select-Object ProcessId,ParentProcessId,ExecutablePath,CommandLine | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutputDirectory 'launch.json') -Encoding utf8
    Start-Sleep -Seconds 55
    exit
}

Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class LaunchJobTest {
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] public struct STARTUPINFO {
  public uint cb; public string reserved,desktop,title; public uint x,y,xSize,ySize,xChars,yChars,fill,flags;
  public ushort show,reservedSize; public IntPtr reserved2,input,output,error;
 }
 [StructLayout(LayoutKind.Sequential)] public struct PROCESS_INFORMATION {public IntPtr process,thread;public uint pid,tid;}
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateJobObjectW(IntPtr attributes,string name);
 [DllImport("kernel32.dll",SetLastError=true)] static extern bool SetInformationJobObject(IntPtr job,int kind,IntPtr info,uint size);
 [DllImport("kernel32.dll",SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr job,IntPtr process);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcessW(string app,StringBuilder command,IntPtr pa,IntPtr ta,bool inherit,uint flags,IntPtr environment,string directory,ref STARTUPINFO startup,out PROCESS_INFORMATION process);
 [DllImport("kernel32.dll",SetLastError=true)] static extern uint ResumeThread(IntPtr thread);
 [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr handle);
 [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr process,uint code);
 public static IntPtr Start(string executable,string arguments) {
  IntPtr job=CreateJobObjectW(IntPtr.Zero,null), info=Marshal.AllocHGlobal(144);
  if(job==IntPtr.Zero) throw new System.ComponentModel.Win32Exception();
  try {
   Marshal.Copy(new byte[144],0,info,144);
   Marshal.WriteInt32(info,16,0x2800); // BREAKAWAY_OK | KILL_ON_JOB_CLOSE
   if(!SetInformationJobObject(job,9,info,144)) throw new System.ComponentModel.Win32Exception();
   STARTUPINFO startup=new STARTUPINFO(); startup.cb=(uint)Marshal.SizeOf(startup);
   PROCESS_INFORMATION child;
   if(!CreateProcessW(executable,new StringBuilder("\""+executable+"\" "+arguments),IntPtr.Zero,IntPtr.Zero,false,0x08000004,IntPtr.Zero,null,ref startup,out child)) throw new System.ComponentModel.Win32Exception();
   try {
    if(!AssignProcessToJobObject(job,child.process)) {TerminateProcess(child.process,1);throw new System.ComponentModel.Win32Exception();}
    if(ResumeThread(child.thread)==0xffffffff) {TerminateProcess(child.process,1);throw new System.ComponentModel.Win32Exception();}
   } finally {CloseHandle(child.thread);CloseHandle(child.process);}
   return job;
  } catch {CloseHandle(job);throw;} finally {Marshal.FreeHGlobal(info);}
 }
}
"@
$checks = [Collections.Generic.List[object]]::new()
$cleanup = [Collections.Generic.List[int]]::new()
function Check([string]$Name,[bool]$Condition) {
    $checks.Add([ordered]@{name=$Name;passed=$Condition})
    if (-not $Condition) { throw "Check failed: $Name" }
}
try {
    foreach ($variant in @('direct','independent')) {
        $directory = Join-Path $OutputDirectory $variant
        $job = [LaunchJobTest]::Start($pwsh,(Runner-Arguments $variant $directory))
        try {
            $readyPath = Join-Path $directory 'ready.json'
            $launchPath = Join-Path $directory 'launch.json'
            $deadline = (Get-Date).AddSeconds(25)
            do {
                if ((Test-Path -LiteralPath $readyPath) -and ($variant -eq 'direct' -or (Test-Path -LiteralPath $launchPath))) { break }
                Start-Sleep -Milliseconds 200
            } while ((Get-Date) -lt $deadline)
            Check "$variant launch ready" (Test-Path -LiteralPath $readyPath)
            $ready = Get-Content -LiteralPath $readyPath -Raw | ConvertFrom-Json
            $main = Get-Process -Id $ready.mainPid -ErrorAction Stop
            $watchdog = Get-Process -Id $ready.watchdogPid -ErrorAction Stop
            $cleanup.Add($ready.mainPid); $cleanup.Add($ready.watchdogPid); $cleanup.Add($ready.runnerPid)
        } finally { [LaunchJobTest]::CloseHandle($job) | Out-Null }
        Start-Sleep -Seconds 2
        $main.Refresh(); $watchdog.Refresh()
        if ($variant -eq 'direct') {
            Check 'old launch: closing owner job terminates both processes' ($main.HasExited -and $watchdog.HasExited)
            $log = Get-Content -LiteralPath (Join-Path $directory 'data with spaces\crash.log') -Raw
            Check 'old launch reproduces silent joint exit' ($log -notmatch 'PARENT_EXIT|EXIT code=|CRASH kind=')
        } else {
            Check 'independent launch survives owner job closure' (-not $main.HasExited -and -not $watchdog.HasExited)
            $launch = Get-Content -LiteralPath $launchPath -Raw | ConvertFrom-Json
            Check 'independent launcher preserves spaced arguments' ($launch.CommandLine.Contains($directory))
            Check 'temporary launch task removed' (@(Get-ScheduledTask -TaskName 'InterestingMouse-Rust-Launch-*' -ErrorAction SilentlyContinue).Count -eq 0)
        }
    }
    [ordered]@{success=$true;checks=$checks;completedAt=(Get-Date).ToString('o')} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $OutputDirectory 'result.json') -Encoding utf8
} catch {
    [ordered]@{success=$false;error=$_.Exception.Message;checks=$checks} | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $OutputDirectory 'result.json') -Encoding utf8
    throw
} finally {
    foreach ($childId in $cleanup) { Stop-Process -Id $childId -Force -ErrorAction SilentlyContinue }
}
