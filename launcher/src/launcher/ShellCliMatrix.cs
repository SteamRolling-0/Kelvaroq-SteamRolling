// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    AgentBanner.Banner agentBanner;
    DateTime jobStarted;
    internal Func<DateTime> JobClock;
    DateTime JobNow { get { return JobClock != null ? JobClock() : DateTime.UtcNow; } }
    internal Func<TimeSpan> JobElapsedProbe;
    TimeSpan JobElapsed() { return JobElapsedProbe != null ? JobElapsedProbe() : JobClock != null ? JobNow - jobStarted : AgentGate.Elapsed; }
    bool JobOver() { return AgentGate.Job != null && JobElapsed() >= TimeSpan.FromMinutes((AgentGate.Bounds ?? AgentPolicy.Of(prefs)).Minutes); }
    internal void JobTick() {
        if (AgentGate.Job == null || agentStopped) return;
        if (AgentStore.StopAsked(home,AgentGate.Job)) AgentStop(null);
        else if (JobOver()) AgentStop("budget_exceeded");
    }
    bool JobHalt() { JobTick(); return agentStopped; }
    internal Func<Task> CliIdleProbe;
    Task Pause() { return CliIdleProbe != null ? CliIdleProbe() : CliBenchProbe == null ? CliIdle() : Task.FromResult(0); }

    internal async Task<int> CliMatrixRun(Cli.Request r,GameEntry g,string console,BenchRoute route,Presets.Preset preset,string playerFile) {
        bool agent = r.Agent;
        var bounds = agent ? AgentGate.Bounds ?? AgentPolicy.Of(prefs) : new AgentPolicy.Settings();
        int maxGames = Math.Min(r.MaxGames ?? bounds.Games,bounds.Games);
        if (agent && AgentGate.Allowed > 0) maxGames = Math.Min(maxGames,AgentGate.Allowed);
        string session;
        CliMatrix.Plan plan;
        HashSet<int> done = new HashSet<int>();
        var measures = new Dictionary<int,CliBench.Measure>();
        var keys = new Dictionary<int,string>();
        var ids = new Dictionary<int,string>();
        string baseFile;
        Confined.Held destination = null;
        try {
            if (r.Resume != null) {
                string reason;
                var run = AgentStore.Resolve(home,r.Resume,out reason);
                var doc = run != null ? Confined.ReadJson(home,Path.Combine(run.Folder,CliResults.MatrixFile),AgentStore.MostResults) : null;
                plan = doc != null ? CliMatrix.FromJson(doc) : null;
                if (plan == null) return Cli.Fail(Cli.NoGame,"not_found","no matrix to resume: " + r.Resume);
                session = run.Folder;
                destination = Confined.Open(home,session);
                baseFile = GraphicsSettings.PathIn(Path.Combine(session,"base"));
                baseFile = Confined.Snapshot(home,baseFile,Path.Combine(Path.GetDirectoryName(playerFile),"resume-base"));
                if (baseFile == null) return Cli.Fail(Cli.Failed,"not_found","the matrix's base settings are missing: " + r.Resume);
                done = AgentGate.Done(doc);
                ReadMeasures(doc,measures,keys,ids);
                int left = plan.Games.Count(x => !done.Contains(x.Index));
                string over = AgentPolicy.OverBounds(new AgentPolicy.Settings { Games = maxGames, Minutes = bounds.Minutes },left,left * AgentPolicy.SecondsPerGame);
                if (over != null) return Cli.Fail(Cli.Refused,"budget_exceeded","the games left are " + over);
            } else {
                string error, why;
                var spec = CliPlanner.Spec(r,home,out error,out why);
                if (spec == null) return Cli.Fail(why == "forbidden_variable" || why == "too_large" || why == "outside_root" ? Cli.Refused : Cli.Usage,why,error);
                string work = Path.GetDirectoryName(playerFile);
                string source = preset != null ? Presets.WriteCopy(playerFile,Path.Combine(work,"profile"),preset,DateTime.UtcNow) : playerFile;
                Action<GraphicsSettings> fixedSet = x => { foreach (var f in spec.Fixed) GameMenu.Choose(x,CliMatrix.Setting(f.Key),f.Value); };
                string planned = BenchConfigs.WriteGraphics(source,Path.Combine(work,"base"),fixedSet);
                var reference = CliPlanner.Values(GraphicsSettings.LoadFile(planned));
                var full = GraphicsSettings.LoadFile(planned);
                Func<string,string,string> lockOf = (key,value) => { var s = CliMatrix.Setting(key); var l = s != null ? CliSweepLock(s,full,console) : null; return l != null ? l(value) : null; };
                bool throwaway = agent || r.Throwaway == "on" || (r.Throwaway == "auto" && FirstAfterPrep(g));
                int code; string reason;
                plan = CliPlanner.Plan(r,spec,reference,lockOf,throwaway,new AgentPolicy.Settings { Games = maxGames, Minutes = bounds.Minutes },out code,out reason,out error);
                if (code != Cli.Ok) return Cli.Fail(code,reason,error);
                try {
                    destination = Confined.Reserve(home,Benchmark.Runs(home),DateTime.UtcNow.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture) + "-sweep");
                    session = destination.Path;
                    using (var baseline = Confined.Reserve(home,session,"base",true))
                        baseFile = BenchConfigs.WriteGraphics(source,baseline.Path,fixedSet);
                } catch (IOException e) { return Cli.Fail(Cli.Refused,"outside_root","benchmarks is not a plain folder of the Kelvaroq folder: " + e.Message); }
            }
            string id = AgentStore.IdOf(home,session);
            bool firstAfterPrep = !plan.Throwaway && FirstAfterPrep(g);
            var head = CliBench.Head("bench","matrix",g.Title,console,preset != null ? preset.Name : null);
            head["origin"] = r.Origin;
            var start = CliMatrix.PlanJson(head,plan,new AgentPolicy.Settings { Games = maxGames, Minutes = bounds.Minutes },false);
            start["job_id"] = AgentGate.Job; start["id"] = id; start["folder"] = AgentStore.Masked(home,session);
            Cli.Say("plan",start,"Matrix on " + g.Title + " (" + console + "): " + CliMatrix.PlanText(plan) + Environment.NewLine + "  files: " + session);
            var zonesPlan = CliBench.Plan(r.Zones ?? BenchConfigs.ShortZones,false,route.Zones.Length);
            jobStarted = JobNow;
            var clock = System.Diagnostics.Stopwatch.StartNew();
            Func<bool> fits = () => (agent ? JobElapsed().TotalSeconds : clock.Elapsed.TotalSeconds) + AgentPolicy.SecondsPerGame <= bounds.Minutes * 60;
            string ended = null, endReason = null;
            int played = 0;
            agentSteps = plan.Games.Count;
            if (agent && CliBenchProbe == null) agentBanner = new AgentBanner.Banner(prefs.language,() => AgentStop(null));
            var stops = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
            stops.Tick += delegate { JobTick(); };
            if (AgentGate.Job != null) stops.Start();
            Action save = () => SaveMatrix(session,g,console,r,plan,measures,keys,ids,null);
            save();
            try {
                foreach (var game in plan.Games) {
                    if (done.Contains(game.Index)) continue;
                    if (JobHalt()) { ended = "interrupted"; endReason = agentStopReason; break; }
                    int left = plan.Games.Count(x => !done.Contains(x.Index) && x.Index >= game.Index);
                    if (!fits()) { ended = "interrupted"; endReason = "budget_exceeded"; break; }
                    if (played >= maxGames) { ended = "interrupted"; endReason = "budget_exceeded"; break; }
                    agentStep = game.Index;
                    if (agentBanner != null) agentBanner.Show(game.Index,plan.Games.Count,left * AgentPolicy.SecondsPerGame / 60,false);
                    if (AgentGate.Job != null) AgentStore.WriteCurrent(home,JobCurrent("running",g,game.Index,plan.Games.Count));
                    var m = await MatrixGame(r,g,plan,game,session,baseFile,zonesPlan,firstAfterPrep && played == 0,measures,keys,ids,route);
                    played++;
                    int after = plan.Games.Count(x => !done.Contains(x.Index) && x.Index > game.Index);
                    if (m != null && m.Busy && !agentStopped && played + after < maxGames && fits()) {
                        Cli.Say("warning",new Dictionary<string,object> { {"message","game " + game.Index + ": the driver took more than half a core: played again once"}, {"reason_id",null} },
                            "warning: game " + game.Index + ": the driver was busy; played again once");
                        await Pause();
                        if (!JobHalt() && fits()) {
                            m = await MatrixGame(r,g,plan,game,session,baseFile,zonesPlan,false,measures,keys,ids,route);
                            played++;
                        }
                    }
                    save();
                    if (stoppedByPlayer && !agentStopped) { ended = "interrupted"; break; }
                    if (agentStopped) { ended = "interrupted"; endReason = agentStopReason; break; }
                    if (m == null || (game.Role != "throwaway" && !m.Measure.Complete && m.Measure.Status == CliBench.NotRun)) { ended = "failed"; endReason = null; break; }
                    await Pause();
                }
            } finally { stops.Stop(); }
            var ordered = plan.Games.Where(x => x.Role == "reference").Select(x => measures.ContainsKey(x.Index) ? measures[x.Index] : new CliBench.Measure()).ToList();
            var noise = CliBench.NoiseOf(ordered);
            var drift = CliMatrix.DriftOf(ordered);
            var firstRef = plan.Games.FirstOrDefault(x => x.Role == "reference" && keys.ContainsKey(x.Index));
            string refKey = firstRef != null ? keys[firstRef.Index] : null;
            var list = new List<CliBench.Measure>(); var keyList = new List<string>(); var idList = new List<string>();
            for (int i = 1; i <= plan.Games.Count; i++) {
                var x = plan.Games.FirstOrDefault(y => y.Index == i);
                list.Add(x != null && measures.ContainsKey(i) ? measures[i] : null); keyList.Add(keys.ContainsKey(i) ? keys[i] : null); idList.Add(ids.ContainsKey(i) ? ids[i] : null);
            }
            var values = CliMatrix.Values(plan,list.Select(x => x ?? new CliBench.Measure()).ToList(),keyList,idList,noise,drift,refKey);
            var rows = values.Select(v => new CliBench.Row { Verdict = v["verdict"] as string }).ToList();
            bool? placebo = plan.Combos.Count > 0 ? CliBench.Placebo(rows) : null;
            string status = ended ?? (plan.Games.All(x => x.Role == "throwaway" || (measures.ContainsKey(x.Index) && measures[x.Index].Complete)) ? "done" : "failed");
            var result = new Dictionary<string,object>(head);
            result["automated"] = true; result["job_id"] = AgentGate.Job; result["id"] = id; result["folder"] = AgentStore.Masked(home,session);
            result["status"] = status; result["reason"] = endReason; result["games_played"] = played;
            result["reference"] = CliBench.ReferenceJson(null,noise); result["drift"] = CliMatrix.DriftJson(drift);
            result["comparable"] = !keys.Values.Where(k => k != null).Distinct().Skip(1).Any();
            result["values"] = values.Cast<object>().ToList(); result["possibly_placebo"] = placebo;
            SaveMatrix(session,g,console,r,plan,measures,keys,ids,result);
            Cli.Say("result",result,MatrixText(g,status,endReason,noise,drift,values,placebo) + Environment.NewLine + "  files: " + session);
            if (agentBanner != null) { agentBanner.Summary(T("agentDoneTitle"),T("agentDoneBody",played)); agentBanner.Close(); agentBanner = null; }
            if (status == "done") return Cli.Ok;
            if (endReason == "budget_exceeded" || endReason == "player_wants_to_play" || status == "interrupted") {
                if (endReason != null) Cli.Error("the job stopped: " + endReason.Replace('_',' '),endReason);
                return Cli.Interrupted;
            }
            return Cli.Failed;
        } catch (IOException e) {
            return Cli.Fail(Cli.Refused,"outside_root","cannot use the benchmark output: " + e.Message);
        } finally { if (destination != null) destination.Dispose(); }
    }
    sealed class MatrixEnd {
        internal CliBench.Measure Measure;
        internal bool Busy;
    }
    async Task<MatrixEnd> MatrixGame(Cli.Request r,GameEntry g,CliMatrix.Plan plan,CliMatrix.Game game,string session,string baseFile,List<BenchPass> zones,bool firstAfterPrep,
            Dictionary<int,CliBench.Measure> measures,Dictionary<int,string> keys,Dictionary<int,string> ids,BenchRoute route) {
        string folder = Path.Combine(session,"step-" + game.Index.ToString(CultureInfo.InvariantCulture));
        if (Confined.FolderExists(home,folder)) Confined.DeleteTree(home,folder);
        using (var step = Confined.Reserve(home,session,Path.GetFileName(folder),true)) {
            var changes = game.Changes;
            string graphics = BenchConfigs.WriteGraphics(baseFile,step.Path,changes.Count == 0 ? (Action<GraphicsSettings>)null : x => { foreach (var c in changes) GameMenu.Choose(x,CliMatrix.Setting(c.Key),c.Value); });
            string stepId = AgentStore.IdOf(home,folder);
            CliResults.WriteMarks(home,folder,new Dictionary<string,object> { {"origin",r.Origin}, {"automated",true}, {"sweep",AgentStore.IdOf(home,session)}, {"step",game.Index},
                {"job_id",AgentGate.Job}, {"throwaway",game.Role == "throwaway"}, {"first_after_prep",firstAfterPrep}, {"prep_incomplete",PrepIncomplete(g,warmGame)},
                {"env_overrides",!r.Agent && Environment.GetEnvironmentVariables().Keys.Cast<string>().Any(AgentPolicy.Cleaned)}, {"sendable",false} });
            var end = await CliRunBench(new CliJob { Game = g, Plan = zones, Graphics = graphics, Folder = folder, Step = game.Index, Steps = plan.Games.Count,
                SweepStep = new CliBench.Step { Number = game.Index, Reference = game.Role == "reference", Value = String.Join(",",changes.Select(c => c.Key + "=" + c.Value)) } });
            var m = CliBench.MeasureOf(end.Result,end.Folder ?? folder);
            var results = Confined.ReadJson(home,Path.Combine(end.Folder ?? folder,"results.json"),AgentStore.MostResults);
            bool busy = end.Result != null && end.Result.Overall != null && end.Result.Overall.DriverCores.HasValue && end.Result.Overall.DriverCores.Value > AgentPolicy.DriverBusyCores;
            bool pcBusy = end.Result != null && end.Result.Overall != null && end.Result.Overall.BackgroundCpu.HasValue && end.Result.Overall.BackgroundCpu.Value > AgentPolicy.BusyShare * 100;
            if (busy || pcBusy) {
                var marks = Confined.ReadJson(home,Path.Combine(folder,CliResults.MarksFile),64 * 1024) ?? new Dictionary<string,object>();
                marks["driver_busy"] = busy; marks["pc_busy"] = pcBusy;
                try { CliResults.WriteMarks(home,folder,marks); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
            }
            if (game.Role != "throwaway") { measures[game.Index] = m; keys[game.Index] = CliMatrix.Comparable(results); ids[game.Index] = stepId; }
            var said = new Dictionary<string,object> { {"index",game.Index}, {"games",plan.Games.Count}, {"role",game.Role}, {"changes",changes.ToDictionary(c => c.Key,c => (object)c.Value)},
                {"id",stepId}, {"driver_busy",busy}, {"pc_busy",pcBusy} };
            foreach (var pair in CliBench.RunJson(end.Result,AgentStore.Masked(home,end.Folder ?? folder),route,zones)) said[pair.Key] = pair.Value;
            Cli.Say("game",said,"game " + game.Index + "/" + plan.Games.Count + " (" + game.Role + (changes.Count > 0 ? ": " + String.Join(", ",changes.Select(c => c.Key + "=" + c.Value)) : "") + "): "
                + (end.Result != null && end.Result.Overall != null ? end.Result.Status + ", " + CliBench.StatsText(end.Result.Overall) : end.Result != null ? end.Result.Status : "no result")
                + (busy ? " (driver busy)" : ""));
            return new MatrixEnd { Measure = m, Busy = busy };
        }
    }
    void SaveMatrix(string session,GameEntry g,string console,Cli.Request r,CliMatrix.Plan plan,Dictionary<int,CliBench.Measure> measures,Dictionary<int,string> keys,
            Dictionary<int,string> ids,Dictionary<string,object> result) {
        var planJson = CliMatrix.PlanJson(new Dictionary<string,object>(),plan,new AgentPolicy.Settings(),false);
        var doc = new Dictionary<string,object> { {"format","kelvaroq-cli-matrix"}, {"version",1}, {"launcher",Product.Version}, {"game",g.Title}, {"console",console},
            {"origin",r.Origin}, {"job_id",AgentGate.Job}, {"started_utc",jobStarted.ToString("o",CultureInfo.InvariantCulture)}, {"plan",planJson},
            {"measures",measures.OrderBy(p => p.Key).Select(p => (object)new Dictionary<string,object> { {"index",p.Key}, {"status",p.Value.Status}, {"fps",p.Value.Fps},
                {"low1",p.Value.Low1}, {"over100",p.Value.Over100}, {"displayed",p.Value.Displayed}, {"key",keys.ContainsKey(p.Key) ? keys[p.Key] : null},
                {"id",ids.ContainsKey(p.Key) ? ids[p.Key] : null} }).ToList()},
            {"result",result} };
        try { Confined.WriteText(home,Path.Combine(session,CliResults.MatrixFile),Files.Json.Serialize(doc)); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        try { CliResults.WriteMarks(home,session,new Dictionary<string,object> { {"origin",r.Origin}, {"automated",true}, {"sweep",AgentStore.IdOf(home,session)}, {"job_id",AgentGate.Job}, {"sendable",false} }); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    static void ReadMeasures(Dictionary<string,object> doc,Dictionary<int,CliBench.Measure> measures,Dictionary<int,string> keys,Dictionary<int,string> ids) {
        var list = doc.Get("measures") as System.Collections.ArrayList;
        if (list == null) return;
        Func<object,double?> real = v => v is int ? (int)v : v is decimal ? (double)(decimal)v : v is double ? (double?)(double)v : null;
        foreach (Dictionary<string,object> m in list.Cast<object>().OfType<Dictionary<string,object>>()) {
            if (!(m.Get("index") is int)) continue;
            int i = (int)m["index"];
            measures[i] = new CliBench.Measure { Status = m.Get("status") as string ?? CliBench.NotRun, Fps = real(m.Get("fps")), Low1 = real(m.Get("low1")),
                Over100 = m.Get("over100") as int?, Displayed = real(m.Get("displayed")) };
            keys[i] = m.Get("key") as string; ids[i] = m.Get("id") as string;
        }
    }
    static string MatrixText(GameEntry g,string status,string reason,CliBench.Noise noise,CliMatrix.Drift drift,List<Dictionary<string,object>> values,bool? placebo) {
        Func<double?,string> f = v => v.HasValue ? v.Value.ToString("0.0",CultureInfo.InvariantCulture) : "?";
        var lines = new List<string> { "Matrix on " + g.Title + ": " + status + (reason != null ? " (" + reason.Replace('_',' ') + ")" : ""),
            "  reference: " + noise.Complete + " of " + noise.Runs + " runs complete, " + f(noise.Fps) + " fps; noise " + (noise.Known ? f(noise.FpsPct) + " % fps" : "not known")
                + "; drift " + (drift.FpsPct.HasValue ? f(drift.FpsPct) + " %" + (drift.Beyond ? " (beyond the noise: verdicts unknown)" : "") : "not known") };
        foreach (var v in values)
            lines.Add("  " + String.Join(", ",((Dictionary<string,object>)v["changes"]).Select(c => c.Key + "=" + c.Value)) + ": " + (v["verdict"] as string ?? "").Replace('_',' ')
                + (v["fps_pct"] != null ? " (" + Convert.ToDouble(v["fps_pct"],CultureInfo.InvariantCulture).ToString("+0.0;-0.0;0.0",CultureInfo.InvariantCulture) + " % fps)" : "")
                + (v["reason"] != null ? " — " + v["reason"] : ""));
        if (placebo.HasValue) lines.Add("  possibly a placebo for performance: " + (placebo.Value ? "yes" : "no") + " (the pictures are not compared)");
        return String.Join(Environment.NewLine,lines);
    }
    internal Dictionary<string,object> JobCurrent(string state,GameEntry g,int step,int steps) {
        int pid; using (var self = System.Diagnostics.Process.GetCurrentProcess()) pid = self.Id;
        return new Dictionary<string,object> { {"job_id",AgentGate.Job}, {"pid",pid}, {"state",state}, {"command",CliRun != null ? CliRun.Command : null}, {"game",g != null ? g.Title : null},
            {"step",step}, {"steps",steps}, {"started_utc",jobStarted.ToString("o",CultureInfo.InvariantCulture)},
            {"bounds",new Dictionary<string,object> { {"max_games",AgentGate.Bounds != null ? AgentGate.Bounds.Games : AgentPolicy.MostGames}, {"max_minutes",AgentGate.Bounds != null ? AgentGate.Bounds.Minutes : AgentPolicy.MostMinutes} }} };
    }
}
}
