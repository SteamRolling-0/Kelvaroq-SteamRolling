// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal static class CommitNowChecks {
    internal static void Run() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("commitNow: " + what); };
        const long G = 1L << 30;
        Func<long,string> gib = b => (b / (double)G).ToString("0.0",System.Globalization.CultureInfo.InvariantCulture) + " GiB";
        var en = new Locale("en");
        need(Requirements.CommitNow(16 * G - (300L << 20)) && Requirements.CommitNow(8 * G) && !Requirements.CommitNow(32 * G) && !Requirements.CommitNow(0),"which PCs");
        var managed = CommitAdvice.Check(16 * G,23100000000L,0,new[]{@"C:\pagefile.sys 0 0"},en);
        need(managed.State == CheckState.Ok && managed.Advice == null,"managed page file under pressure");
        var fixedFile = new[]{@"C:\pagefile.sys 4096 4096"};
        var row = CommitAdvice.Check(16 * G,20 * G,12 * G,fixedFile,en);
        need(row.Key == "commit" && row.State == CheckState.Warn && row.Advice.Contains("System managed size"),"short limit");
        need(CommitAdvice.Check(16 * G,0,0,fixedFile,en) == null,"unknown limit");
        var low = Requirements.SystemDiskCheck(700L << 20,"C:",en,gib);
        need(low != null && low.Key == "systemDisk" && low.State == CheckState.Warn && low.Value == en.T("diskValue",gib(700L << 20),"C:")
            && low.Advice == en.T("adviceSystemDisk",Requirements.SystemFreeWarnGiB),"the system drive at 0.7 GB");
        need(Requirements.SystemDiskCheck(19 * G,"C:",en,gib) != null && Requirements.SystemDiskCheck(20 * G,"C:",en,gib) == null
            && Requirements.SystemDiskCheck(25 * G,"C:",en,gib) == null && Requirements.SystemDiskCheck(null,"C:",en,gib) == null,"the system drive's threshold");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            need(l.T("adviceSystemDisk",20).Contains("20") && (code == "en" || l.T("adviceSystemDisk",20) != en.T("adviceSystemDisk",20)),"disk threshold in " + code);
        }
        Console.WriteLine("commitNow: page file management and independent system disk checks");
    }
}
}
