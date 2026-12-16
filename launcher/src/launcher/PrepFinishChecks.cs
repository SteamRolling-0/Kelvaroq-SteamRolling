// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void FinishNeed(bool ok,string reason) {
        if (!ok) throw new InvalidOperationException("prepFinish: " + reason);
    }

    static void FinishWait(Func<bool> ready,string stage) {
        var timer = Stopwatch.StartNew();
        while (!ready()) {
            if (timer.Elapsed.TotalSeconds > 20) throw new TimeoutException("prepFinish: " + stage);
            var frame = new DispatcherFrame();
            Dispatcher.CurrentDispatcher.BeginInvoke(DispatcherPriority.Background,new Action(delegate { frame.Continue = false; }));
            Dispatcher.PushFrame(frame);
            Thread.Sleep(10);
        }
    }

    static string[] FinishLog(string home) {
        return (Snapshot(Path.Combine(home,"launcher.log")) ?? "").Split('\n').Where(line => line.Contains("Complete pass ")).ToArray();
    }

    static ProcessStartInfo FinishChild(string folder,string mode) {
        string script = Path.Combine(folder,"counters.ps1");
        File.WriteAllText(script,@"$ErrorActionPreference = 'Stop'
function Wait-ForStep($step) {
    $limit = [DateTime]::UtcNow.AddSeconds(15)
    while (-not [IO.File]::Exists((Join-Path $env:FIXTURE_DIR $step))) {
        if ([DateTime]::UtcNow -gt $limit) { exit 8 }
        Start-Sleep -Milliseconds 20
    }
}
if ($env:FIXTURE_MODE -eq 'late') {
    [Console]::WriteLine('precompile 999 1000 0')
    Wait-ForStep 'save'
    [IO.File]::WriteAllText($env:KELVAROQ_PRECOMPILE_PROGRESS,'{""phase"":""done""}')
    Wait-ForStep 'counter'
}
if ($env:FIXTURE_MODE -eq 'short') { [Console]::WriteLine('precompile 999 1000 0'); exit 0 }
[Console]::WriteLine('precompile 1000 1000 0')
if ($env:FIXTURE_MODE -eq 'late' -or $env:FIXTURE_MODE -eq 'pause') { Wait-ForStep 'exit' }
if ($env:FIXTURE_MODE -eq 'error') { exit 4 }
[Console]::Error.WriteLine('precompile: summary: 1000 jobs, 943 made, 57 failed (shader container missing from created-shaders.bin: 57)')
exit 0
");
        var start = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe"),
            "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"" + script + "\"") {
            UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true,
            RedirectStandardOutput = true, RedirectStandardError = true
        };
        start.EnvironmentVariables["FIXTURE_DIR"] = folder;
        start.EnvironmentVariables["FIXTURE_MODE"] = mode;
        return start;
    }

    static Preferences CheckFinishPass(string folder,string path,string mode,string setting,Preferences saved = null) {
        Environment.SetEnvironmentVariable(PrepFinishState.Switch,setting);
        var process = Process.GetCurrentProcess();
        var cpu = process.TotalProcessorTime;
        long memory = process.PrivateMemorySize64;
        string profile = Path.Combine(folder,"profile");
        Directory.CreateDirectory(profile);
        var p = saved ?? new Preferences { onboarded = true, language = "en", prepLevel = "complete",
            data = Path.Combine(folder,"data"), cache = Path.Combine(folder,"cache") };
        p.Validate(profile);
        var shell = new Shell(profile,p,false);
        var g = shell.AddGame(path);
        shell.art[g.path] = Art.None;
        if (saved == null) {
            g.shaders = "ready"; g.fullWanted = true; g.fullChecked = true; g.fullLeft = 1000;
        } else FinishNeed(CompleteDue(g) && !g.fullChecked && g.fullLeft == 0,"reopen needs a count");
        bool resume = mode == "resume", pause = mode == "pause", late = mode == "late";
        bool error = mode == "error" || mode == "short";
        int starts = 0, releases = 0, counts = 0, processes = 0;
        string failure = null;
        BackgroundProbe = x => starts++;
        Precompile.CheckProbe = (console,scope) => { counts++; return resume ? 0 : 1000; };
        Precompile.RunStartProbe = () => { processes++; return FinishChild(folder,mode); };
        shell.CliWarmEnded = (x,why) => { releases++; failure = why; };
        FinishNeed(shell.ResumeBackground() && shell.warmFull && shell.bgWarm == g,"Complete selected");
        shell.Go("warmup");
        shell.RunWarmup(g,true);
        Func<string,bool> logged = stage => FinishLog(profile).Any(s => s.Contains("Complete pass " + stage + " "));
        Action<string> signal = step => File.WriteAllText(Path.Combine(folder,step),"ok");
        if (late) {
            FinishWait(() => shell.warmValue.Done == 999 && logged("tail"),"tail");
            Environment.SetEnvironmentVariable(WarmSnapshot.Switch,"0");
            shell.UpdateWarm();
            FinishNeed(shell.warmRow.Percent.Text == 1.0.ToString("P0",shell.locale.Culture)
                && CompleteDue(g) && releases == 0,"rounded 100% still has work");
            Environment.SetEnvironmentVariable(WarmSnapshot.Switch,"1");
            shell.UpdateWarm();
            FinishNeed(shell.WarmFraction() == 0.99 && shell.warmRow.Step.Text.Contains(shell.T("warmRemainingOne","1")),"last pipeline");
            signal("save");
            FinishWait(() => shell.warmValue.Finishing && logged("finalizing"),"done before last counter");
            FinishNeed(shell.warmValue.Done == 999 && shell.warmRow.Step.Text.Contains(shell.T("warmFinalizing"))
                && CompleteDue(g) && releases == 0,"done snapshot cannot settle Complete");
            signal("counter");
        }
        if (late || pause) {
            FinishWait(() => shell.warmValue.Done == 1000 && logged("await-exit"),"process still live");
            FinishNeed(shell.warmRow.Play != null && shell.warmRow.Play.IsEnabled && CompleteDue(g)
                && releases == 0 && !logged("exit") && !logged("release"),"counter cannot settle Complete");
            if (pause) {
                shell.warmRow.Skip.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                FinishNeed(!shell.warmRow.Play.IsEnabled && shell.warmSkip,"pause must wait for process exit");
                FinishWait(() => logged("stopping"),"pause received");
            }
            signal("exit");
        }
        FinishWait(() => releases != 0 || starts > 1,"handoff");
        shell.SettingsSaved.GetAwaiter().GetResult();
        FinishNeed(starts == 1 && counts == 1 && processes == (resume ? 0 : 1) && releases == 1
            && shell.warmGame == null && shell.bgWarm == null && !shell.warmFull && shell.warmRow == null,"single handoff");
        FinishNeed((failure != null) == error && CompleteDue(g) == (pause || error)
            && shell.bgHeld.Contains(g) == (pause || error) && !shell.ResumeBackground(),"outcome " + mode);
        FinishNeed(g.shaders == "ready" && (error ? g.fullLeft == 1000 && g.prepLast == null
            : g.fullLeft == 0 && g.fullChecked == !pause && (resume || g.prepLast.end == (pause ? "paused" : "done"))),"stored state " + mode);
        var stored = Preferences.Load(profile);
        FinishNeed(stored.data == p.data && stored.cache == p.cache,"storage paths persisted " + mode);
        if (resume) FinishNeed(!WarmRetry.Blocked(g,true,Product.Version)
            && !CompleteDue(stored.library.Single()),"recount persisted");
        shell.engineChecked = DateTime.UtcNow; shell.engineProblem = null;
        shell.Go("library");
        var play = shell.tourTargets["play"] as Button;
        FinishNeed(play != null && play.IsEnabled && AutomationProperties.GetName(play) == shell.T("play") + " " + g.Title,"Play restored");
        var lines = FinishLog(profile);
        Func<string,int> events = stage => lines.Count(s => s.Contains("Complete pass " + stage + " "));
        FinishNeed(lines.Length <= 11 && lines.Sum(line => System.Text.Encoding.UTF8.GetByteCount(line) + 2) <= 4096,"bounded pass log");
        process.Refresh();
        Console.WriteLine("STABILITY PREP_FINISH_STATE switch=" + (setting ?? "unset") + " render_calls=0"
            + " pass_cpu_ms=" + (process.TotalProcessorTime - cpu).TotalMilliseconds + " private_delta=" + (process.PrivateMemorySize64 - memory)
            + " log_bytes="
            + lines.Sum(line => System.Text.Encoding.UTF8.GetByteCount(line) + 2));
        process.Dispose();
        if (setting != null && setting != "1") FinishNeed(lines.Length == 0,"base must be silent");
        else {
            if (late) FinishNeed(events("exit") == 1,"late exit notification missing");
            FinishNeed(events("check") == 1 && events("count") == 1 && events("release") == 1
                && events("exit") == processes && events("result") == processes,"unique milestones " + mode);
            if (late) FinishNeed(lines.Any(s => s.Contains("deferred=57")) && lines.Last().Contains("due=False"),"deferred work");
            if (resume) FinishNeed(lines.First().Contains("pending=True") && lines.Last().Contains("due=False"),"pending pass resumed");
            if (error) FinishNeed(lines.Last().Contains("failed=True") && lines.Any(s => s.Contains(mode == "short"
                ? "code=0 count=999/1000" : "code=4 count=1000/1000")),"failed pass");
        }
        if (shell.prepGuard != null) shell.prepGuard.Stop();
        shell.Close();
        Console.WriteLine("prepFinish: " + mode + " switch=" + (setting ?? "unset") + " handoffs=1 play=ready");
        return stored;
    }

    static void CheckExitBeforeCounter(string home) {
        var g = new GameEntry { shaders = "ready", fullWanted = true, fullLeft = 1000 };
        var state = PrepFinishState.Begin(home,g);
        var value = Precompile.Parse("precompile 999 1000 0");
        state.Observe(value,false,true);
        FinishNeed(CompleteDue(g) && FinishLog(home).Single(s => s.Contains("Complete pass exit ")).Contains("stdoutDone=False"),
            "exit before stdout");
        value.Done++;
        state.Observe(value,true,true);
        state.Result(0,value,true);
        var lines = FinishLog(home);
        FinishNeed(lines.Count(s => s.Contains("Complete pass exit ")) == 1 && lines.Last().Contains("count=1000/1000")
            && CompleteDue(g),"delayed counter must not publish readiness");
        Console.WriteLine("prepFinish: exit before counter");
    }

    internal static void PrepFinishChecks(string root,string home) {
        UiContext();
        string title = Path.Combine(root,"fixture"), path = Path.Combine(title,"title.exe");
        Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(path,"stand-in");
        string[] keys = { PrepFinishState.Switch, WarmSnapshot.Switch, WarmRetry.Switch, "KELVAROQ_LAUNCHER_DIAGNOSTICS" };
        var previous = keys.Select(k => Environment.GetEnvironmentVariable(k)).ToArray();
        bool quiet = NoWindowsNotice;
        try {
            foreach (string key in keys) Environment.SetEnvironmentVariable(key,"1");
            NoWindowsNotice = true;
            EngineRunningProbe = () => false;
            EnginePidsProbe = () => new int[0];
            Precompile.ReadProbe = (console,progress) => { throw new InvalidOperationException("unexpected read"); };
            CheckFinishPass(Path.Combine(home,"unset"),path,"base",null);
            CheckFinishPass(Path.Combine(home,"off"),path,"base","0");
            CheckFinishPass(Path.Combine(home,"late"),path,"late","1");
            CheckExitBeforeCounter(home);
            var paused = CheckFinishPass(Path.Combine(home,"pause"),path,"pause","1");
            CheckFinishPass(Path.Combine(home,"resume"),path,"resume","1",paused);
            CheckFinishPass(Path.Combine(home,"error"),path,"error","1");
            CheckFinishPass(Path.Combine(home,"short"),path,"short","1");
        } finally {
            for (int i = 0; i < keys.Length; i++) Environment.SetEnvironmentVariable(keys[i],previous[i]);
            NoWindowsNotice = quiet;
            BackgroundProbe = null; EngineRunningProbe = null; EnginePidsProbe = null;
            Precompile.CheckProbe = null; Precompile.ReadProbe = null; Precompile.RunStartProbe = null;
        }
    }
}
}
