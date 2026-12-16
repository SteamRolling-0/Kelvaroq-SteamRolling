// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void CheckCompleteHandover(Shell shell,GameEntry g,List<GameEntry> starts,Action wait,Action<bool,string> need) {
        string headless = Environment.GetEnvironmentVariable("KELVAROQ_TEST_HEADLESS");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_TEST_HEADLESS","1");
            need(Product.TestHeadless,"isolated headless profile");
            g.fullLeft = 1;
            need(shell.ResumeBackground(),"background preparation not selected");
            starts.Clear();
            bool queued = false;
            Precompile.RunProbe = (console,total) => {
                shell.Dispatcher.Invoke(new Action(delegate {
                    shell.Launch(g);
                    queued = shell.launchAfterWarm == g && shell.warmSkip;
                }));
                return new WarmupProgress { Done = total, Total = total, Skipped = shell.warmSkip };
            };
            shell.RunWarmup(g,true);
            wait();
            need(queued && shell.launchAfterWarm == null && starts.Count == 0,"Play request not handed back to the launcher");
            need(g.fullLeft == 0 && !g.fullChecked && CompleteDue(g),"Play during saving lost the pending check");
            need(g.prepRetries == null || !g.prepRetries.ContainsKey(Product.Version),"Play consumed an automatic retry");
            need(shell.ResumeBackground() && starts.Count == 1 && shell.warmFull,"background check after Play");
            starts.Clear();
            Precompile.CheckProbe = (console,scope) => 0;
            shell.RunWarmup(g,true);
            wait();
            need(g.fullChecked && !CompleteDue(g) && starts.Count == 0,"final check did not settle Complete");
        } finally { Environment.SetEnvironmentVariable("KELVAROQ_TEST_HEADLESS",headless); }
    }

    sealed class WarmFixtureProgress : IProgress<WarmupProgress> {
        internal string Acknowledged;
        internal bool SawTail, SawSaving, SawSnapshot;
        public void Report(WarmupProgress value) {
            if (value.Done == 104995 && value.Total == 105053) {
                SawSnapshot = true;
                File.WriteAllText(Acknowledged + ".counts","counts");
            }
            if (value.Done == 104996 && value.Total == 105053) SawTail = true;
            if (value.Finishing) {
                SawSaving = true;
                File.WriteAllText(Acknowledged,"saving");
            }
        }
    }

    static void CheckWarmProcess(string root) {
        string script = Path.Combine(root,"progress.ps1");
        File.WriteAllText(script,@"$ErrorActionPreference = 'Stop'
if ($env:WARM_FIXTURE_LIVE -eq '1') {
    [Console]::WriteLine('precompile 1 105053 0')
    $json = '{""schema"":1,""pid"":' + $PID + ',""phase"":""building"",""done"":104995,""total"":105053,""failed"":0}'
    [IO.File]::WriteAllText($env:KELVAROQ_PRECOMPILE_PROGRESS,$json)
    $limit = [DateTime]::UtcNow.AddSeconds(12)
    while (-not [IO.File]::Exists($env:WARM_FIXTURE_ACK + '.counts')) {
        if ([DateTime]::UtcNow -gt $limit) { exit 3 }
        Start-Sleep -Milliseconds 50
    }
}
[Console]::WriteLine('precompile 104996 105053 0')
[IO.File]::WriteAllText($env:KELVAROQ_PRECOMPILE_PROGRESS,'{""schema"":1,""phase"":""saving"",""eta_ms"":0}')
$limit = [DateTime]::UtcNow.AddSeconds(12)
while (-not [IO.File]::Exists($env:WARM_FIXTURE_ACK)) {
    if ([DateTime]::UtcNow -gt $limit) { exit 3 }
    Start-Sleep -Milliseconds 50
}
[Console]::Error.WriteLine('precompile: summary: 105053 jobs, 104996 made, 57 failed (shader container missing from created-shaders.bin: 57; translation failed: 0)')
[Console]::WriteLine('precompile 105053 105053 0')
");
        var progress = new WarmFixtureProgress { Acknowledged = Path.Combine(root,"observed") };
        var start = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe"),
            "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"" + script + "\"") {
            UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true
        };
        start.EnvironmentVariables["WARM_FIXTURE_ACK"] = progress.Acknowledged;
        start.EnvironmentVariables["WARM_FIXTURE_LIVE"] = WarmSnapshot.Live ? "1" : "0";
        var result = Precompile.RunProcess(start,105053,0,false,false,progress,() => false,new Precompile.EngineLog(null,"fixture"));
        if (WarmSnapshot.Live && !progress.SawSnapshot) throw new InvalidOperationException("warmTail: snapshot not displayed");
        if (!progress.SawTail || !progress.SawSaving || !Precompile.Whole(result) || result.Done != result.Total
            || result.Missing != 57 || result.Counted != 0 || result.Total - result.Missing != 104996)
            throw new InvalidOperationException("warmTail: deferred work or saving signal lost");
    }

    internal static void WarmTailChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("warmTail: " + what); };
        string previous = Environment.GetEnvironmentVariable(WarmSnapshot.Switch);
        UiContext();
        try {
            Environment.SetEnvironmentVariable(WarmSnapshot.Switch,null);
            need(WarmSnapshot.Enabled,"default");
            var p = new Preferences { onboarded = true, language = "en", prepLevel = "essential", data = Path.Combine(root,"data"), cache = Path.Combine(root,"cache") };
            var shell = new Shell(home,p,false);
            var g = new GameEntry { path = Path.Combine(root,"fixture.exe"), shaders = "ready", prepPartial = true, fullWanted = true };
            p.library.Add(g);
            shell.art[g.path] = Art.None;
            shell.warmGame = shell.bgWarm = g;
            shell.warmFull = true;
            shell.warmStart = shell.warmBegan = shell.Now.AddMinutes(-7);
            shell.warmValue = Precompile.Parse("precompile 104996 105053 0");
            shell.warmValue.EtaMs = 1000;
            shell.warmClock.Add(420,104996);
            shell.Go("warmup");
            need(shell.warmRow.Percent.Text == 0.99.ToString("P0",shell.locale.Culture) && shell.WarmFraction() == 0.99,"active tail reached 100%");
            need(shell.warmRow.Step.Text.Contains("57 remaining") && shell.warmRow.Eta.Text.Contains(shell.T("warmUnknownTime")),"tail count or ETA");
            shell.warmValue.Done = 105052;
            shell.UpdateWarm();
            need(shell.warmRow.Step.Text.Contains("1 remaining"),"last pipeline");
            shell.warmHadRead = true; shell.warmBefore = 20000;
            need(shell.WarmFraction() == 0.99,"resumed run with reading");
            shell.warmHadRead = false; shell.warmBefore = 0;
            Environment.SetEnvironmentVariable(WarmSnapshot.Switch,"0");
            need(shell.WarmPercent() == 1.0.ToString("P0",shell.locale.Culture) && shell.WarmEta().Contains(shell.T("timeLeft",shell.Duration(1))),"legacy display");
            Environment.SetEnvironmentVariable(WarmSnapshot.Switch,"1");
            shell.warmValue.Done = 60000; shell.warmValue.EtaMs = 62000;
            need(shell.WarmEta().Contains(shell.T("timeLeft",shell.Duration(62))) == !WarmSnapshot.Live,"estimate switch");
            shell.warmStart = shell.warmStart.AddMinutes(-3);
            shell.warmClock.Add(600,60000);
            shell.warmStart = shell.warmStart.AddMinutes(-1);
            shell.warmClock.Add(660,60000);
            EnginePidsProbe = () => new int[0];
            shell.PrepGuardTick();
            need(WarmSnapshot.Live ? shell.warmRow.Count.Text.Contains("00:01:") : shell.warmRow.Eta.Text.Contains(shell.T("warmUnknownTime")),
                "repeated counters kept a stale estimate");
            shell.warmValue.Done = shell.warmValue.Total;
            double before = (shell.Now-shell.WarmBegan).TotalSeconds;
            shell.UpdateWarm();
            double after = (shell.Now-shell.WarmBegan).TotalSeconds;
            Func<double,string> elapsed = seconds => shell.T("elapsed",WarmSnapshot.Live ? WarmDuration(seconds) : shell.Duration(seconds));
            need(shell.warmRow.Step.Text.Contains(shell.T("warmFinalizing")) && shell.WarmFraction() == 0.99
                && (shell.warmRow.Eta.Text == elapsed(before) || shell.warmRow.Eta.Text == elapsed(after)),"waiting for process exit");
            var play = shell.warmRow.Play;
            need(play != null && play.IsEnabled,"Play unavailable during finalization");
            play.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            need(shell.launchAfterWarm == g && shell.warmSkip && shell.warmThenPlay == null && !play.IsEnabled,"Play failed to request a handover");
            var shortRun = Precompile.Parse("precompile 104996 105053 0");
            bool rejected = false;
            try { Precompile.Outcome(0,null,shortRun); } catch (Problem e) { rejected = e.Message == "warmupFailed"; }
            need(rejected,"clean exit with unaccounted work accepted");
            shortRun.Skipped = true;
            need(!Precompile.Whole(Precompile.Outcome(0,null,shortRun)),"pause marked complete");
            CheckWarmProcess(root);
            Console.WriteLine("warmTail: tail, stale ETA, saving, Play, deferred work and premature exit");
        } finally { EnginePidsProbe = null; Environment.SetEnvironmentVariable(WarmSnapshot.Switch,previous); }
    }
}
}
