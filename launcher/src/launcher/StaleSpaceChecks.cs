// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Threading.Tasks;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void StaleSpaceChecks() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("staleSpace: " + what); };
        const long G = 1L << 30;
        var en = new Locale("en","en");
        Func<long,string> size = n => (n / G).ToString(System.Globalization.CultureInfo.InvariantCulture) + " GiB";
        need(StaleSpace.Line(en,size,"C:",100 * G,"C:",100 * G,0) == en.T("diskValue","100 GiB","C:") + ".","one volume: said once");
        string two = StaleSpace.Line(en,size,"D:",412 * G,"C:",38 * G,0);
        need(two == en.T("staleFreeShaders","412 GiB","D:") + " " + en.T("staleFreeDriver","38 GiB","C:"),"the cache on a second disk: each volume (" + two + ")");
        string old = StaleSpace.Line(en,size,"D:",412 * G,"C:",38 * G,3 * G);
        need(old.StartsWith(en.T("staleOldCache","3 GiB"),StringComparison.Ordinal) && old.EndsWith(two,StringComparison.Ordinal),"the previous generation first, when present");
        need(StaleSpace.Line(en,size,"D:",null,"C:",38 * G,0) == en.T("staleFreeDriver","38 GiB","C:") && StaleSpace.Line(en,size,"C:",null,"C:",null,0) == null
            && StaleSpace.Line(en,size,null,null,null,null,2 * G) == en.T("staleOldCache","2 GiB"),"a free space not given: left out, nothing guessed");
        need(StaleSpace.Root(@"D:\Kelvaroq\cache") == "D:" && StaleSpace.Root(null) == null && StaleSpace.Root("") == null && StaleSpace.Root("a|b") == null,"the volume of a folder");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            need(l.T("staleFreeShaders","412 GiB","D:").Contains("D:") && l.T("staleFreeDriver","38 GiB","C:").Contains("38 GiB") && l.T("staleOldCache","3 GiB").Contains("3 GiB"),"the words in " + code);
        }
        Console.WriteLine("staleSpace: one volume once, two volumes each with what it holds, the previous generation when present, unknown space left out");
    }
    internal static void StaleSpaceNoticeChecks(string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("staleSpace: " + what); };
        UiContext();
        bool still = Motion.Still; Motion.Still = true;
        try {
            var shell = ShellIn(home,new Preferences { onboarded = true, language = "en" });
            var games = new List<GameEntry> { new GameEntry { path = @"D:\Games\Stand-in\title.exe", title = "Stand-in", shaders = "needed" } };
            string root = StaleSpace.Root(shell.prefs.ActiveCache);
            var weighed = new TaskCompletionSource<long>(); weighed.SetResult(3L << 30);
            shell.oldCacheWeighed = weighed;
            shell.ReportOutdated(games,false);
            need(shell.outdatedSpace != null && shell.outdatedSpace.StartsWith(shell.T("staleOldCache",shell.Size(3L << 30)),StringComparison.Ordinal)
                && (root == null || shell.outdatedSpace.Contains(root)),"a new engine: the previous generation, then the cache's volume (" + shell.outdatedSpace + ")");
            shell.ReportOutdated(games,true);
            need(shell.outdatedSpace == null || !shell.outdatedSpace.Contains(shell.T("staleOldCache",shell.Size(3L << 30))),"a new driver: no previous generation");
            need(shell.outdatedLine == shell.T("shadersStaleDriver") + " " + shell.T("shadersAgainYou",1),"the notice's own line unchanged");
        } finally { Motion.Still = still; }
    }
}
}
