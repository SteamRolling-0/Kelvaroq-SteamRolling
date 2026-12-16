// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed class CliJob {
    internal GameEntry Game;
    internal List<BenchPass> Plan;
    internal string Graphics, Folder;
    internal int Step = 1, Steps = 1;
    internal CliBench.Step SweepStep;
}
internal sealed class CliRunEnd {
    internal string Folder;
    internal Benchmark.Result Result;
    internal bool Cancelled;
}

internal sealed partial class Shell {
    internal static Cli.Request CliRun;
    string warmConsole, cliConsole;
    string cliGraphics;
    Action<GameEntry,string> CliWarmEnded;
    Action<GameEntry,Crash,DateTime> CliSessionEnded;
    Action<BenchRun,Benchmark.Result> CliBenchEnded;
    internal Func<CliJob,Task<CliRunEnd>> CliBenchProbe;
    bool cliEnded;

    internal async void RunCli() {
        int code;
        if (AgentGate.Job != null) JobBegin();
        try { code = await CliCommand(CliRun); }
        catch (Exception e) {
            Cli.Error(e is Problem || Diagnostics.Unavailable(e) ? locale.Error(e) : e.GetType().Name + ": " + e.Message);
            code = Cli.Failed;
        }
        CliEnd(code);
    }
    internal void CliEnd(int code) {
        if (cliEnded) return;
        cliEnded = true;
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Command line: " + CliRun.Command + " ended, code " + code);
        if (AgentGate.Job != null) JobEnd(code);
        ExitStatus = code;
        warmSkip = true;
        int tries = 0;
        var close = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        close.Tick += delegate {
            tries++;
            if (working && tries < 40) return;
            close.Stop();
            Close();
            if (IsLoaded && Application.Current != null) Application.Current.Shutdown(code);
        };
        close.Start();
    }
    Task<int> CliCommand(Cli.Request r) {
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Command line: " + r.Command + (r.Game != null ? " " + r.Game : "") + (r.Command == "prepare" ? " (" + r.Level + ")" : "")
            + (r.Console != null ? " on " + r.Console : "") + (r.Profile != null ? ", profile " + r.Profile : "") + (r.Sweep != null ? ", sweep of " + r.Sweep : ""));
        if (r.Command == "list") return Task.FromResult(CliList());
        if (r.Command == "prepare" || r.Command == "warmup") return CliPrepare(r);
        if (r.Command == "bench") return CliBenchCommand(r);
        if (r.Command == "settings") return Task.FromResult(CliApply(r));
        return CliLaunch(r);
    }

    int CliList() {
        int n = 0;
        foreach (var g in prefs.library) {
            n++;
            string console = g.console ?? prefs.console ?? "series-x";
            Cli.Say("game",new Dictionary<string,object> { {"number",n}, {"title",g.Title}, {"path",g.path}, {"console",console}, {"shaders",g.shaders ?? "never"},
                {"prepared",g.prepared}, {"pipelines",g.pipelines}, {"complete_left",g.fullChecked ? (object)g.fullLeft : null} },
                n.ToString(CultureInfo.InvariantCulture) + "  " + g.Title + "  [" + console + ", shaders " + (g.shaders ?? "never") + "]  " + g.path);
        }
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","list"}, {"games",n} },n == 0 ? "No game in the library." : n + " game(s).");
        return Cli.Ok;
    }
    internal GameEntry CliGame(string said) {
        if (String.IsNullOrWhiteSpace(said)) return null;
        int n;
        if (Int32.TryParse(said.Trim(),NumberStyles.None,CultureInfo.InvariantCulture,out n)) return n >= 1 && n <= prefs.library.Count ? prefs.library[n - 1] : null;
        var titled = prefs.library.Where(g => String.Equals(g.Title,said.Trim(),StringComparison.OrdinalIgnoreCase)).ToList();
        if (titled.Count == 1) return titled[0];
        string full;
        try { full = Path.GetFullPath(said.Trim()); } catch (Exception e) { if (e is ArgumentException || e is NotSupportedException || e is PathTooLongException) return null; throw; }
        return prefs.library.FirstOrDefault(g => g.path != null && Files.Names.Equals(g.path,full));
    }
    bool CliBusy() {
        if (playing || warmGame != null) return true;
        return (EnginePidsProbe != null ? EnginePidsProbe() : Product.EnginePids()).Any();
    }
    async Task CliHardware() {
        if (detecting != null) try { await detecting; } catch (Exception) {}
        for (int i = 0; i < 40 && hardware == null && Hardware.Enabled; i++) await Task.Delay(100);
    }
    int CliRefuse(GameEntry g,string said) {
        if (g == null) { Cli.Error("no such game in the library: " + said + " (see \"list\")"); return Cli.NoGame; }
        Cli.Error("busy: an engine runs (a game, a preparation, a benchmark or another tool): never two on the card");
        return Cli.Busy;
    }
    void CliCommitWarning() {
        var commit = CommitRow();
        if (CommitAdvice.Warns(commit))
            Cli.Say("warning",new Dictionary<string,object> { {"message",commit.Value + ". " + commit.Advice} },"warning: " + commit.Value + ". " + commit.Advice);
        commitAccepted = true;
    }
    internal Presets.Preset CliProfile(string said,out int code) {
        code = Cli.Ok;
        var saved = CliProfiles.Find(home,said);
        if (saved != null) return saved;
        Cli.Error("no such profile: " + said + " (see \"profile list\", or a preset's name in Kelvaroq)","not_found");
        code = Cli.Usage; return null;
    }

    async Task<int> CliPrepare(Cli.Request r) {
        var g = CliGame(r.Game);
        if (g == null || CliBusy()) return CliRefuse(g,r.Game);
        await CliHardware();
        string console = r.Console ?? g.console ?? prefs.console ?? "series-x";
        warmConsole = r.Console;
        bool reads = ReadsFirst(g,false);
        CliRead reading = null;
        Cli.Say("start",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command",r.Command}, {"game",g.Title}, {"level",r.Level}, {"console",console} },
            "Preparing " + g.Title + " (" + r.Level + ", " + console + ")");
        var progress = CliProgress(g);
        DispatcherTimer stops = null;
        if (AgentGate.Job != null) {
            stops = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
            bool paused = false;
            stops.Tick += delegate { JobTick(); if (agentStopped && !paused) { paused = true; warmSkip = true; UpdateWarm(); } };
            stops.Start();
        }
        try {
            if (JobHalt()) return CliPrepEnd(g,r,console,reading,"paused",null,Cli.Interrupted);
            if (g.shaders != "ready" || reads) {
                string failure = await CliWarm(g,false);
                reading = cliRead;
                if (failure != null) return CliPrepEnd(g,r,console,reading,"failed",failure,Cli.Failed);
                if (g.shaders != "ready" || (reading != null && reading.Paused) || warmSkip) return CliPrepEnd(g,r,console,reading,"paused",null,Cli.Interrupted);
            }
            if (JobHalt()) return CliPrepEnd(g,r,console,reading,"paused",null,Cli.Interrupted);
            if (r.Level == "complete" && (g.fullLeft > 0 || !g.fullChecked)) {
                g.fullWanted = true; Guard(Persist);
                string failure = await CliWarm(g,true);
                if (failure != null) return CliPrepEnd(g,r,console,reading,"failed",failure,Cli.Failed);
                if (g.fullLeft > 0 || warmSkip) return CliPrepEnd(g,r,console,reading,"paused",null,Cli.Interrupted);
            }
            return CliPrepEnd(g,r,console,reading,"done",null,Cli.Ok);
        } finally { progress.Stop(); if (stops != null) stops.Stop(); warmConsole = null; }
    }
    Task<string> CliWarm(GameEntry g,bool full) {
        var done = new TaskCompletionSource<string>();
        var read = ReadsFirst(g,full) ? new CliRead { Began = DateTime.UtcNow } : null;
        cliRead = read;
        if (read != null) Cli.Say("reading",new Dictionary<string,object> { {"game",g.Title} },"Reading the game's shaders first (the game runs hidden)");
        CliReadEnded = (exit,count,paused,seconds) => {
            if (read == null) cliRead = read = new CliRead { Began = DateTime.UtcNow };
            read.Ended = true; read.Exit = exit; read.Pipelines = count; read.Paused = paused; read.Seconds = seconds;
            CliReadSay(g,read);
        };
        CliWarmEnded = (x,failure) => {
            CliReadEnded = null;
            if (read != null && !read.Ended && failure != null) CliReadSay(g,read);
            done.TrySetResult(failure);
        };
        RunWarmup(g,full);
        return done.Task;
    }

    Action<int,int,bool,double> CliReadEnded;
    CliRead cliRead;
    string PrepConsole(GameEntry g) { return warmConsole ?? g.console; }
    bool ReadsFirst(GameEntry g,bool full) { return Precompile.NeedsReading(full,demo,prefs.ActiveCache,PrepConsole(g),g); }
    sealed class CliRead {
        internal DateTime Began;
        internal bool Ended, Paused;
        internal int? Exit;
        internal int Pipelines;
        internal double Seconds;
        internal string Status { get { return !Ended ? "failed" : Paused ? "paused" : Exit == 0 ? "done" : "failed"; } }
        internal int Spent { get { return (int)Math.Max(0,Ended ? Seconds : (DateTime.UtcNow - Began).TotalSeconds); } }
    }
    static void CliReadSay(GameEntry g,CliRead read) {
        string status = read.Status;
        Cli.Say("read",new Dictionary<string,object> { {"game",g.Title}, {"status",status}, {"seconds",read.Spent}, {"pipelines",read.Pipelines}, {"exit",read.Exit} },
            (status == "done" ? "Read the game's shaders" : status == "paused" ? "Reading the game's shaders paused" : "Reading the game's shaders failed")
            + ": " + read.Pipelines + " pipelines in " + read.Spent + " s" + (status == "failed" && read.Exit.HasValue ? ", engine exit code " + read.Exit.Value : ""));
    }
    DispatcherTimer CliProgress(GameEntry g) {
        int lastDone = -1; string lastStage = null;
        var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2) };
        timer.Tick += delegate {
            if (warmGame != g) return;
            string stage = warmReading ? "reading" : warmChecking ? "counting" : warmFull ? "complete" : "essential";
            int done = warmReading ? warmRead : warmValue.Done, total = warmReading || warmChecking ? 0 : warmValue.Total;
            if (done == lastDone && stage == lastStage) return;
            lastDone = done; lastStage = stage;
            Cli.Say("progress",new Dictionary<string,object> { {"stage",stage}, {"done",done}, {"total",total} },
                stage + " " + done + (total > 0 ? "/" + total + " (" + (100L * done / total) + "%)" : ""));
        };
        timer.Start();
        return timer;
    }
    int CliPrepEnd(GameEntry g,Cli.Request r,string console,CliRead reading,string status,string failure,int code) {
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command",r.Command}, {"game",g.Title}, {"level",r.Level}, {"console",console}, {"status",status},
            {"read",reading != null ? reading.Status : null}, {"shaders",g.shaders ?? "never"}, {"prepared",g.prepared}, {"pipelines",g.pipelines}, {"complete_left",g.fullChecked ? (object)g.fullLeft : null},
            {"failure",failure} },
            (status == "done" ? "Done" : status == "paused" ? "Paused (what was made is kept)" : "Failed: " + failure) + ": " + g.Title + ", "
            + g.prepared + "/" + g.pipelines + " pipelines" + (g.fullChecked && g.fullLeft > 0 ? ", " + g.fullLeft + " left for Complete" : ""));
        if (code == Cli.Interrupted && agentStopReason == "budget_exceeded") Cli.Error("the job stopped: budget exceeded",agentStopReason);
        return code;
    }

    bool cliUnmarked;
    async Task<int> CliLaunch(Cli.Request r) {
        var g = CliGame(r.Game);
        if (g == null || CliBusy()) return CliRefuse(g,r.Game);
        await CliHardware();
        string console = r.Console ?? g.console ?? prefs.console ?? "series-x";
        Confined.Held launch = null;
        try {
            string profile = null;
            if (r.Profile != null) {
                int code;
                var p = CliProfile(r.Profile,out code);
                if (p == null) return code;
                string titleHome = TitleFolder(g);
                try {
                    using (var source = new Confined.Scratch(home)) {
                        string playerFile = Confined.Snapshot(home,GraphicsSettings.PathIn(titleHome),source.Path) ?? GraphicsSettings.PathIn(source.Path);
                        var copy = GraphicsSettings.LoadFile(playerFile);
                        if (!copy.Exists) copy = GraphicsSettings.Defaults();
                        if (!copy.HasLanguage && !copy.ReadOnly) { copy.Language = Locale.Clean(prefs.language); copy.Save(source.Path,"launcher"); }
                        launch = Confined.Reserve(home,Path.Combine(home,"cli","launch"),Guid.NewGuid().ToString("N"));
                        cliGraphics = Presets.WriteCopy(playerFile,launch.Path,p,DateTime.UtcNow);
                    }
                } catch (IOException e) {
                    return Cli.Fail(Cli.Refused,e.Message.StartsWith("too_large",StringComparison.Ordinal) ? "too_large" : "outside_root","the game's settings are not a plain file of the Kelvaroq folder");
                } catch (Problem e) {
                    return Cli.Fail(Cli.Refused,null,locale.Error(e));
                }
                profile = p.Name;
            }
            Cli.Say("start",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","launch"}, {"game",g.Title}, {"console",console}, {"profile",profile} },
                "Launching " + g.Title + " (" + console + (profile != null ? ", profile " + profile : "") + ")");
            CliCommitWarning();
            cliConsole = r.Console;
            var ended = new TaskCompletionSource<int>();
            CliSessionEnded = (x,crash,started) => {
                if (cliGraphics != null) Guard(delegate { Confined.KeepEngineFiles(home,Path.GetDirectoryName(cliGraphics),TitleFolder(g)); });
                int seconds = (int)Math.Max(0,(DateTime.UtcNow - started).TotalSeconds);
                var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","launch"}, {"game",g.Title}, {"console",console}, {"profile",profile}, {"exit",ExitStatus},
                    {"seconds",seconds}, {"crash",null} };
                if (crash != null) said["crash"] = new Dictionary<string,object> { {"status",crash.Status}, {"cause",crash.Cause}, {"summary",crash.Summary}, {"frozen",crash.Frozen} };
                string why = crash == null ? null : crash.LineWords;
                Cli.Say("result",said,(crash == null ? "Ended" : "Crashed (" + crash.Status + (why != null ? ": " + why : "") + ")") + ": " + g.Title + " after " + seconds + " s, exit " + ExitStatus);
                ended.TrySetResult(crash == null && ExitStatus == 0 ? Cli.Ok : Cli.Failed);
            };
            Launch(g,true);
            for (int i = 0; i < 240 && !playing && !ended.Task.IsCompleted && !cliUnmarked; i++) await Task.Delay(250);
            if (cliUnmarked) { CliSessionEnded = null; return Cli.Failed; }
            if (!playing && !ended.Task.IsCompleted) { CliSessionEnded = null; Cli.Error("the game did not start (see launcher.log)"); return Cli.Failed; }
            if (playing) Cli.Say("started",new Dictionary<string,object> { {"command","launch"}, {"game",g.Title}, {"console",console} },"Started " + g.Title + " (" + console + ")");
            return await ended.Task;
        } finally {
            if (launch != null) { launch.Dispose(); Guard(delegate { Confined.DeleteTree(home,launch.Path); }); }
        }
    }

    string CliBenchRefused(GameEntry g) {
        if (!Benchmark.Available) return "the benchmark is not in this package";
        if (!Benchmark.Supports(g)) return "the benchmark does not support this game";
        if (PrepHoldsBench(g)) return "the game's shaders are not prepared: run \"kelvaroq-cli prepare\" (or warmup) first";
        if (!Benchmark.FirstScreensPassed(BenchSource(),prefs.ActiveData,Benchmark.BundledSave)) return "launch the game once and go past its welcome screens before the benchmark";
        return null;
    }
    async Task<int> CliBenchCommand(Cli.Request r) {
        if (r.Resume != null && r.Game == null) AgentGate.Resumed(r,home,prefs);
        var g = CliGame(r.Game);
        if (g == null || CliBusy()) return CliRefuse(g,r.Game);
        await CliHardware();
        string console = r.Console ?? g.console ?? prefs.console ?? "series-x";
        string refused = CliBenchRefused(g);
        if (refused != null) { Cli.Error(refused); return Cli.Refused; }
        var route = Benchmark.Current;
        if (r.Zones != null && r.Zones.Any(z => z > route.Zones.Length)) { Cli.Error("--zones: the route " + route.Name + " has " + route.Zones.Length + " zones"); return Cli.Usage; }
        Presets.Preset preset = null;
        if (r.Profile != null) { int code; preset = CliProfile(r.Profile,out code); if (preset == null) return code; }
        CliCommitWarning();
        cliConsole = r.Console;
        current = g;
        string titleHome = TitleFolder(g);
        Confined.Scratch source;
        string playerFile;
        try {
            source = new Confined.Scratch(home);
        } catch (IOException e) { return Cli.Fail(Cli.Refused,"outside_root","cli\\work is not a plain folder of the Kelvaroq folder: " + e.Message); }
        using (source) {
            try {
                playerFile = Confined.Snapshot(home,GraphicsSettings.PathIn(titleHome),source.Path) ?? GraphicsSettings.PathIn(source.Path);
                var copy = GraphicsSettings.LoadFile(playerFile);
                if (!copy.Exists) copy = GraphicsSettings.Defaults();
                if (!copy.HasLanguage && !copy.ReadOnly) { copy.Language = Locale.Clean(prefs.language); copy.Save(source.Path,"launcher"); }
            } catch (IOException e) {
                return Cli.Fail(Cli.Refused,e.Message.StartsWith("too_large",StringComparison.Ordinal) ? "too_large" : "outside_root","the game's settings are not a plain file of the Kelvaroq folder");
            }
            return await CliBenchFrom(r,g,console,route,preset,playerFile);
        }
    }
    async Task<int> CliBenchFrom(Cli.Request r,GameEntry g,string console,BenchRoute route,Presets.Preset preset,string playerFile) {
        string stamp = DateTime.UtcNow.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture);
        if (r.Matrixed || r.Agent) return await CliMatrixRun(r,g,console,route,preset,playerFile);
        if (r.Sweep != null) return await CliSweepRun(r,g,console,route,preset,stamp + "-sweep",playerFile);
        Confined.Held destination = null;
        try {
            string folder, graphics = null;
            try {
                destination = Confined.Reserve(home,Benchmark.Runs(home),stamp);
                folder = destination.Path;
                if (preset != null) graphics = Presets.WriteCopy(playerFile,folder,preset,DateTime.UtcNow);
                if (!CliMark(folder)) return Cli.Failed;
            } catch (IOException e) { return Cli.Fail(Cli.Refused,"outside_root","benchmarks is not a plain folder of the Kelvaroq folder: " + e.Message); }
            var plan = CliBench.Plan(r.Zones,r.Warm,route.Zones.Length);
            var zones = plan.Where(p => !p.Warmup).Select(p => p.Zone).Distinct().ToList();
            Cli.Say("start",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","bench"}, {"mode","run"}, {"game",g.Title}, {"console",console},
                {"profile",preset != null ? preset.Name : null}, {"route",route.Name}, {"zones",zones}, {"warmup_pass",r.Warm}, {"folder",folder} },
                "Benchmark of " + g.Title + " (" + console + ", zones " + String.Join(",",zones) + (r.Warm ? ", the warm-up pass first" : "") + (preset != null ? ", profile " + preset.Name : "") + ")");
            var end = await CliRunBench(new CliJob { Game = g, Plan = plan, Graphics = graphics, Folder = folder });
            var said = CliBench.Head("bench","run",g.Title,console,preset != null ? preset.Name : null);
            foreach (var pair in CliBench.RunJson(end.Result,end.Folder,route,plan)) said[pair.Key] = pair.Value;
            Cli.Say("result",said,CliBench.RunText(end.Result,plan) + Environment.NewLine + "  files: " + end.Folder);
            if (end.Result == null) return Cli.Failed;
            return end.Result.Status == "complete" ? Cli.Ok : end.Result.Status == "incomplete" || end.Cancelled ? Cli.Interrupted : Cli.Failed;
        } catch (IOException e) {
            return Cli.Fail(Cli.Refused,"outside_root","cannot use the benchmark output: " + e.Message);
        } finally { if (destination != null) destination.Dispose(); }
    }
    async Task<CliRunEnd> CliRunBench(CliJob job) {
        if (!Confined.FileExists(home,Path.Combine(job.Folder,CliResults.MarksFile)) && !CliMark(job.Folder)) return new CliRunEnd { Folder = job.Folder };
        if (CliBenchProbe != null) return await CliBenchProbe(job);
        var run = PrepareBench(job.Game,prefs.benchPure || (CliRun != null && CliRun.Agent),job.Plan.Any(p => p.Warmup),1,job.Folder,job.Plan,job.Graphics,0,0,null);
        if (run == null) return new CliRunEnd { Folder = job.Folder };
        var ended = new TaskCompletionSource<Benchmark.Result>();
        CliBenchEnded = (b,result) => ended.TrySetResult(result);
        var progress = CliBenchProgress(job);
        try {
            Launch(job.Game,true,run);
            for (int i = 0; i < 240 && !playing && !ended.Task.IsCompleted && !cliUnmarked; i++) await Task.Delay(250);
            if (!playing && !ended.Task.IsCompleted) { CliBenchEnded = null; Cli.Error("the game did not start (see launcher.log)"); return new CliRunEnd { Folder = run.Folder }; }
            if (playing && agentBanner != null) agentBanner.Show(job.Step,job.Steps,0,true);
            if (playing) Cli.Say("started",new Dictionary<string,object> { {"command","bench"}, {"game",job.Game.Title}, {"step",job.Step}, {"steps",job.Steps} },
                "Started " + job.Game.Title + (job.Steps > 1 ? " (step " + job.Step + "/" + job.Steps + ")" : ""));
            var figures = await ended.Task;
            return new CliRunEnd { Folder = run.Folder, Result = figures, Cancelled = stoppedByPlayer };
        } finally { progress.Stop(); }
    }
    void CliBenchDone(GameEntry g,BenchRun run,Benchmark.Result result) {
        try { if (run.Graphics != null) Confined.KeepEngineFiles(home,run.Folder,TitleFolder(g)); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        try { Confined.CopyLauncherLog(home,"session.log",run.Folder); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        bool whole = run.Plan.Where(p => !p.Warmup).Select(p => p.Zone).Distinct().Count() == run.Route.Zones.Length;
        if (result != null && result.Status == "complete" && result.Overall != null && run.Graphics == null && whole) {
            g.benchFps = result.Overall.Fps; g.benchAt = DateTimeOffset.UtcNow.ToUnixTimeSeconds(); g.benchPartial = false; g.benchFg = BenchGenerated(run.Folder); Persist();
        }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Command line: benchmark run " + Product.Shown(run.Folder) + ", " + (result != null ? result.Status : "without results"));
    }
    DispatcherTimer CliBenchProgress(CliJob job) {
        int lastPass = -1; string lastPhase = null, lastWait = null;
        var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2) };
        timer.Tick += delegate {
            var run = bench;
            if (run == null) return;
            if (run.WaitingFor != lastWait) {
                lastWait = run.WaitingFor;
                if (AgentGate.Job != null) Guard(delegate { AgentStore.WriteCurrent(home,JobCurrent(lastWait != null ? "needs_player" : "running",job.Game,job.Step,job.Steps)); });
                if (lastWait != null) Cli.Say("warning",new Dictionary<string,object> { {"message","the benchmark waits for \"" + lastWait + "\" in the game: a person must act there, or stop the game"} },
                    "warning: the benchmark waits for \"" + lastWait + "\" in the game: a person must act there, or stop the game");
            }
            string phase = run.Phase ?? (run.Zone == 0 ? "loading" : "pass");
            if (run.Pass == lastPass && phase == lastPhase) return;
            lastPass = run.Pass; lastPhase = phase;
            var p = Benchmark.PassOf(run.Plan,run.Pass);
            Cli.Say("progress",new Dictionary<string,object> { {"stage","bench"}, {"step",job.Step}, {"steps",job.Steps}, {"pass",run.Pass}, {"passes",run.Plan.Count},
                {"zone",run.Zone == 0 ? null : (object)run.Zone}, {"warmup",p != null && p.Warmup}, {"phase",phase} },
                (job.Steps > 1 ? "step " + job.Step + "/" + job.Steps + ", " : "") + (run.Zone == 0 ? "loading" : "pass " + run.Pass + "/" + run.Plan.Count + ", zone " + run.Zone + ", " + phase));
        };
        timer.Start();
        return timer;
    }

    Func<string,string> CliSweepLock(MenuSetting s,GraphicsSettings reference,string console) {
        bool dlss = NvidiaCard() && Engine.HasDlss(Engine.Folder), fsr = Engine.HasFsr(Engine.Folder), xess = Engine.HasXess(Engine.Folder);
        Func<string,string> upscaler = v => v == "dlss" && !dlss ? "DLSS is not offered on this PC or package" : v == "fsr" && !fsr ? "FSR is not in this package"
            : v == "xess" && !xess ? "XeSS is not in this package" : null;
        switch (s.Key) {
            case "upscaler": return upscaler;
            case "frame_generation":
            case "frame_generator": {
                var offer = Offered(fsr,reference);
                var words = new Locale("en");
                if (s.Key == "frame_generation") return v => { string key = offer != null ? offer.Locked(v,reference.FrameGenerator) : null; return key != null ? words.T(key) : null; };
                return v => { string key = offer != null ? offer.Locked(reference.FrameGeneration,v) : null; return key != null ? words.T(key) : upscaler(v); };
            }
            case "resolution": return v => { string other = OutputShapes.Untested(console,v); return other != null ? "not tested yet on " + other : null; };
            case "reflex": return v => NvidiaCard() ? null : LowLatency.Refusal(SettingsGpu == null ? 0 : SettingsGpu.vendor,v);
            default: return null;
        }
    }
    internal async Task<int> CliSweepRun(Cli.Request r,GameEntry g,string console,BenchRoute route,Presets.Preset preset,string stem,string playerFile) {
        var s = GameMenu.Find(r.Sweep);
        string baseFile = preset != null ? Presets.WriteCopy(playerFile,Path.Combine(Path.GetDirectoryName(playerFile),"reference"),preset,DateTime.UtcNow) : playerFile;
        var reference = GraphicsSettings.LoadFile(baseFile);
        if (!reference.Exists) reference = GraphicsSettings.Defaults();
        string refused;
        var values = CliBench.Values(s,reference,r.Values,CliSweepLock(s,reference,console),Environment.GetEnvironmentVariable,out refused);
        if (refused != null) { Cli.Error(refused); return Cli.Refused; }
        string own = GameMenu.Chosen(reference,s);
        var steps = CliBench.Steps(values.Where(v => v.Skipped == null).Select(v => v.Name).ToList(),r.ReferenceRuns,own);
        int most = Math.Min(AgentPolicy.MostGames,r.MaxGames ?? AgentPolicy.MostGames);
        string over = AgentPolicy.OverBounds(new AgentPolicy.Settings { Games = most, Minutes = AgentPolicy.MostMinutes },steps.Count,steps.Count * AgentPolicy.SecondsPerGame);
        if (over != null) return Cli.Fail(Cli.Refused,"budget_exceeded",s.Key + " would play " + over + "; narrow --values");
        Confined.Held destination = null;
        try {
            string session;
            try {
                destination = Confined.Reserve(home,Benchmark.Runs(home),stem);
                session = destination.Path;
                if (!CliMark(session)) { destination.Dispose(); Guard(delegate { Confined.DeleteTree(home,session); }); return Cli.Failed; }
            } catch (IOException e) { return Cli.Fail(Cli.Refused,"outside_root","benchmarks is not a plain folder of the Kelvaroq folder: " + e.Message); }
            var clock = System.Diagnostics.Stopwatch.StartNew();
            var plan = CliBench.Plan(r.Zones ?? BenchConfigs.ShortZones,false,route.Zones.Length);
            var zones = plan.Select(p => p.Zone).Distinct().ToList();
            string profile = preset != null ? preset.Name : null;
            var started = DateTime.UtcNow;
            var head = CliBench.Head("bench","sweep",g.Title,console,profile);
            var start = new Dictionary<string,object>(head);
            start["setting"] = s.Key; start["reference_value"] = CliBench.Said(own);
            start["values"] = values.Where(v => v.Skipped == null).Select(v => (object)CliBench.Said(v.Name)).ToList();
            start["skipped"] = values.Where(v => v.Skipped != null).Select(v => (object)new Dictionary<string,object> { {"value",CliBench.Said(v.Name)}, {"reason",v.Skipped} }).ToList();
            start["zones"] = zones; start["steps"] = steps.Count; start["reference_runs"] = steps.Count(x => x.Reference); start["folder"] = session;
            Cli.Say("start",start,"Sweep of " + s.Key + " on " + g.Title + " (" + console + ", zones " + String.Join(",",zones) + "): " + steps.Count + " games, the reference ("
                + CliBench.Said(own) + ") " + steps.Count(x => x.Reference) + " times" + (values.Any(v => v.Skipped != null) ? "; skipped: "
                + String.Join("; ",values.Where(v => v.Skipped != null).Select(v => CliBench.Said(v.Name) + " (" + v.Skipped + ")")) : ""));
            var measures = new List<CliBench.Measure>();
            string ended = null;
            foreach (var step in steps) {
                var one = step;
                if (clock.Elapsed.TotalSeconds + AgentPolicy.SecondsPerGame > AgentPolicy.MostMinutes * 60) { ended = "budget"; break; }
                string folder = Path.Combine(session,"step-" + one.Number.ToString(CultureInfo.InvariantCulture));
                using (var output = Confined.Reserve(home,session,Path.GetFileName(folder),true)) {
                    string graphics = BenchConfigs.WriteGraphics(baseFile,output.Path,one.Reference ? (Action<GraphicsSettings>)null : x => GameMenu.Choose(x,s,one.Value));
                    if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Command line: sweep of " + s.Key + ", step " + one.Number + "/" + steps.Count + (one.Reference ? " (the reference)" : " (" + CliBench.Said(one.Value) + ")"));
                    var end = await CliRunBench(new CliJob { Game = g, Plan = plan, Graphics = graphics, Folder = folder, Step = one.Number, Steps = steps.Count, SweepStep = one });
                    var m = CliBench.MeasureOf(end.Result,end.Folder ?? folder);
                    measures.Add(m);
                    var said = new Dictionary<string,object> { {"step",one.Number}, {"steps",steps.Count}, {"reference",one.Reference}, {"value",CliBench.Said(one.Value)} };
                    foreach (var pair in CliBench.RunJson(end.Result,end.Folder ?? folder,route,plan)) said[pair.Key] = pair.Value;
                    Cli.Say("step",said,"step " + one.Number + "/" + steps.Count + " (" + (one.Reference ? "reference, " : "") + CliBench.Said(one.Value) + "): "
                        + (end.Result != null && end.Result.Overall != null ? end.Result.Status + ", " + CliBench.StatsText(end.Result.Overall) : end.Result != null ? end.Result.Status : "no result"));
                    CliSweepSave(session,s.Key,zones,started,steps,measures,null);
                    if (end.Cancelled) { ended = "cancelled"; break; }
                    if (end.Result == null || end.Result.Overall == null) { ended = "stopped"; break; }
                }
                if (CliBenchProbe == null) await CliIdle();
            }
            var noise = CliBench.NoiseOf(CliBench.ReferenceRunsOf(steps,measures));
            var rows = CliBench.Rows(values,steps,measures,noise);
            bool? placebo = CliBench.Placebo(rows);
            string status = ended == "cancelled" || ended == "budget" ? "interrupted" : measures.Count == steps.Count && measures.All(x => x.Complete) ? "done" : "failed";
            var result = CliBench.SweepJson(head,s.Key,session,zones,status,own,noise,rows,placebo);
            CliSweepSave(session,s.Key,zones,started,steps,measures,result);
            Cli.Say("result",result,CliBench.SweepText(s.Key,g.Title,zones,status,own,noise,rows,placebo) + Environment.NewLine + "  files: " + session);
            return status == "done" ? Cli.Ok : status == "interrupted" ? Cli.Interrupted : Cli.Failed;
        } catch (IOException e) {
            return Cli.Fail(Cli.Refused,"outside_root","cannot use the benchmark output: " + e.Message);
        } finally { if (destination != null) destination.Dispose(); }
    }
    internal bool CliMark(string folder) {
        try {
            CliResults.WriteMarks(home,folder,CliMarks());
            if (Confined.FileExists(home,Path.Combine(folder,CliResults.MarksFile))) return true;
        } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; Cli.Error("not marked as the command line's (" + e.Message + "): not started"); return false; }
        Cli.Error("not marked as the command line's: not started");
        return false;
    }
    internal Dictionary<string,object> CliMarks() {
        return new Dictionary<string,object> { {"origin",CliRun != null ? CliRun.Origin : "cli"}, {"automated",true}, {"job_id",AgentGate.Job}, {"sendable",false} };
    }
    async Task CliIdle() {
        await Task.Delay(3000);
        for (int i = 0; i < 240 && (working || CliBusy()); i++) await Task.Delay(500);
    }
    void CliSweepSave(string session,string setting,List<int> zones,DateTime started,List<CliBench.Step> steps,List<CliBench.Measure> measures,Dictionary<string,object> result) {
        var doc = new Dictionary<string,object> { {"format",CliBench.SweepFormat}, {"version",1}, {"launcher",Product.Version},
            {"started_utc",started.ToString("o",CultureInfo.InvariantCulture)}, {"setting",setting}, {"zones",zones},
            {"steps",steps.Select(x => (object)new Dictionary<string,object> { {"step",x.Number}, {"reference",x.Reference}, {"value",CliBench.Said(x.Value)},
                {"status",x.Number - 1 < measures.Count ? measures[x.Number - 1].Status : CliBench.NotRun}, {"folder",x.Number - 1 < measures.Count ? measures[x.Number - 1].Folder : null} }).ToList()},
            {"result",result} };
        try { Confined.WriteText(home,Path.Combine(session,CliBench.SweepFile),Files.Json.Serialize(doc)); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
}
}
