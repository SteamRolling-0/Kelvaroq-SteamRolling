// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void WarmPauseChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("warmPause: " + what); };
        UiContext();
        string manifests = Path.Combine(Engine.Folder,"manifest"); Directory.CreateDirectory(manifests);
        File.WriteAllText(Path.Combine(manifests,"pipelines-series-s.kvm"),"a stand-in manifest");
        string title = Path.Combine(root,"title-pause"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),"<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");

        const int essential = 5000, madeBeforePause = 1200;
        int made = 0;
        var steps = new List<string>();
        string waitAt = null, at = null;
        var go = new ManualResetEventSlim(false);
        Action<string> step = name => {
            bool hold;
            lock (steps) { steps.Add(name); hold = waitAt == name; if (hold) { go.Reset(); at = name; } }
            if (!hold) return;
            bool released = go.Wait(30000);
            lock (steps) at = null;
            if (!released) throw new TimeoutException("warmPause: the window never let the " + name + " go");
        };
        Precompile.ReadProbe = (console,report) => { report.Report(26000); step("read"); return 9; };
        Precompile.CheckProbe = (console,scope) => { step("check"); return Math.Max(0,essential - made); };
        Precompile.ScopeProbe = console => essential;
        Precompile.RunProbe = (console,total) => {
            step("run");
            bool paused = Volatile.Read(ref pausedByButton);
            int done = paused ? madeBeforePause : total;
            made += done;
            return new WarmupProgress { Total = total, Done = done, Listed = essential, Skipped = paused };
        };
        var started = new List<GameEntry>();
        BackgroundProbe = x => started.Add(x);
        EngineRunningProbe = () => false;
        EnginePidsProbe = () => new int[0];
        bool still = Motion.Still, quiet = NoWindowsNotice;
        try {
            Motion.Still = true; NoWindowsNotice = true;
            var p = new Preferences { onboarded = true, language = "en", data = Path.Combine(root,"data"), cache = Path.Combine(root,"cache") };
            var shell = new Shell(home,p,false);
            var g = shell.AddGame(Path.Combine(title,"title.exe"));
            g.preload = true; g.autoPrepare = true; g.shaders = "needed"; g.prepared = 0; g.pipelines = essential;
            Action<Func<bool>,string> pump = (over,what) => {
                var until = DateTime.UtcNow.AddSeconds(60);
                while (!over() && started.Count == 0) {
                    if (DateTime.UtcNow > until) throw new TimeoutException("warmPause: " + what);
                    var frame = new DispatcherFrame();
                    Dispatcher.CurrentDispatcher.BeginInvoke(DispatcherPriority.Background,new Action(delegate { frame.Continue = false; }));
                    Dispatcher.PushFrame(frame);
                    if (!over()) Thread.Sleep(15);
                }
            };
            Func<string> engineAt = () => { lock (steps) return at; };
            Func<List<string>> seen = () => { lock (steps) return new List<string>(steps); };
            Func<FrameworkElement> page = () => { shell.page = "warmup"; return shell.WarmupPage(); };
            Func<FrameworkElement,string,Button> button = (top,name) => {
                var look = new Stack<object>(); look.Push(top);
                while (look.Count > 0) {
                    object o = look.Pop();
                    var b = o as Button;
                    if (b != null && AutomationProperties.GetName(b) == name) return b;
                    var d = o as DependencyObject;
                    if (d != null) foreach (object c in LogicalTreeHelper.GetChildren(d)) look.Push(c);
                }
                return null;
            };
            Action<Button> click = b => b.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            Action<string,Action,bool,Action> run = (name,begin,pause,look) => {
                lock (steps) { steps.Clear(); waitAt = name; }
                pausedByButton = false;
                begin();
                pump(() => engineAt() == name,"the run never came to its " + name);
                need(started.Count == 0,name + ": a background preparation started during the player's run");
                page();
                need(shell.warmRow != null && shell.warmRow.Skip != null,name + ": no Pause on the row at work");
                need(shell.warmRow.Skip.IsEnabled,name + ": Pause not enabled while the row says " + shell.WarmEta());
                if (look != null) look();
                if (pause) {
                    pausedByButton = true;
                    click(shell.warmRow.Skip);
                    need(shell.warmSkip && !shell.warmRow.Skip.IsEnabled,name + ": Pause did nothing");
                    need(shell.WarmEta().StartsWith(shell.T("skipping"),StringComparison.Ordinal),name + ": the row does not say it pauses: " + shell.WarmEta());
                }
                lock (steps) waitAt = null;
                go.Set();
                pump(() => shell.warmGame == null,"the run never ended after its " + name);
            };
            Action<string,string[]> pausedAt = (name,expected) => {
                var did = seen();
                need(did.SequenceEqual(expected),name + ": the engine's steps after the pause: " + String.Join(", ",did));
                need(started.Count == 0 && shell.warmGame == null,name + ": taken up again by itself at once (" + started.Count + " background run)");
                need(!shell.ResumeBackground() && started.Count == 0,name + ": taken up again by the background preparation");
                need(shell.bgHeld.Contains(g) && g.shaders != "ready",name + ": not left for the player");
            };

            g.console = "series-s";
            need(shell.ReadsFirst(g,false),"Series S on a blank cache does not read first");
            run("read",() => shell.RunWarmup(g),true,() => need(shell.warmReading && shell.WarmStep().Contains(shell.T("readingShaders")),"read: wrong phase"));
            pausedAt("read",new[]{ "read" });
            need(made == 0,"read: something compiled");

            g.console = "series-x"; shell.bgHeld.Clear();
            need(!shell.ReadsFirst(g,false),"Series X reads first");
            run("check",() => shell.RunWarmup(g),true,() => need(shell.warmChecking && shell.WarmStep().Contains(shell.T("checkingShaders")),"check: wrong phase"));
            pausedAt("check",new[]{ "check" });
            need(made == 0,"check: the compiling ran after the pause");

            shell.bgHeld.Clear();
            run("run",() => shell.RunWarmup(g),true,() => need(shell.WarmStep().Contains(shell.T("warmCompiling")),"run: wrong phase"));
            pausedAt("run",new[]{ "check", "run" });
            need(made == madeBeforePause && g.prepared == madeBeforePause && g.shaders == "needed","run: what was made not kept (" + g.prepared + ")");

            need(button(page(),shell.T("resume") + " " + g.Title) != null && button(page(),shell.T("warmUp") + " " + g.Title) == null,"the paused game's row does not say Resume");
            double from = (double)madeBeforePause / essential;
            run("run",() => shell.RunWarmup(g),false,() => {
                need(Math.Abs(shell.WarmFraction() - from) < 1e-9,"resumed: the bar at " + shell.WarmFraction() + ", not at what was made (" + from + ")");
                need(shell.WarmPercent() == from.ToString("P0",shell.locale.Culture),"resumed: the percent back to " + shell.WarmPercent());
                shell.warmDetails = true;
                need(shell.WarmCount() == shell.T("pipelines",shell.Grouped(madeBeforePause),shell.Grouped(essential)),"resumed: the count " + shell.WarmCount());
            });
            var last = seen();
            need(last.SequenceEqual(new[]{ "check", "run", "check" }),"resumed: the engine's steps " + String.Join(", ",last));
            need(made == essential && g.shaders == "ready" && !g.autoPrepare && started.Count == 0,"resumed: not to its end (" + made + ", " + g.shaders + ")");
        } finally {
            Precompile.ReadProbe = null; Precompile.CheckProbe = null; Precompile.ScopeProbe = null; Precompile.RunProbe = null;
            BackgroundProbe = null; EngineRunningProbe = null; EnginePidsProbe = null;
            Motion.Still = still; NoWindowsNotice = quiet; pausedByButton = false;
        }
        Console.WriteLine("warmPause: Pause while estimating (reading, counting, compiling) pauses there, nothing taken up by itself; Resume goes on from what was made");
    }
    static bool pausedByButton;
}
}
