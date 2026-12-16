// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void CliPrepareReadsChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("cliPrepareReads: " + what); };
        UiContext();
        string manifests = Path.Combine(Engine.Folder,"manifest"); Directory.CreateDirectory(manifests);
        File.WriteAllText(Path.Combine(manifests,"pipelines-series-s.kvm"),"a stand-in manifest");
        Action<string,string> listed = (cache,console) => {
            string folder = Path.Combine(Engine.CacheFor(cache,console),"pipelines",console); Directory.CreateDirectory(folder);
            File.WriteAllBytes(Path.Combine(folder,Engine.PipelinesFile),System.Text.Encoding.ASCII.GetBytes("VICPSOS1").Concat(new byte[]{4,0,0,0,1,2,3,4}).ToArray());
        };
        string blank = Path.Combine(root,"cache-blank"), readOnce = Path.Combine(root,"cache-read");
        Directory.CreateDirectory(blank); listed(readOnce,"series-s");
        var fresh = new GameEntry(); var unread = new GameEntry { manifestTotal = 89089, manifestBuildable = 0 };
        need(Precompile.NeedsReading(false,false,blank,"series-s",fresh),"a blank cache: the shaders read first");
        need(!Precompile.NeedsReading(false,false,readOnce,"series-s",fresh),"a cache already read: no reading");
        need(Precompile.NeedsReading(false,false,readOnce,"series-s",unread),"none read at the last check: read again");
        need(!Precompile.NeedsReading(true,false,blank,"series-s",fresh) && !Precompile.NeedsReading(false,true,blank,"series-s",fresh),"never for Complete nor in the demo");
        need(!Precompile.NeedsReading(false,false,blank,"series-x",fresh),"no manifest for the console: no reading");

        string title = Path.Combine(root,"title-read"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),"<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        var steps = new List<string>();
        int readExit = 0; bool pauseReading = false;
        Shell shell = null;
        Precompile.ReadProbe = (console,report) => {
            lock (steps) steps.Add("read " + console);
            report.Report(61000);
            if (pauseReading) shell.warmSkip = true;
            return readExit;
        };
        Precompile.CheckProbe = (console,scope) => { lock (steps) steps.Add("check " + console); return 5; };
        Precompile.RunProbe = (console,total) => { lock (steps) steps.Add("run " + console); throw new Problem("warmupUnsupported","a stand-in that makes nothing"); };
        EnginePidsProbe = () => new int[0];
        bool json = Cli.AsJson, still = Motion.Still;
        var stdout = Console.Out; var said = new StringWriter();
        try {
            Motion.Still = true; Cli.AsJson = true; Console.SetOut(said);
            var p = new Preferences { onboarded = true, language = "en", data = Path.Combine(root,"data"), cache = Path.Combine(root,"cache") };
            shell = new Shell(home,p,false);
            var g = shell.AddGame(Path.Combine(title,"title.exe")); g.console = "series-s";
            Action<Func<bool>,string> pump = (over,what) => {
                var until = DateTime.UtcNow.AddSeconds(60);
                while (!over()) {
                    if (DateTime.UtcNow > until) throw new TimeoutException("cliPrepareReads: " + what);
                    var frame = new DispatcherFrame();
                    Dispatcher.CurrentDispatcher.BeginInvoke(DispatcherPriority.Background,new Action(delegate { frame.Continue = false; }));
                    Dispatcher.PushFrame(frame);
                    if (!over()) System.Threading.Thread.Sleep(15);
                }
            };
            Func<List<string>> taken = () => { lock (steps) return new List<string>(steps); };
            Func<List<string>> window = () => {
                lock (steps) steps.Clear();
                shell.RunWarmup(g);
                pump(() => shell.warmGame == null,"the window's run");
                return taken();
            };
            Func<int> command = () => {
                lock (steps) steps.Clear();
                said.GetStringBuilder().Clear();
                var run = shell.CliPrepare(new Cli.Request { Command = "prepare", Game = "1", Console = "series-s" });
                pump(() => run.IsCompleted && shell.warmGame == null,"the command's run");
                return run.Result;
            };
            Func<string,Dictionary<string,object>> saidOf = kind => {
                foreach (string line in said.ToString().Split(new[]{'\r','\n'},StringSplitOptions.RemoveEmptyEntries)) {
                    if (!line.StartsWith("{",StringComparison.Ordinal)) continue;
                    var d = Files.Json.Deserialize<Dictionary<string,object>>(line);
                    if (d != null && d.ContainsKey("event") && (d["event"] as string) == kind) return d;
                }
                return null;
            };
            var both = new[]{ "read series-s", "check series-s", "run series-s" };
            var alone = new[]{ "read series-s" };

            need(shell.ReadsFirst(g,false) && !shell.ReadsFirst(g,true),"a blank cache: the run reads first, Complete never");
            var seen = window();
            need(seen.SequenceEqual(both),"the window's run on a blank cache: " + String.Join(", ",seen));
            int code = command();
            seen = taken();
            var begun = saidOf("reading"); var ended = saidOf("read"); var result = saidOf("result");
            need(seen.SequenceEqual(both),"the command on a blank cache: " + String.Join(", ",seen));
            need(begun != null && ended != null && (ended["status"] as string) == "done" && Convert.ToInt32(ended["pipelines"]) == 61000
                && ended["exit"] != null && Convert.ToInt32(ended["exit"]) == 0 && ended["seconds"] != null,"the command says the reading, its time and result: " + said);
            need(code == Cli.Failed && result != null && (result["status"] as string) == "failed","the stand-in's run refused: failed (" + code + "): " + said);

            g.shaders = "ready";
            code = command();
            seen = taken();
            need(seen.SequenceEqual(both) && saidOf("read") != null,"a game said ready on a blank cache: " + String.Join(", ",seen) + ": " + said);

            g.shaders = "never"; readExit = 9;
            seen = window();
            need(seen.SequenceEqual(alone),"the window's reading failed: " + String.Join(", ",seen));
            code = command();
            seen = taken(); ended = saidOf("read"); result = saidOf("result");
            need(seen.SequenceEqual(alone) && code == Cli.Failed,"the command's reading failed (" + code + "): " + String.Join(", ",seen));
            need(ended != null && (ended["status"] as string) == "failed" && ended["exit"] != null && Convert.ToInt32(ended["exit"]) == 9
                && result != null && (result["status"] as string) == "failed" && ((result["failure"] as string) ?? "").Contains("9"),"the failed reading said with its code: " + said);

            g.shaders = "ready"; pauseReading = true;
            seen = window();
            need(seen.SequenceEqual(alone) && g.shaders == "ready","the window's reading paused: " + String.Join(", ",seen));
            code = command();
            seen = taken(); ended = saidOf("read"); result = saidOf("result");
            need(seen.SequenceEqual(alone) && code == Cli.Interrupted && ended != null && (ended["status"] as string) == "paused"
                && result != null && (result["status"] as string) == "paused","the command's reading paused (" + code + "): " + said);
            pauseReading = false; readExit = 0;

            listed(p.ActiveCache,"series-s"); g.shaders = "never";
            need(!shell.ReadsFirst(g,false),"a cache already read: no reading");
            var compiled = new[]{ "check series-s", "run series-s" };
            seen = window();
            need(seen.SequenceEqual(compiled),"the window's run on a cache already read: " + String.Join(", ",seen));
            code = command();
            seen = taken();
            need(seen.SequenceEqual(compiled) && saidOf("reading") == null && saidOf("read") == null,"the command on a cache already read: " + String.Join(", ",seen) + ": " + said);
            g.shaders = "ready";
            code = command();
            need(taken().Count == 0 && code == Cli.Ok,"a game ready on a cache already read: nothing to do (" + code + "): " + said);
        } finally {
            Precompile.ReadProbe = null; Precompile.CheckProbe = null; Precompile.RunProbe = null; EnginePidsProbe = null;
            Console.SetOut(stdout); Cli.AsJson = json; Motion.Still = still;
        }
        Console.WriteLine("cliPrepareReads: one condition for the window and the command; on a blank cache the shaders read before the precompile (said with its time and result), a game said ready read again; a failed reading code 1, a paused one code 5, nothing compiled; a cache already read, no reading");
    }
}
}
