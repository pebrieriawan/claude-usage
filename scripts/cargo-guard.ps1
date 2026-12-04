# Runs cargo and watches the memory of everything it starts: cargo, rustc,
# build scripts, the linker, tests. Over the limit (2 GB in total) it stops
# them all and says which process was the biggest.
#
#   powershell -ExecutionPolicy Bypass -File scripts\cargo-guard.ps1 build --release
#   powershell -ExecutionPolicy Bypass -File scripts\cargo-guard.ps1 test
#
# `test` runs with `-j 1` unless the call has a `-j` of its own.
# Exit code: cargo's, or 99 when the guard stopped it.
# CARGO_GUARD_MB sets another limit (to test the guard itself).

$ErrorActionPreference = 'Stop'
$limitMb = if ($env:CARGO_GUARD_MB) { [int]$env:CARGO_GUARD_MB } else { 2048 }
$cargoArgs = @($args)
if ($cargoArgs.Count -gt 0 -and $cargoArgs[0] -eq 'test' -and -not ($cargoArgs -match '^(-j|--jobs)')) {
    $rest = @($cargoArgs | Select-Object -Skip 1)
    $cargoArgs = @('test', '-j', '1') + $rest
}

# A job object holds cargo and every process below it, also ones whose parent
# has already ended. Closing it (Ctrl+C) ends them too.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class GuardJob {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr CreateJobObjectW(IntPtr attributes, string name);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32.dll")]
    static extern bool TerminateJobObject(IntPtr job, uint code);
    [DllImport("kernel32.dll")]
    static extern bool QueryInformationJobObject(IntPtr job, int kind, IntPtr info, int size, IntPtr got);
    [DllImport("kernel32.dll")]
    static extern bool SetInformationJobObject(IntPtr job, int kind, IntPtr info, int size);

    // JOBOBJECT_EXTENDED_LIMIT_INFORMATION, 64-bit: LimitFlags at 16.
    const int Extended = 9, ExtendedSize = 144;
    const int KillOnClose = 0x2000;

    public static IntPtr Create() {
        IntPtr job = CreateJobObjectW(IntPtr.Zero, null);
        IntPtr p = Marshal.AllocHGlobal(ExtendedSize);
        for (int i = 0; i < ExtendedSize; i++) Marshal.WriteByte(p, i, 0);
        Marshal.WriteInt32(p, 16, KillOnClose);
        SetInformationJobObject(job, Extended, p, ExtendedSize);
        Marshal.FreeHGlobal(p);
        return job;
    }

    public static bool Add(IntPtr job, IntPtr process) { return AssignProcessToJobObject(job, process); }
    public static void Stop(IntPtr job) { TerminateJobObject(job, 99); }

    public static int[] Pids(IntPtr job) {
        const int max = 512;
        int size = 8 + max * IntPtr.Size;
        IntPtr p = Marshal.AllocHGlobal(size);
        int[] pids = new int[0];
        if (QueryInformationJobObject(job, 3, p, size, IntPtr.Zero)) {
            pids = new int[Marshal.ReadInt32(p, 4)];
            for (int i = 0; i < pids.Length; i++) pids[i] = (int)Marshal.ReadIntPtr(p, 8 + i * IntPtr.Size);
        }
        Marshal.FreeHGlobal(p);
        return pids;
    }
}
'@

$start = New-Object Diagnostics.ProcessStartInfo
$start.FileName = (Get-Command cargo.exe).Source
$start.Arguments = (($cargoArgs | ForEach-Object { if ($_ -match '[\s"]') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ } }) -join ' ')
$start.WorkingDirectory = (Get-Location).Path
$start.UseShellExecute = $false

$job = [GuardJob]::Create()
$cargo = [Diagnostics.Process]::Start($start)
if (-not [GuardJob]::Add($job, $cargo.Handle)) {
    $cargo.Kill()
    throw 'The guard could not watch cargo; nothing was built.'
}

$peak = 0
$peakList = ''
while (-not $cargo.WaitForExit(100)) {
    $now = foreach ($id in [GuardJob]::Pids($job)) {
        try {
            $p = [Diagnostics.Process]::GetProcessById($id)
            [pscustomobject]@{ Name = $p.ProcessName; Mb = [int]($p.PrivateMemorySize64 / 1MB) }
        } catch { }  # It has just ended.
    }
    $total = [int]($now | Measure-Object Mb -Sum).Sum
    if ($total -gt $peak) {
        $peak = $total
        $peakList = ($now | Sort-Object Mb -Descending | Select-Object -First 4 |
            ForEach-Object { "$($_.Name) $($_.Mb) MB" }) -join ', '
    }
    if ($total -gt $limitMb) {
        [GuardJob]::Stop($job)
        $cargo.WaitForExit()
        [Console]::Out.WriteLine("cargo-guard: STOPPED at $total MB (limit $limitMb MB): $peakList")
        exit 99
    }
}
[Console]::Out.WriteLine("cargo-guard: peak $peak MB in total (limit $limitMb MB): $peakList")
exit $cargo.ExitCode
