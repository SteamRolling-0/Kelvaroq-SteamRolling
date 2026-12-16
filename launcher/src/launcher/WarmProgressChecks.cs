// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void WarmProgressChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,reason) => {
            if (!ok) throw new InvalidOperationException("warmProgress: " + reason);
        };
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,true);
        Demo.Fill(p);
        p.essentialRate = 3; p.prepRate = 50;
        shell.warmGame = p.library[0];
        shell.warmStart = shell.warmBegan = Demo.Clock.AddMinutes(-7);
        shell.warmValue = new WarmupProgress { Done = 1, Total = 10000, EtaMs = 1000 };
        shell.warmClock.Add(120,1);
        shell.Go("warmup");
        need(shell.WarmEta() == shell.T("elapsed","00:07:00"),"unreliable estimate");
        need(shell.LevelNotes().All(x => x == null),"prior rates displayed during compilation");
        need(shell.WarmCount().Contains(shell.T("warmIdle","00:05:00")),"silent interval");
        var label = shell.warmRow.Count.Parent as FrameworkElement;
        need(label != null && label.Visibility == Visibility.Visible && !shell.warmDetails,"counter hidden");
        shell.warmHadRead = true;
        shell.ShowWarmProgress(new WarmupProgress { Done = 5000, Total = 10000, EtaMs = 2000 });
        need(shell.WarmFraction() == 0.5 && shell.WarmCount() == shell.T("pipelines",shell.Grouped(5000),shell.Grouped(10000)),
            "counter did not resume");
        need(shell.WarmEta() == shell.T("elapsed","00:07:00"),"unstable rate shown");
        Environment.SetEnvironmentVariable("KELVAROQ_WARMUP_PROGRESS","0");
        try { need(shell.WarmEta().Contains(shell.T("timeLeft",shell.Duration(2))),"legacy estimate"); }
        finally { Environment.SetEnvironmentVariable("KELVAROQ_WARMUP_PROGRESS",null); }

        int calls = 0, latest = 0;
        var feed = new WarmFeed<int>(n => { calls++; latest = n; });
        using (feed) {
            Task.Run(delegate { for (int i = 1; i <= 100000; i++) feed.Report(i); }).Wait();
            need(calls == 0,"worker touched the UI");
            Pump(() => calls > 0,3000);
            need(calls == 1 && latest == 100000,"burst not coalesced");
            feed.Report(100001);
        }
        feed.Report(100002);
        feed.Dispose();
        need(calls == 2 && latest == 100001,"late update escaped its phase");
        bool drew = false;
        var interrupted = shell.ObserveWarm<int,int>(n => {
            drew = true;
            throw new InvalidOperationException("closed view");
        },report => { report.Report(1); return 17; });
        Pump(() => interrupted.IsCompleted,3000);
        need(drew && interrupted.Status == TaskStatus.RanToCompletion && interrupted.Result == 17,"draw failure stopped the worker");

        const string prefix = @"{""schema"":1,""pid"":11,""phase"":""building"",""total"":100,""failed"":0,""done"":";
        var snapshot = WarmSnapshot.Parse(prefix + "32}");
        need(snapshot.Advance(11,10,100) == 32 && snapshot.Advance(11,40,100) == 40,"stale snapshot");
        need(snapshot.Advance(12,10,100) == 10 && snapshot.Advance(11,10,101) == 10,"foreign snapshot");
        foreach (var tail in new[]{"","-1}","100}","101}","99999999999999999}","null}"})
            need(WarmSnapshot.Parse(prefix + tail).Advance(11,10,100) == 10,"invalid count");
        string file = Path.Combine(home,"progress.json");
        File.WriteAllText(file,prefix + "33}" + new string(' ',20000));
        need(WarmSnapshot.Read(file).Advance(11,10,100) == 10,"oversized snapshot");
        Console.WriteLine("warmProgress: elapsed time, stalled counter, resume, burst and invalid snapshots");
    }
}
}
