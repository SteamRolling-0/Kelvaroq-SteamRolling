// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.ComponentModel;

namespace Kelvaroq {
internal enum PageFileNotice { None, Fixed, Restart }
internal enum PageFileResult { Unchanged, Refused, Failed, Verified }

internal static class PageFileRestore {
    internal const string Switch = "KELVAROQ_PAGEFILE_RESTORE";
    internal static bool Enabled {
        get { return Product.Enabled(Switch) && Product.Enabled(CommitAdvice.Switch); }
    }

    internal static PageFileNotice Notice(string[] entries,bool pending,long? available) {
        if (!Enabled) return PageFileNotice.None;
        if (CommitAdvice.FixedBytes(entries) > 0)
            return !CommitAdvice.HeadroomOnly || CommitAdvice.Short(available) ? PageFileNotice.Fixed : PageFileNotice.None;
        return pending && Managed(entries) ? PageFileNotice.Restart : PageFileNotice.None;
    }

    static bool Managed(string[] entries) {
        if (entries == null || entries.Length == 0) return false;
        foreach (string entry in entries)
            if (CommitAdvice.FixedBytes(new[]{entry}) != 0) return false;
        return true;
    }

    const string Command = @"
$ErrorActionPreference = 'Stop'
$env:PSModulePath = $PSHOME + '\Modules'
try {
    $pc = Get-CimInstance -ClassName Win32_ComputerSystem
    $files = @(Get-CimInstance -ClassName Win32_PageFileSetting)
    if ($null -eq $pc.AutomaticManagedPagefile -or $pc.AutomaticManagedPagefile -or $files.Count -eq 0) { exit 2 }
    foreach ($file in $files) {
        if ($file.InitialSize -le 0 -or $file.InitialSize -ne $file.MaximumSize) { exit 2 }
    }
    Set-CimInstance -InputObject $pc -Property @{AutomaticManagedPagefile = $true}
    if ($true -ne (Get-CimInstance -ClassName Win32_ComputerSystem).AutomaticManagedPagefile) { exit 3 }
    foreach ($file in (Get-CimInstance -ClassName Win32_PageFileSetting)) {
        if ($file.InitialSize -gt 0 -and $file.InitialSize -eq $file.MaximumSize) {
            Set-CimInstance -InputObject $file -Property @{InitialSize = [uint32]0; MaximumSize = [uint32]0}
        }
    }
    foreach ($file in (Get-CimInstance -ClassName Win32_PageFileSetting)) {
        if ($file.InitialSize -ne 0 -or $file.MaximumSize -ne 0) { exit 3 }
    }
    if ($true -ne (Get-CimInstance -ClassName Win32_ComputerSystem).AutomaticManagedPagefile) { exit 3 }
} catch { exit 1 }
exit 0";

    internal static PageFileResult Restore(Func<string[]> read,Func<string,string,int> elevate,Func<long?> available) {
        if (!Enabled || Notice(read(),false,available()) != PageFileNotice.Fixed) return PageFileResult.Unchanged;
        int code;
        try { code = elevate(WindowsPowerShell.Executable,WindowsPowerShell.Arguments(Command)); }
        catch (Win32Exception e) { return e.NativeErrorCode == 1223 ? PageFileResult.Refused : PageFileResult.Failed; }
        if (code != 0 || !Managed(read())) return PageFileResult.Failed;
        return PageFileResult.Verified;
    }
}
}
