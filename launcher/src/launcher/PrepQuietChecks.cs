// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    [DllImport("kernel32.dll",EntryPoint = "GetProcessInformation",SetLastError = true)]
    static extern bool QuietThrottling(IntPtr process,int infoClass,ref Precompile.PowerThrottling info,int size);
    [DllImport("kernel32.dll",EntryPoint = "GetProcessInformation",SetLastError = true)]
    static extern bool QuietMemory(IntPtr process,int infoClass,ref int info,int size);

    internal static void PrepQuietChecks(string root,string home) {
        const string S = "prepQuiet";
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(S + ": " + what); };
        string saved = Environment.GetEnvironmentVariable(Precompile.QuietSwitch), clockSaved = Environment.GetEnvironmentVariable("KELVAROQ_PREP_FULL_CLOCK");
        string switches = EngineSwitches.PathIn(Engine.Folder);
        string earlier = File.Exists(switches) ? File.ReadAllText(switches) : null;
        string folder = Path.Combine(root,"prep-quiet"); Directory.CreateDirectory(folder);
        int processors = Environment.ProcessorCount, half = Math.Min(24,Math.Max(1,processors / 2));
        bool told = false, clock = false; int tells = 0;
        QuietRun run = null;
        Environment.SetEnvironmentVariable(Precompile.QuietSwitch,null);
        Environment.SetEnvironmentVariable("KELVAROQ_PREP_FULL_CLOCK",null);
        try {
            need(Precompile.QuietForced == null,"the switch unset");
            need(Precompile.Discreet("gentle") && !Precompile.Discreet("quiet") && !Precompile.Discreet("fast") && !Precompile.Discreet(null),"Discreet alone");
            need(Precompile.Intensity("fast") == "fast" && Precompile.Intensity(null) == "quiet","the intensity chosen");
            need(RunWorkers("gentle",false,false,24) == 12 && RunWorkers("gentle",true,true,24) == 12 && RunWorkers("gentle",false,true,7) == 3,
                "Discreet's workers: half, a player waiting too");
            need(InterfaceLanguages.Bundled.Length == 9,"nine languages");
            foreach (string code in InterfaceLanguages.Bundled) {
                var l = new Locale(code);
                string text = l.Strings.ContainsKey("warmModeQuietHint") ? l.Strings["warmModeQuietHint"] : "";
                need(text.Trim().Length > 0 && text.StartsWith(l.Strings["warmModeGentle"],StringComparison.Ordinal) && !text.Contains("{")
                    && text != l.Strings["warmModeHintCores"],"the hint in " + code + ": " + text);
            }
            var p = new Preferences { onboarded = true, language = "en", warmMode = "gentle" };
            var shell = new Shell(home,p,true);
            Demo.Fill(p);
            need(shell.WarmModeHint(processors).EndsWith(" " + shell.T("warmModeQuietHint"),StringComparison.Ordinal),"the hint: " + shell.WarmModeHint(processors));
            need(shell.WorkersFor(false,false) == half && shell.WorkersFor(true,true) == half,"the workers for Discreet");
            Precompile.SetQuietProbe = d => { tells++; told = d; };
            Precompile.SetClockProbe = f => { clock = f; };
            shell.warmGame = p.library[0]; shell.warmFull = true;
            shell.IntensityChanged();
            need(tells == 1 && told && !clock,"Discreet told to a run under way");
            p.warmMode = "quiet"; shell.IntensityChanged();
            need(tells == 2 && !told && clock == Precompile.FullClock("quiet"),"Normal told to a run under way");
            shell.warmGame = null;

            run = new QuietRun(folder,need);
            run.Start("gentle",shell);
            run.Profile(ProcessPriorityClass.Idle,1,1,1,"a Discreet preparation in the background");
            need(run.Variable(Precompile.QuietSwitch) == "1" && run.Variable("KELVAROQ_PRECOMPILE_THREADS") == half.ToString(),
                "a Discreet preparation is told: " + run.Variable(Precompile.QuietSwitch) + ", " + run.Variable("KELVAROQ_PRECOMPILE_THREADS") + " threads");
            Precompile.Hurry(RunWorkers("gentle",false,true,processors));
            run.Line("threads " + half);
            run.Profile(ProcessPriorityClass.Idle,1,1,1,"a player waiting for a Discreet preparation");
            Precompile.Calm();
            Precompile.SetQuiet(false); Precompile.SetClock(Precompile.FullClock("quiet"));
            run.Line("quiet 0");
            run.Profile(ProcessPriorityClass.BelowNormal,5,1,0,"Normal chosen while it runs");
            Precompile.SetQuiet(true); Precompile.SetClock(false);
            run.Line("quiet 1");
            run.Profile(ProcessPriorityClass.Idle,1,1,1,"Discreet chosen again");
            run.End();

            Environment.SetEnvironmentVariable(Precompile.QuietSwitch,"1");
            need(Precompile.Intensity("fast") == "gentle" && Precompile.Intensity(null) == "gentle" && Precompile.Discreet(Precompile.Intensity("quiet")),
                "KELVAROQ_PREP_QUIET=1: every intensity Discreet");
            p.warmMode = "fast";
            need(shell.WorkersFor(false,true) == half,"KELVAROQ_PREP_QUIET=1: a player waiting at Maximum, half");
            var held = shell.WarmModeChoice();
            var picked = LogicalAll<RadioButton>(held).Where(b => b.IsChecked == true).Select(b => b.Content as string).ToList();
            need(!held.IsEnabled && picked.Count == 1 && picked[0] == shell.T("warmModeGentle"),"KELVAROQ_PREP_QUIET=1: Discreet shown and held");
            shell.warmGame = p.library[0]; tells = 0; shell.IntensityChanged(); shell.warmGame = null;
            need(tells == 1 && told,"KELVAROQ_PREP_QUIET=1: Discreet at Maximum");
            foreach (string way in new[]{"environment","file"}) {
                Environment.SetEnvironmentVariable(Precompile.QuietSwitch,way == "environment" ? "0" : null);
                if (way == "file") File.WriteAllText(switches,Precompile.QuietSwitch + "=0\r\n");
                need(Precompile.QuietForced == "0" && !Precompile.Discreet("gentle") && Precompile.Intensity("fast") == "fast","KELVAROQ_PREP_QUIET=0 (" + way + ")");
                need(!shell.WarmModeHint(processors).Contains(shell.T("warmModeQuietHint")),"KELVAROQ_PREP_QUIET=0 (" + way + "): the hint as before");
                p.warmMode = "gentle"; shell.warmGame = p.library[0]; tells = 0; shell.IntensityChanged(); shell.warmGame = null;
                need(tells == 1 && !told,"KELVAROQ_PREP_QUIET=0 (" + way + "): nothing told");
            }
            Environment.SetEnvironmentVariable(Precompile.QuietSwitch,"1");
            need(Precompile.QuietForced == "1","the environment first");
            Environment.SetEnvironmentVariable(Precompile.QuietSwitch,null);
            run = new QuietRun(folder,need);
            run.Start("gentle",shell);
            need(run.Variable(Precompile.QuietSwitch) != "1" && run.Variable("KELVAROQ_PRECOMPILE_THREADS") == half.ToString(),
                "KELVAROQ_PREP_QUIET=0: Discreet's threads alone");
            run.Profile(ProcessPriorityClass.BelowNormal,2,0,0,"KELVAROQ_PREP_QUIET=0: the base");
            run.End();
            need(!run.Lines().Any(line => line.StartsWith("quiet",StringComparison.Ordinal)),"KELVAROQ_PREP_QUIET=0: no quiet line");
        } finally {
            if (run != null) run.Leave();
            Precompile.SetQuietProbe = null; Precompile.SetClockProbe = null; Precompile.RunStartProbe = null;
            Environment.SetEnvironmentVariable(Precompile.QuietSwitch,saved);
            Environment.SetEnvironmentVariable("KELVAROQ_PREP_FULL_CLOCK",clockSaved);
            if (earlier != null) File.WriteAllText(switches,earlier); else if (File.Exists(switches)) File.Delete(switches);
        }
        Console.WriteLine("prepQuiet: Discreet below everything else: idle priority, power throttling on, " + half + " of " + processors
            + " threads, Windows' background mode by the engine, a player waiting included; Normal and Discreet while it runs; "
            + "KELVAROQ_PREP_QUIET=1 every intensity, 0 the base (environment and package file); " + InterfaceLanguages.Bundled.Length + " languages");
    }

    sealed class QuietRun {
        readonly string folder;
        readonly Action<bool,string> need;
        ProcessStartInfo start;
        Task<WarmupProgress> task;
        volatile bool seen, stop;
        internal QuietRun(string folder,Action<bool,string> need) { this.folder = folder; this.need = need; }
        string Pid { get { return Path.Combine(folder,"pid.txt"); } }
        string Told { get { return Path.Combine(folder,"lines.txt"); } }
        internal void Start(string mode,Shell shell) {
            foreach (string file in new[]{Pid,Told}) if (File.Exists(file)) File.Delete(file);
            string script = Path.Combine(folder,"engine.ps1");
            File.WriteAllText(script,@"$ErrorActionPreference = 'Stop'
[IO.File]::WriteAllText((Join-Path $env:FIXTURE_DIR 'pid.txt'),[string]$PID)
[Console]::WriteLine('precompile 0 10 0')
while ($null -ne ($line = [Console]::In.ReadLine())) {
    for ($attempt = 0; ; $attempt++) {
        try { [IO.File]::AppendAllText((Join-Path $env:FIXTURE_DIR 'lines.txt'),$line + ""`n""); break }
        catch { if ($attempt -ge 100 -or -not ($_.Exception.GetBaseException() -is [IO.IOException])) { throw }; Start-Sleep -Milliseconds 20 }
    }
    if ($line -match '^quiet ([01])$') { [Console]::WriteLine('precompile-quiet ' + $Matches[1]) }
}
[Console]::WriteLine('precompile 10 10 0')
exit 0
");
            start = new ProcessStartInfo(Path.Combine(Environment.SystemDirectory,@"WindowsPowerShell\v1.0\powershell.exe"),
                "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"" + script + "\"") {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true,
                RedirectStandardOutput = true, RedirectStandardError = true
            };
            start.EnvironmentVariables["FIXTURE_DIR"] = folder;
            Precompile.RunStartProbe = () => start;
            var p = new Preferences { warmMode = mode };
            int workers = RunWorkers(Precompile.Intensity(mode),false,false,Environment.ProcessorCount);
            var report = new QuietProgress(() => seen = true);
            task = Task.Run(() => Precompile.Run(null,p,null,false,null,"series-x",10,report,() => stop,null,null,true,null,workers));
            Wait(() => seen && File.Exists(Pid),"the stand-in engine started");
        }
        internal string Variable(string name) { return start.EnvironmentVariables[name]; }
        internal string[] Lines() {
            if (!File.Exists(Told)) return new string[0];
            var lines = new System.Collections.Generic.List<string>();
            using (var stream = new FileStream(Told,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
            using (var reader = new StreamReader(stream)) {
                string line;
                while ((line = reader.ReadLine()) != null) lines.Add(line);
            }
            return lines.ToArray();
        }
        internal void Line(string line) { Wait(() => Lines().Contains(line),"the engine told \"" + line + "\""); }
        internal void Profile(ProcessPriorityClass cls,int memory,uint control,uint state,string what) {
            string got = null;
            var until = DateTime.UtcNow.AddSeconds(15);
            do {
                using (var child = Process.GetProcessById(int.Parse(File.ReadAllText(Pid).Trim()))) {
                    var t = new Precompile.PowerThrottling { Version = 1 };
                    int m = 0;
                    if (!QuietThrottling(child.Handle,4,ref t,12) || !QuietMemory(child.Handle,0,ref m,4))
                        throw new InvalidOperationException("prepQuiet: no process information (error " + Marshal.GetLastWin32Error() + ")");
                    if (child.PriorityClass == cls && m == memory && t.ControlMask == control && t.StateMask == state) return;
                    got = "class " + child.PriorityClass + ", memory priority " + m + ", power throttling control " + t.ControlMask + " state " + t.StateMask;
                }
                Thread.Sleep(100);
            } while (DateTime.UtcNow < until);
            need(false,what + ": " + got);
        }
        internal void End() {
            stop = true;
            need(task.Wait(30000),"the preparation's end");
            need(task.Result != null && task.Result.Done == 10,"the stand-in's count");
            Precompile.RunStartProbe = null;
        }
        internal void Leave() {
            stop = true;
            try { if (task != null) task.Wait(30000); } catch (AggregateException) {}
        }
        void Wait(Func<bool> done,string what) {
            var until = DateTime.UtcNow.AddSeconds(30);
            while (!done()) {
                if (task != null && task.IsCompleted) need(false,what + ": the run ended" + (task.Exception != null ? " (" + task.Exception.GetBaseException().Message + ")" : ""));
                need(DateTime.UtcNow < until,what);
                Thread.Sleep(50);
            }
        }
    }

    sealed class QuietProgress : IProgress<WarmupProgress> {
        readonly Action seen;
        internal QuietProgress(Action seen) { this.seen = seen; }
        public void Report(WarmupProgress value) { seen(); }
    }
}
}
