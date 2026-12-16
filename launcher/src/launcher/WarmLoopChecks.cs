// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void WarmLoopChecks(string root,string home) {
        const string feature = WarmRetry.Switch;
        string previous = Environment.GetEnvironmentVariable(feature);
        Action<bool,string> need = (ok,what) => {
            if (!ok) throw new InvalidOperationException("warmLoop: " + what);
        };
        UiContext();
        string title = Path.Combine(root,"fixture");
        Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        string path = Path.Combine(title,"title.exe");
        File.WriteAllText(path,"stand-in");
        var starts = new List<GameEntry>();
        BackgroundProbe = starts.Add;
        EngineRunningProbe = () => false;
        EnginePidsProbe = () => new int[0];
        Precompile.ReadProbe = (console,progress) => 0;
        bool quiet = NoWindowsNotice;
        try {
            NoWindowsNotice = true;
            Environment.SetEnvironmentVariable(feature,null);
            need(WarmRetry.Enabled,"recovery enabled when the switch is unset");
            var p = new Preferences { onboarded = true, language = "en", prepLevel = "essential", data = Path.Combine(root,"data"), cache = Path.Combine(root,"cache") };
            var shell = new Shell(home,p,false);
            var g = shell.AddGame(path);
            g.autoPrepare = true; g.fullWanted = true; g.shaders = "needed";
            Precompile.ScopeProbe = console => 9532;
            Precompile.CheckProbe = (console,scope) => scope == null ? 90952 : 9532;
            Precompile.RunProbe = (console,total) => {
                int deferred = total == 9532 ? 44 : 49;
                var report = new PrecompileReport();
                report.Add("precompile: summary: " + total + " jobs, " + (total-deferred) + " made, " + deferred
                    + " failed (shader container missing from created-shaders.bin: " + deferred + ")");
                var last = Precompile.Parse("precompile " + total + " " + total + " 0");
                report.Into(last);
                return Precompile.Outcome(0,null,last);
            };

            Action wait = delegate {
                DateTime until = DateTime.UtcNow.AddSeconds(30);
                while (shell.warmGame != null && starts.Count == 0) {
                    if (DateTime.UtcNow >= until) throw new TimeoutException("warmLoop: run did not finish");
                    var frame = new DispatcherFrame();
                    Dispatcher.CurrentDispatcher.BeginInvoke(DispatcherPriority.Background,new Action(delegate { frame.Continue = false; }));
                    Dispatcher.PushFrame(frame);
                    Thread.Sleep(5);
                }
            };
            shell.RunWarmup(g);
            wait();
            need(g.prepared == 9488 && g.pipelines == 9532 && g.prepMissing == 44 && !g.PartlyPrepared,"deferred Essential counts");
            need(shell.CountedState(g) == "ready" && !g.autoPrepare && starts.SequenceEqual(new[]{g}) && shell.warmFull,"one Complete after Essential");
            starts.Clear();
            shell.RunWarmup(g,true);
            wait();
            need(shell.CountedState(g) == "ready" && !CompleteDue(g) && starts.Count == 0 && !shell.ResumeBackground(),"Complete is terminal");
            if (WarmSnapshot.Enabled) {
                var messages = Below<System.Windows.Controls.TextBlock>(shell.toastHost).Select(b => b.Text).ToList();
                need(messages.Any(t => t.Contains(shell.T("prepWaitingWorld",shell.Grouped(49)))),"Complete reports its own deferred count");
                CheckCompleteHandover(shell,g,starts,wait,need);
            }
            need(Precompile.AlreadyPrepared(g,44),"only deferred work before entry");
            Precompile.RecordAlreadyPrepared(g,new ScopeCount { Total = 9532 },44);
            need(g.prepared == 9488 && g.prepMissing == 44,"a second check preserves deferred work");
            g.worldAt = g.prepAt + 1;
            need(!Precompile.AlreadyPrepared(g,44),"new world shaders are eligible");

            string recipes = Path.Combine(Engine.CacheFor(p.ActiveCache,"series-x"),"pipelines");
            Directory.CreateDirectory(recipes);
            File.WriteAllText(Path.Combine(recipes,Engine.PipelinesFile),"VICPSOS1x");
            int checks = 0;
            Precompile.CheckProbe = (console,scope) => { checks++; return 0; };
            shell.RunWarmup(g);
            wait();
            shell.SettingsSaved.GetAwaiter().GetResult();
            var checkedEntry = Preferences.Load(home).library.Single(x => x.path == path);
            need(checks == 1 && checkedEntry.prepared == 9488 && checkedEntry.prepMissing == 44
                && !checkedEntry.WorldSincePrep,"zero work consumes the checked entry after reopening");
            checkedEntry.worldAt++;
            need(checkedEntry.WorldSincePrep,"a later entry can prepare the same deferred set");

            g.worldAt++;
            Precompile.CheckProbe = (console,scope) => {
                shell.Dispatcher.Invoke(new Action(delegate { g.worldAt++; }));
                return 0;
            };
            shell.RunWarmup(g);
            wait();
            shell.SettingsSaved.GetAwaiter().GetResult();
            need(Preferences.Load(home).library.Single(x => x.path == path).WorldSincePrep,
                "an entry reached during the count remains eligible");

            Precompile.RunProbe = (console,total) => { throw new InvalidOperationException("warmLoop: paused count compiled"); };
            int counts = 0;
            Precompile.CheckProbe = (console,scope) => {
                shell.Dispatcher.Invoke(new Action(delegate {
                    counts++;
                    need(shell.warmChecking && shell.WarmStep().Contains(shell.T("checkingShaders")),"counting before the pause");
                    EnginePidsProbe = () => new[]{750001};
                    shell.PrepGuardTick();
                    EnginePidsProbe = () => new int[0];
                    need(shell.warmSkip && shell.WarmEta().Contains(shell.T("skipping")),"saving on guard pause");
                }));
                return 0;
            };
            foreach (bool enabled in new[]{false,true}) {
                Environment.SetEnvironmentVariable(feature,enabled ? "1" : "0");
                g.shaders = "needed"; g.autoPrepare = true; g.prepRetries = null; counts = 0;
                starts.Clear(); shell.warmGame = shell.bgWarm = null;
                shell.RunWarmup(g);
                wait();
                need(starts.SequenceEqual(new[]{g}) && !shell.warmFull,"one automatic Essential retry");
                starts.Clear(); shell.RunWarmup(g);
                wait();
                need(counts == 2 && starts.Count == (enabled ? 0 : 1),"identical pause selected again after retry");
            }

            var readySet = new ScopeCount { Total = 9532, Left = 0 };
            need(Precompile.HasPreparedSet(false,new ManifestCount { Total = 99523, Buildable = 9532 },readySet,0),"known Essential with no work");
            need(!Precompile.HasPreparedSet(false,null,readySet,0)
                && !Precompile.HasPreparedSet(false,new ManifestCount { Total = 99523, Waiting = 99523 },readySet,0),"empty input cannot become ready");

            shell.SettingsSaved.GetAwaiter().GetResult();
            var saved = Preferences.Load(home).library.Single(x => x.path == path);
            bool full;
            need(NextBackground(new[]{saved},new GameEntry[0],x => true,out full) == null,"retry limit survives reopening");
            need(WarmRetry.Blocked(saved,false,Product.Version) && !WarmRetry.Blocked(saved,false,"next"),"release boundary");
            WarmRetry.Begin(saved,false,true,"next");
            need(WarmRetry.Blocked(saved,false,Product.Version),"return to the previous release");
            var other = new GameEntry { path = path, autoPrepare = true };
            need(NextBackground(new[]{saved,other},new GameEntry[0],x => true,out full) == other,"next game can prepare");
            WarmRetry.Begin(saved,false,false,Product.Version);
            need(saved.prepRetries[Product.Version].retried,"manual retry preserves the automatic limit");
            WarmRetry.Finish(saved,false);
            WarmRetry.Begin(saved,true,true,Product.Version);
            need(WarmRetry.Blocked(saved,true,Product.Version),"both levels share the release limit");
            saved.shaders = "ready"; saved.fullChecked = true; saved.fullLeft = 1;
            need(HoldAfter(false,true,false,false,LevelReady(saved,true)),"pause of unfinished Complete is held");
            const int countPid = 750002;
            using (var sampled = new ManualResetEventSlim())
            using (var exiting = new ManualResetEventSlim()) {
                Precompile.Register(countPid);
                var exit = System.Threading.Tasks.Task.Run(delegate {
                    sampled.Wait(); exiting.Set(); Precompile.Forget(countPid);
                });
                bool foreign;
                try {
                    foreign = Precompile.ForeignNow(delegate {
                        sampled.Set();
                        if (!exiting.Wait(5000)) throw new TimeoutException("warmLoop: counting process exit");
                        exit.Wait(100);
                        return new[]{countPid};
                    });
                } finally { sampled.Set(); exit.Wait(); Precompile.Forget(countPid); }
                need(!foreign && Precompile.ForeignNow(() => new[]{countPid}),"the count is owned until its sample is classified");
            }
            foreach (string code in Locale.Codes) {
                var words = new Locale(code);
                need(words.T("warmRetryHeld") != "warmRetryHeld","retry explanation in " + code);
            }
            Console.WriteLine("warmLoop: deferred Essential and Complete, counting interrupted twice, bounded retry after restart");
        } finally {
            Environment.SetEnvironmentVariable(feature,previous);
            BackgroundProbe = null; EngineRunningProbe = null; EnginePidsProbe = null;
            Precompile.ReadProbe = null; Precompile.CheckProbe = null; Precompile.ScopeProbe = null; Precompile.RunProbe = null;
            NoWindowsNotice = quiet;
        }
    }
}
}
