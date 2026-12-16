// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    bool WindowSeen { get { return IsVisible && WindowState != WindowState.Minimized; } }

    internal static void MinimizeChecks(string home,bool benchmark) {
        UiContext();
        string suite = benchmark ? "minimizeBench" : "minimizeGame";
        Action<bool,string> need = (ok,why) => { if (!ok) throw new InvalidOperationException(suite + ": " + why); };
        string saved = Environment.GetEnvironmentVariable(MinimizeSwitch);
        bool still = Motion.Still;
        try {
            Motion.Still = false;
            Environment.SetEnvironmentVariable(MinimizeSwitch,"1");
            CheckGameExit(home,benchmark,false,need);
            if (!benchmark) {
                CheckGameExit(home,false,true,need);
                CheckWindowChoices(home,need);
                foreach (string value in new[]{null,"invalid","1"}) {
                    Environment.SetEnvironmentVariable(MinimizeSwitch,value);
                    var fresh = TestGameWindow(home);
                    try { need(fresh.minimizeInGame,"on by default (" + (value ?? "unset") + ")"); } finally { fresh.Close(); }
                }
                foreach (string value in new[]{"0"}) {
                    Environment.SetEnvironmentVariable(MinimizeSwitch,value);
                    var shell = TestGameWindow(home);
                    try {
                        shell.playing = true;
                        shell.QuietStart();
                        need(!shell.minimizeInGame && shell.quiet && !shell.WindowSeen,"legacy start");
                        shell.EndSessionView(false);
                        need(shell.WindowSeen && !shell.quiet,"legacy return");
                    } finally { shell.Close(); }
                }
            }
        } finally {
            Environment.SetEnvironmentVariable(MinimizeSwitch,saved);
            Motion.Release();
            Motion.Still = still;
        }
        Console.WriteLine(suite + ": OK");
    }

    static Shell TestGameWindow(string home) {
        var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },true) {
            ShowInTaskbar = true, ShowActivated = false
        };
        shell.Show();
        return shell;
    }

    static void CheckGameExit(string home,bool benchmark,bool unexpected,Action<bool,string> need) {
        var shell = TestGameWindow(home);
        var handle = new WindowInteropHelper(shell).Handle;
        var game = shell.prefs.library[0];
        string exe = System.Reflection.Assembly.GetExecutingAssembly().Location;
        using (var child = Process.Start(new ProcessStartInfo(exe,"--stand-in-engine skip") { UseShellExecute = false, CreateNoWindow = true }))
        using (var done = new EventWaitHandle(false,EventResetMode.ManualReset,ProcessTree.SkipShadersEvent(child.Id))) {
            try {
                shell.ShowSession(game,DateTime.UtcNow);
                var journal = shell.StartJournal(game);
                shell.sessionChild = child;
                if (benchmark) shell.bench = new BenchRun { Journal = journal };
                shell.QuietStart();
                need(shell.WindowSeen && !shell.quiet,"start");
                foreach (string stage in new[]{"preparing 1 4","starting","startup shaders 1 4","startup loading"}) {
                    journal.Push("kelvaroq-state " + stage);
                    shell.JournalTick();
                    need(shell.WindowSeen && !shell.quiet && shell.journalTimer.Interval == JournalEvery,stage);
                }
                shell.sharedTimer = new DispatcherTimer { Interval = TimeSpan.FromMinutes(1) };
                shell.sharedTimer.Start();
                shell.savesCalm = new DispatcherTimer { Interval = TimeSpan.FromMinutes(1) };
                shell.savesDirty = true;
                shell.savesCalm.Start();
                journal.Push("kelvaroq-state startup world");
                shell.JournalTick();
                if (benchmark) need(shell.WindowSeen && !shell.quiet,"benchmark minimized");
                else {
                    need(shell.IsVisible && shell.ShowInTaskbar && !shell.WindowSeen && shell.quiet,"taskbar");
                    need(Motion.Held && !shell.sessionTimer.IsEnabled && !shell.sharedTimer.IsEnabled && !shell.savesCalm.IsEnabled,"pause");
                    need(shell.journalTimer.IsEnabled && shell.journalTimer.Interval == JournalQuiet,"tracking");
                    journal.Push("kelvaroq-state anti-lag on");
                    shell.JournalTick();
                    need(journal.AntiLagActive && !journal.Waiting,"output drained");
                }
                IntPtr foreground = GetForegroundWindow();
                bool finished = false, activated = false;
                shell.Activated += delegate { activated = true; };
                shell.Work(() => Task.Run(delegate {
                    if (unexpected) child.Kill(); else done.Set();
                    if (!child.WaitForExit(10000)) throw new TimeoutException();
                    shell.ExitStatus = child.ExitCode;
                }),null,delegate { shell.EndSessionView(false); },delegate {
                    shell.JournalStopped(journal,shell.ExitStatus,null);
                    if (unexpected) shell.ShowReport(new Crash { Game = game, Code = shell.ExitStatus });
                    finished = true;
                },null,true);
                var wait = Stopwatch.StartNew();
                while (!finished && wait.Elapsed.TotalSeconds < 15) Pump(TimeSpan.FromMilliseconds(30));
                need(finished && child.HasExited && (child.ExitCode != 0) == unexpected && journal.ExitCode == child.ExitCode,"process exit");
                need(shell.WindowSeen && new WindowInteropHelper(shell).Handle == handle && shell.journalWindow == null,"single window");
                need(!activated && GetForegroundWindow() == foreground,"foreground");
                need(!shell.quiet && !Motion.Held && !shell.playing && shell.sharedTimer.IsEnabled && shell.savesCalm.IsEnabled,"resume");
                need(!unexpected || shell.reportResult != null,"reliability panel");
            } finally {
                if (!child.HasExited) { child.Kill(); child.WaitForExit(5000); }
                shell.working = false;
                foreach (var t in new[]{shell.journalTimer,shell.sessionTimer,shell.sharedTimer,shell.savesCalm})
                    if (t != null) t.Stop();
                shell.Close();
            }
            need(!shell.IsVisible && PresentationSource.FromVisual(shell) == null,"closed");
        }
    }

    static void CheckWindowChoices(string home,Action<bool,string> need) {
        var shell = TestGameWindow(home);
        using (var alive = Process.GetCurrentProcess()) {
            shell.sessionChild = alive;
            var world = new JournalSession { Startup = "world" };
            Action<bool> start = again => { shell.playing = true; shell.QuietStart(again); shell.QuietTick(world); };
            try {
                shell.prefs.stayOpenWhilePlaying = true;
                start(false);
                need(shell.WindowSeen && !shell.quiet,"setting off");
                shell.EndSessionView(false);
                shell.prefs.stayOpenWhilePlaying = false;
                shell.warmGame = shell.prefs.library[0];
                start(false);
                need(shell.WindowSeen && !shell.quiet,"preparation");
                shell.warmGame = null;
                shell.EndSessionView(false);
                shell.playing = true;
                shell.QuietStart();
                shell.QuietTick(new JournalSession { Phase = "running" });
                shell.QuietTick(new JournalSession { Startup = "world", EngineCode = 0 });
                shell.QuietTick(new JournalSession { Phase = "stopped", Startup = "world" });
                shell.sessionChild = null;
                shell.QuietTick(world);
                shell.sessionChild = alive;
                shell.stoppedByPlayer = true;
                shell.QuietTick(world);
                shell.stoppedByPlayer = false;
                need(shell.WindowSeen,"no world or already stopped");
                shell.QuietTick(world);
                need(!shell.WindowSeen && shell.quiet,"automatic");
                shell.WindowState = WindowState.Normal;
                shell.QuietTick(world);
                need(shell.WindowSeen && !shell.quiet,"manual return");
                shell.EndSessionView(true);
                start(true);
                need(shell.WindowSeen,"manual return across restart");
                shell.EndSessionView(false);
                start(false);
                shell.WindowState = WindowState.Normal;
                shell.WindowState = WindowState.Minimized;
                shell.QuietTick(world);
                shell.EndSessionView(false);
                need(!shell.WindowSeen && !shell.quiet,"manual minimize");
                start(false);
                shell.EndSessionView(false);
                need(!shell.WindowSeen,"initially minimized");
                shell.WindowState = WindowState.Normal;
                start(false);
                shell.EndSessionView(true);
                need(shell.WindowSeen && !shell.quiet,"restart prompt");
                shell.playing = true;
                shell.QuietStart();
                shell.WindowState = WindowState.Minimized;
                shell.WindowState = WindowState.Normal;
                shell.QuietTick(world);
                need(shell.WindowSeen && !shell.quiet,"manual return before world");
                shell.EndSessionView(false);
                shell.Hide();
                start(false);
                need(!shell.IsVisible && shell.WindowState == WindowState.Normal && !shell.quiet,"hidden window");
                shell.EndSessionView(false);
                shell.ShowInTaskbar = false;
                shell.Show();
                start(false);
                need(shell.WindowSeen && !shell.quiet,"no taskbar button");
                shell.EndSessionView(false);
            } finally { shell.sessionTimer.Stop(); shell.Close(); }
        }
    }
}
}
