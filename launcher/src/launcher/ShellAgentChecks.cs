// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading.Tasks;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void AgentChecks(string suite,string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(suite + ": " + what); };
        UiContext();
        AgentPolicy.AvailableProbe = () => true;
        AgentPolicy.PowerProbe = () => new AgentPolicy.Power { Battery = true, OnBattery = false, Percent = 80 };
        AgentPolicy.NotificationProbe = () => 5;
        AgentPolicy.LockedProbe = () => false;
        AgentPolicy.BusyProbe = () => 0.02;
        EnginePidsProbe = () => new int[0];
        var lines = new List<string>();
        Cli.Sink = lines.Add; Cli.AsJson = true;
        string previous = Environment.GetEnvironmentVariable("KELVAROQ_MCP");
        try {
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",null);
            need(AgentPolicy.Available && !AgentPolicy.Of(new Preferences()).Enabled && AgentPolicy.Of(new Preferences { agentOn = true }).Enabled,
                "the agents' page offered by default, the agents off until the player turns them on");
            Environment.SetEnvironmentVariable("KELVAROQ_MCP","0");
            need(!AgentPolicy.Available && !AgentPolicy.Of(new Preferences { agentOn = true }).Enabled,"KELVAROQ_MCP=0 closes the agents, a saved opt-in included");
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",null);
            switch (suite) {
                case "agentSta": AgentStaChecks(root,need); break;
                case "agentStaDialog": case "agentStaBanner": case "agentStaLegacy":
                    AgentStaWindowChecks(suite,root,home,need,lines); break;
                case "cliAgentPolicy": PolicyChecks(root,home,need,lines); break;
                case "cliMatrix": MatrixChecks(root,home,need,lines); break;
                case "cliStop": StopChecks(root,home,need,lines); break;
                case "cliYield": YieldChecks(root,home,need,lines); break;
                case "cliSteamYield": SteamChecks(root,home,need,lines); break;
                case "cliApply": ApplyChecks(root,home,need,lines); break;
            }
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_MCP",previous);
            Cli.Sink = null; Cli.AsJson = false; Cli.JobId = null; CliRun = null; EnginePidsProbe = null;
            AgentPolicy.AvailableProbe = null; AgentPolicy.PowerProbe = null; AgentPolicy.NotificationProbe = null; AgentPolicy.LockedProbe = null;
            AgentPolicy.BusyProbe = null; AgentPolicy.ConsentProbe = null;
            AgentGate.Owner = null; AgentGate.Job = null; AgentGate.WindowPage = null; AgentGate.Planned = null; AgentGate.Bounds = null; AgentGate.Allowed = 0; Product.CleanEngineEnvironment = false;
        }
    }
    static List<Dictionary<string,object>> Docs(List<string> lines) {
        return lines.Where(l => l.StartsWith("{",StringComparison.Ordinal)).Select(l => Files.Json.Deserialize<Dictionary<string,object>>(l)).ToList();
    }
    static Cli.Request Req(params string[] args) {
        string error;
        var r = Cli.Parse(args,out error);
        if (r == null) throw new InvalidOperationException("parse " + String.Join(" ",args) + ": " + error);
        return r;
    }
    static Shell AgentShell(string root,string home,Preferences p,out GameEntry g) {
        string title = Path.Combine(root,"title-agent"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),"<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        var shell = new Shell(home,p,false);
        g = shell.AddGame(Path.Combine(title,"title.exe"));
        g.shaders = "ready"; g.pipelines = 100; g.prepared = 100; g.fullChecked = true;
        p.Write(home);
        GraphicsSettings.Ensure(shell.TitleHome(g),"en");
        return shell;
    }

    static void CheckCapturedMatrix(Cli.Request request,string home,Action<bool,string> need,List<string> lines) {
        const string capture = "KELVAROQ_CAPTURE_INSTALL";
        string previous = Environment.GetEnvironmentVariable(capture);
        need(AgentPolicy.HeavyInherited(Environment.GetEnvironmentVariables()) == null,"instrumentation inherited before consent");
        try {
            Environment.SetEnvironmentVariable(capture,"1");
            lines.Clear();
            int code = AgentGate.Before(request,home,new[]{"bench","1"});
            need(code == Cli.Refused && Cli.LastReason == "heavy_instrumentation","setup capture must block the matrix");
            var error = Docs(lines).Single();
            need((string)error["event"] == "error" && (string)error["reason_id"] == "heavy_instrumentation"
                && ((string)error["message"]).Contains(capture),"setup capture refusal reason");
        } finally {
            Environment.SetEnvironmentVariable(capture,previous);
            lines.Clear();
        }
    }

    static void PolicyChecks(string root,string home,Action<bool,string> need,List<string> lines) {
        var p = new Preferences { onboarded = true, language = "en" };
        need(!AgentPolicy.Of(p).Enabled && AgentPolicy.Of(p).Games == 24 && AgentPolicy.Of(p).Minutes == 90,"off by default, 24 games and 90 minutes");
        p.agentOn = true; p.agentGames = 12; p.agentMinutes = 45; p.agentShots = true;
        var s = AgentPolicy.Of(p);
        need(s.Enabled && s.Games == 12 && s.Minutes == 45 && s.Shots,"the player's bounds");
        var zero = new Preferences { onboarded = true, language = "en", agentGames = 0, agentMinutes = 0 }; var few = new Preferences { onboarded = true, language = "en", agentGames = 3, agentMinutes = 5 };
        need(AgentPolicy.Of(zero).Games == 24 && AgentPolicy.Of(zero).Minutes == 90 && AgentPolicy.Of(few).Games == 3 && AgentPolicy.Of(few).Minutes == 10,"0 the default, a low bound kept low");
        AgentPolicy.AvailableProbe = () => false;
        need(!AgentPolicy.Of(p).Enabled && !AgentPolicy.Of(p).Shots,"outside the testers' channel: never on");
        var r = AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable());
        need(r != null && r.Item2 == "agent_unavailable" && r.Item1 == Cli.Refused,"agent_unavailable");
        AgentPolicy.AvailableProbe = () => true;
        p.agentOn = false;
        r = AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable());
        need(r != null && r.Item2 == "agent_disabled","agent_disabled");
        p.agentOn = true;
        need(AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable { {"KELVAROQ_MEMORY_CENSUS","0"}, {"PATH","x"} }) == null,"a calm PC: no refusal (a census at 0 is none)");
        r = AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable { {"KELVAROQ_MEMORY_CENSUS","pools"} });
        need(r != null && r.Item2 == "heavy_instrumentation","a heavy variable inherited: refused");
        need(AgentPolicy.IsHeavy("KELVAROQ_CAPTURE_FRAMES") && AgentPolicy.IsHeavy("KELVAROQ_DUMP_SHADERS") && !AgentPolicy.IsHeavy("KELVAROQ_PROFILE_DIR"),"the heavy list");
        AgentPolicy.PowerProbe = () => new AgentPolicy.Power { Battery = true, OnBattery = true };
        r = AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable());
        need(r != null && r.Item2 == "on_battery","on_battery");
        AgentPolicy.PowerProbe = () => new AgentPolicy.Power { Battery = false, OnBattery = false };
        foreach (int quns in new[]{2,3,4}) {
            AgentPolicy.NotificationProbe = () => quns;
            r = AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable());
            need(r != null && r.Item2 == "player_busy_fullscreen" && r.Item1 == Cli.Busy,"full screen (" + quns + ")");
        }
        AgentPolicy.NotificationProbe = () => 5;
        AgentPolicy.LockedProbe = () => true;
        r = AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable());
        need(r != null && r.Item2 == "session_locked","session_locked");
        AgentPolicy.LockedProbe = () => false;
        AgentPolicy.BusyProbe = () => 0.3;
        r = AgentPolicy.Refusal(AgentPolicy.Of(p),new Hashtable());
        need(r != null && r.Item2 == "pc_busy" && r.Item1 == Cli.Busy,"the processor busy elsewhere");
        AgentPolicy.BusyProbe = () => 0.02;
        foreach (var name in new[]{"KELVAROQ_MEMORY_CENSUS","kelvaroq_tracy","BENCHMARK_RUN_DIR","COR_ENABLE_PROFILING","CORECLR_PROFILER","DOTNET_STARTUP_HOOKS","__COMPAT_LAYER"})
            need(AgentPolicy.Cleaned(name),"cleaned: " + name);
        need(!AgentPolicy.Cleaned("PATH") && !AgentPolicy.Cleaned("SystemRoot"),"PATH kept");
        var start = new System.Diagnostics.ProcessStartInfo("x.exe") { UseShellExecute = false };
        start.EnvironmentVariables["KELVAROQ_D3D12_DEBUG"] = "1"; start.EnvironmentVariables["COR_PROFILER"] = "x"; start.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] = "C:\\p";
        AgentPolicy.CleanStart(start);
        need(!start.EnvironmentVariables.ContainsKey("KELVAROQ_D3D12_DEBUG") && !start.EnvironmentVariables.ContainsKey("COR_PROFILER") && start.EnvironmentVariables["KELVAROQ_PROFILE_DIR"] == "C:\\p",
            "the engine's start cleaned, the launcher's own folders kept");
        need(AgentPolicy.OverBounds(s,13,60) != null && AgentPolicy.OverBounds(s,12,45 * 60 + 1) != null && AgentPolicy.OverBounds(s,12,45 * 60) == null,"the bounds");
        GameEntry g;
        var shell = AgentShell(root,home,p,out g);
        AgentPolicy.Ask asked = null; string answer = "refused";
        AgentPolicy.ConsentProbe = ask => { asked = ask; return answer; };
        var req = Req("bench","1","--matrix","motion_blur=off,on","--origin","agent","--job","job:20261210-180000-0abc","--json");
        CheckCapturedMatrix(req,home,need,lines);
        need(asked == null && !Directory.Exists(AgentStore.JobFolder(home,req.Job)),"no question or job during capture");
        int code = AgentGate.Before(req,home,new[]{"bench","1"});
        need(code == Cli.Consent && Docs(lines).Last()["reason_id"] as string == "consent_refused","expected consent_refused, got " + code + " " + Cli.LastReason);
        need(asked != null && asked.Game == g.Title && asked.Games == AgentGate.Planned.Games.Count && asked.Games == 5 && asked.Changes.Any(c => c.StartsWith("motion_blur=",StringComparison.Ordinal)),
            "the dialog says the game, the games and the changes (" + (asked != null ? asked.Games + " games" : "none") + ")");
        var state = Confined.ReadJson(home,Path.Combine(AgentStore.JobFolder(home,"job:20261210-180000-0abc"),"state.json"),4096);
        need(state != null && state["state"] as string == "refused" && (int)state["code"] == Cli.Consent && state["reason"] as string == "consent_refused","the job's state: refused, its code and reason");
        answer = "timeout"; lines.Clear();
        code = AgentGate.Before(Req("bench","1","--origin","agent"),home,new string[0]);
        need(code == Cli.Consent && Docs(lines).Last()["reason_id"] as string == "consent_timeout","no answer: consent_timeout");
        answer = "granted"; lines.Clear();
        code = AgentGate.Before(Req("bench","1","--origin","agent","--json"),home,new string[0]);
        need(code == Cli.Ok && AgentStore.IsJob(AgentGate.Job) && Docs(lines).Any(d => d["event"] as string == "job" && d["job_id"] as string == AgentGate.Job),"granted: the job's id said");
        need(AgentGate.Planned.Games.Count == 3 && AgentGate.Planned.Games[0].Role == "throwaway" && AgentGate.Planned.References == 2,"an agent's plain bench: a throwaway, then the reference twice");
        var audit = AgentStore.AuditTail(home,10);
        need(audit.Count(a => a.Get("consent") as string == "refused") >= 1 && audit.Any(a => a.Get("consent") as string == "timeout") && audit.Any(a => a.Get("consent") as string == "granted"),"each answer in the audit");
        AgentGate.Job = null; asked = null;
        AgentStore.SayHolder(home,"window","playing","x","library");
        need(AgentGate.Before(Req("bench","1","--origin","agent"),home,new string[0]) == Cli.Busy && Cli.LastReason == "window_busy" && asked == null,"the window busy with a game: window_busy, nothing asked");
        AgentStore.SayHolder(home,"window","preparing","x","library");
        need(AgentGate.Before(Req("prepare","1","--origin","agent"),home,new string[0]) == Cli.Busy && Cli.LastReason == "prep_running" && asked == null,"a preparation: prep_running");
        AgentStore.ForgetHolder(home);
        int pid; using (var self = System.Diagnostics.Process.GetCurrentProcess()) pid = self.Id;
        AgentStore.WriteCurrent(home,new Dictionary<string,object> { {"job_id","job:20261210-170000-0001"}, {"pid",pid} });
        need(AgentGate.Before(Req("bench","1","--origin","agent"),home,new string[0]) == Cli.Busy && Cli.LastReason == "engine_running","another job: busy");
        AgentStore.ClearCurrent(home,"job:20261210-170000-0001");
        g.shaders = "needed"; p.Write(home);
        need(AgentGate.Before(Req("bench","1","--origin","agent"),home,new string[0]) == Cli.Refused && Cli.LastReason == "prep_incomplete" && asked == null,"the preparation incomplete: refused");
        g.shaders = "ready"; p.Write(home);
        need(AgentGate.Before(Req("bench","1","--matrix","KELVAROQ_WIDE_THREADS=4","--origin","agent"),home,new string[0]) == Cli.Refused && Cli.LastReason == "forbidden_variable" && asked == null,
            "an engine variable in a matrix: forbidden_variable");
        g.fullWanted = true; g.fullChecked = false; g.fullLeft = 1000; p.Write(home);
        need(AgentGate.Before(Req("bench","1","--origin","agent"),home,new string[0]) == Cli.Refused && Cli.LastReason == "prep_incomplete" && asked == null,
            "Complete not done: prep_incomplete");
        need(Req("bench","1","--prep-essential").PrepEssential && AgentStore.ArgsOf(Req("bench","1","--prep-essential")).Contains("--prep-essential"),"--prep-essential read and audited");
        need(AgentGate.Before(Req("bench","1","--prep-essential","--matrix","KELVAROQ_WIDE_THREADS=4","--origin","agent"),home,new string[0]) == Cli.Refused
            && Cli.LastReason == "forbidden_variable" && asked == null,"--prep-essential: measured on its Essential");
        string allow = Environment.GetEnvironmentVariable(AllowEssentialVariable);
        try {
            Environment.SetEnvironmentVariable(AllowEssentialVariable,"1");
            need(AgentGate.Before(Req("bench","1","--matrix","KELVAROQ_WIDE_THREADS=4","--origin","agent"),home,new string[0]) == Cli.Refused
                && Cli.LastReason == "forbidden_variable" && asked == null,"KELVAROQ_BENCH_ALLOW_ESSENTIAL=1: measured on its Essential");
            g.shaders = "needed"; p.Write(home);
            need(AgentGate.Before(Req("bench","1","--prep-essential","--origin","agent"),home,new string[0]) == Cli.Refused && Cli.LastReason == "prep_incomplete" && asked == null,
                "Essential to make: refused whatever the escape");
        } finally { Environment.SetEnvironmentVariable(AllowEssentialVariable,allow); }
        string error;
        need(Cli.Parse(new[]{"prepare","1","--prep-essential"},out error) == null && error.Contains("bench only"),"--prep-essential: bench only");
        g.shaders = "ready"; g.fullChecked = true; g.fullLeft = 0; p.Write(home);
        need(AgentGate.Before(Req("bench","1","--matrix","taa=0,1,2;motion_blur=off,on;gamma=0,5,10,15,20,25","--strategy","grid","--repeat","2","--origin","agent"),home,new string[0]) == Cli.Refused
            && Cli.LastReason == "budget_exceeded" && asked == null,"a plan over the bounds: budget_exceeded");
        need(Cli.Parse(new[]{"launch","1","--profile","C:\\x.json","--origin","agent"},out error) == null,"an agent's profile is a name");
        Console.WriteLine("cliAgentPolicy: off by default and outside the testers' channel, the player's bounds, battery, full screen, locked session, busy PC and heavy variables refused, the environment cleaned, the consent refused, timed out and granted (audited, the job's state said), the window busy, a preparation, another job, the preparation incomplete, an engine variable and a plan over the bounds refused without a question");
    }

    static void MatrixChecks(string root,string home,Action<bool,string> need,List<string> lines) {
        string error, reason;
        var spec = CliMatrix.Parse("upscaler=dlss,fsr;dlss_mode=quality,performance",null,out error,out reason);
        need(spec != null && spec.Factors.Count == 2 && spec.Factors[1].Key == "upscaler_mode","the short form, graphics.json's names taken (dlss_mode)");
        spec = CliMatrix.Parse("{\"factors\":{\"reflex\":[\"off\",\"boost\"]},\"set\":{\"upscaler\":\"dlss\"}}",null,out error,out reason);
        need(spec != null && spec.Factors.Count == 1 && spec.Fixed.Single().Key == "upscaler","the JSON form");
        need(CliMatrix.Parse("KELVAROQ_WIDE_THREADS=2",null,out error,out reason) == null && reason == "forbidden_variable","an engine variable: forbidden_variable");
        need(CliMatrix.Parse("reflex=turbo",null,out error,out reason) == null && error.Contains("not one of its values"),"a value outside the choices");
        need(CliMatrix.Parse("reflex=on;reflex=off",null,out error,out reason) == null && CliMatrix.Parse("frob=1",null,out error,out reason) == null,"twice, unknown");
        Func<string,Dictionary<string,string>> vals = text => text.Split(';').Select(x => x.Split('=')).ToDictionary(x => x[0],x => x[1]);
        need(CliMatrix.Broken(vals("upscaler=off;upscaler_mode=quality"),new[]{"upscaler_mode"}) != null && CliMatrix.Broken(vals("upscaler=dlss;upscaler_mode=quality"),new[]{"upscaler_mode"}) == null,"upscaler_mode needs DLSS or FSR");
        need(CliMatrix.Broken(vals("upscaler=dlss;upscaler_mode=quality;render_scale=70%"),new[]{"render_scale"}) != null,"render_scale needs custom");
        need(CliMatrix.Broken(vals("frame_generation=off;frame_generator=dlss"),new[]{"frame_generator"}) != null,"frame_generator needs frame generation");
        need(CliMatrix.Broken(vals("frame_generation=2x;reflex=off"),new[]{"reflex"}) != null && CliMatrix.Broken(vals("frame_generation=off;reflex=off"),new[]{"reflex"}) == null,"reflex off impossible with frame generation");
        need(CliMatrix.Broken(vals("frame_generation=2x;reflex=off"),new[]{"frame_generation"}) != null,"turning frame generation on against reflex off");
        need(CliMatrix.Broken(vals("upscaler=fsr;taa=0"),new[]{"taa"}) != null && CliMatrix.Broken(vals("upscaler=off;taa=0"),new[]{"taa"}) == null,"taa 0 held under an upscaler");
        string held = CliMatrix.Broken(vals("upscaler=fsr;taa=0"),new[]{"upscaler"});
        need(held != null && held.Contains("taa=0 is the base's own") && held.Contains("--set") && !CliMatrix.Broken(vals("upscaler=fsr;taa=0"),new[]{"taa"}).Contains("base's own"),"a value of the base's said as the base's (" + held + ")");
        var reference = CliPlanner.Values(GraphicsSettings.Defaults());
        reference["upscaler"] = "off";
        spec = CliMatrix.Parse("upscaler_mode=quality,performance;taa=0,2;reflex=on,boost",null,out error,out reason);
        var plan = CliMatrix.Make(spec,reference,"oat","interleaved",null,1,true,(k,v) => k == "reflex" && v == "boost" ? "a lock for the test" : null);
        need(plan.Skipped.Any(x => x.Key.ContainsKey("upscaler_mode") && x.Value.Contains("DLSS or FSR")) && plan.Skipped.Any(x => x.Value.Contains("a lock for the test")),"skipped with their reasons");
        need(plan.Games[0].Role == "throwaway" && plan.Games[1].Role == "reference" && plan.Games.Last().Role == "reference","the throwaway first, a reference first and last");
        spec = CliMatrix.Parse("taa=0,2;motion_blur=on;gamma=0,5,10,20",null,out error,out reason);
        plan = CliMatrix.Make(spec,reference,"oat","interleaved",null,1,false,null);
        need(plan.Combos.Count == 7 && plan.References == 3 && plan.Games.Count == 10 && plan.Games[5].Role == "reference","seven values: a reference every four (" + String.Join(",",plan.Games.Select(x => x.Role)) + ")");
        var a = CliMatrix.Make(spec,reference,"oat","random",42,1,false,null); var b = CliMatrix.Make(spec,reference,"oat","random",42,1,false,null);
        need(a.Seed == 42 && a.Games.Select(x => x.Combo).SequenceEqual(b.Games.Select(x => x.Combo)) && !a.Games.Select(x => x.Combo).SequenceEqual(plan.Games.Select(x => x.Combo)),"random: the seed noted, the same order again");
        spec = CliMatrix.Parse("taa=0,1,2;motion_blur=off,on",null,out error,out reason);
        plan = CliMatrix.Make(spec,reference,"grid","interleaved",null,2,false,null);
        need(plan.Combos.Count == 6 && plan.Games.Count(x => x.Role == "value") == 12,"grid: every combination, repeated (" + plan.Combos.Count + ")");
        var dlss = new Dictionary<string,string>(reference); dlss["upscaler"] = "dlss";
        plan = CliMatrix.Make(spec,dlss,"grid","interleaved",null,1,false,null);
        need(plan.Combos.Count == 4 && plan.Skipped.Count(x => x.Value.Contains("gives the title 1")) == 2,"under DLSS, taa 0 held: its combinations skipped");
        int code;
        var r = Req("bench","1","--matrix","taa=0,2","--max-games","4");
        CliPlanner.Plan(r,CliMatrix.Parse("taa=0,2",null,out error,out reason),reference,null,true,new AgentPolicy.Settings(),out code,out reason,out error);
        need(code == Cli.Refused && reason == "budget_exceeded","--max-games lowers the bound: a plan over it refused");
        Func<double,CliBench.Measure> m = fps => new CliBench.Measure { Status = "complete", Fps = fps, Low1 = fps * 0.8, Over100 = 0 };
        var d = CliMatrix.DriftOf(new[]{ m(100), m(98), m(96), m(94) });
        need(d.Beyond && d.Monotonic,"references falling one way: beyond the noise");
        d = CliMatrix.DriftOf(new[]{ m(100), m(98.5), m(100.2), m(98.8) });
        need(!d.Beyond,"references going both ways: no drift");
        need(!CliMatrix.DriftOf(new[]{ m(100), m(97) }).Beyond,"two references: the drift is not told apart");
        var p = new Preferences { onboarded = true, language = "en" };
        GameEntry g;
        var shell = AgentShell(root,home,p,out g);
        g.gamesSincePrep = 0;
        var seen = new List<string>();
        int busyOnce = 0, defaults = 0;
        shell.CliBenchProbe = job => {
            var gs = GraphicsSettings.LoadFile(job.Graphics);
            string taa = gs.TitleChoice("taa",GameMenu.Find("taa").Choices) ?? "default";
            seen.Add(taa);
            double fps = taa == "2" ? 54 : taa == "0" ? 60.2 : (++defaults % 2 == 0 ? 60.3 : 59.7);
            var res = CliChecksResult(job.Plan,fps,fps * 0.8);
            if (taa == "0" && busyOnce++ == 0) res.Overall.DriverCores = 0.9;
            Benchmark.Save(job.Folder,res,null);
            return Task.FromResult(new CliRunEnd { Folder = job.Folder, Result = res });
        };
        CliRun = Req("bench","1","--set","upscaler=off","--matrix","taa=0,2","--throwaway","auto","--json");
        lines.Clear();
        var task = shell.CliMatrixRun(CliRun,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
        need(task.Wait(TimeSpan.FromSeconds(60)),"the matrix ends");
        var docs = Docs(lines);
        var result = docs.Last(x => x["event"] as string == "result");
        need(result.Keys.SequenceEqual(CliMatrix.ResultKeys),"its result's keys (" + String.Join(",",result.Keys) + ")");
        need(task.Result == Cli.Ok && result["status"] as string == "done","done (" + task.Result + ", " + result["status"] + ", " + result["reason"] + ")");
        need(seen.Count == 6 && seen[0] == "default","the throwaway (the first game after a preparation), the references, taa 0 played twice (the driver busy), taa 2 (" + String.Join(",",seen) + ")");
        var values = ((ArrayList)result["values"]).Cast<Dictionary<string,object>>().ToList();
        need(values.Single(v => (string)((Dictionary<string,object>)v["changes"])["taa"] == "2")["verdict"] as string == CliBench.Effect
            && values.Single(v => (string)((Dictionary<string,object>)v["changes"])["taa"] == "0")["verdict"] as string == CliBench.NoEffect,"taa 2 an effect, taa 0 within the noise");
        string session = Directory.GetDirectories(Benchmark.Runs(home),"*-sweep").Single();
        var marks = Confined.ReadJson(home,Path.Combine(session,"step-1",CliResults.MarksFile),4096);
        need(marks != null && (bool)marks["throwaway"] && (bool)marks["automated"] && marks["origin"] as string == "cli","the throwaway marked, the run automated");
        var results = Confined.ReadJson(home,Path.Combine(session,"step-2","results.json"),AgentStore.MostResults);
        var origin = results.Get("origin") as Dictionary<string,object>;
        need(origin != null && origin["kind"] as string == "cli" && (bool)origin["automated"],"origin in results.json");
        need(File.Exists(Path.Combine(session,CliResults.MatrixFile)) && docs.Any(x => x["event"] as string == "warning" && ((string)x["message"]).Contains("driver")),"matrix.json, the replay said");
        Files.RemoveTree(session);
        seen.Clear(); busyOnce = 1;
        var probe = shell.CliBenchProbe;
        bool failedOnce = false;
        shell.CliBenchProbe = job => { if (job.Step == 3 && !failedOnce) { failedOnce = true; return Task.FromResult(new CliRunEnd { Folder = job.Folder }); } return probe(job); };
        CliRun = Req("bench","1","--set","upscaler=off","--matrix","taa=0,2","--throwaway","off","--json");
        task = shell.CliMatrixRun(CliRun,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
        need(task.Wait(TimeSpan.FromSeconds(60)) && task.Result == Cli.Failed,"a game without figures: the matrix fails, kept for --resume");
        session = Directory.GetDirectories(Benchmark.Runs(home),"*-sweep").Single();
        seen.Clear();
        CliRun = Req("bench","--resume",AgentStore.IdOf(home,session),"--json");
        task = shell.CliMatrixRun(CliRun,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
        need(task.Wait(TimeSpan.FromSeconds(60)) && task.Result == Cli.Ok && seen.Count == 2 && seen[0] == "2" && seen[1] == "default","resumed: the games left only (" + String.Join(",",seen) + ")");
        AgentPolicy.Ask asked = null;
        AgentPolicy.ConsentProbe = ask => { asked = ask; return "granted"; };
        int launched = 0;
        shell.CliBenchProbe = job => {
            launched++;
            var res = CliChecksResult(job.Plan,60,48);
            res.Overall.DriverCores = 0.9;
            return Task.FromResult(new CliRunEnd { Folder = job.Folder, Result = res });
        };
        int cap = 24, planned = 0;
        for (int pass = 0; pass < 2; pass++) {
            p.agentOn = true; p.agentGames = cap; p.Write(home);
            asked = null; launched = 0; AgentGate.Job = null; shell.agentStopped = false; shell.stoppedByPlayer = false;
            var agentReq = Req("bench","1","--matrix","taa=0,2;motion_blur=on","--origin","agent","--json");
            CheckCapturedMatrix(agentReq,home,need,lines);
            need(asked == null && launched == 0 && AgentGate.Job == null,"no matrix consent or run during capture");
            need(AgentGate.Before(agentReq,home,new[]{"bench","1"}) == Cli.Ok,"an agent's matrix granted (" + Cli.LastReason + ")");
            if (pass == 0) planned = AgentGate.Planned.Games.Count;
            int allowed = Math.Min(cap,planned + 2);
            need(asked != null && asked.Games == planned && asked.Allowed == allowed && AgentGate.Allowed == allowed,
                "the dialog's games and the most with replays: " + planned + ", " + allowed + " (" + (asked != null ? asked.Games + ", " + asked.Allowed : "none") + ")");
            CliRun = agentReq;
            task = shell.CliMatrixRun(agentReq,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
            need(task.Wait(TimeSpan.FromSeconds(60)) && launched == allowed,"the driver busy on every game: no more games than the dialog said (" + launched + " of " + allowed + ")");
            AgentStore.ClearCurrent(home,AgentGate.Job);
            cap = planned + 1;
        }
        AgentPolicy.ConsentProbe = null;
        Console.WriteLine("cliMatrix: the spec's two forms, engine variables refused, the six rules as data, oat and grid, the locks, the throwaway, a reference every four, a random order by its seed, the bounds, the drift, a matrix played (the driver busy replayed once, verdicts, marks, origin in results.json, matrix.json) and resumed, an agent's matrix kept to the games and replays its consent dialog announced");
    }

    static void StopChecks(string root,string home,Action<bool,string> need,List<string> lines) {
        var p = new Preferences { onboarded = true, language = "en", agentOn = true };
        GameEntry g;
        var shell = AgentShell(root,home,p,out g);
        AgentGate.Job = "job:20261210-190000-00aa"; AgentGate.Bounds = AgentPolicy.Of(p);
        CliRun = Req("bench","1","--matrix","taa=0,2","--origin","agent","--json");
        shell.JobBegin();
        need(Product.CleanEngineEnvironment && AgentStore.CurrentJob(home) != null,"the job under way: current.json, the engine's environment to clean");
        int games = 0;
        shell.CliBenchProbe = job => {
            games++;
            if (games == 2) need(CliInfo.Stop(Req("stop"),home) == Cli.Ok,"stop said");
            var res = CliChecksResult(job.Plan,60,48);
            return Task.FromResult(new CliRunEnd { Folder = job.Folder, Result = res });
        };
        lines.Clear();
        var task = shell.CliMatrixRun(CliRun,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
        need(task.Wait(TimeSpan.FromSeconds(60)) && task.Result == Cli.Interrupted && games == 2,"stopped after the game under way: code 5 (" + games + " games)");
        var result = Docs(lines).Last(x => x["event"] as string == "result");
        need(result["status"] as string == "interrupted","the matrix's status: interrupted");
        var events = File.ReadAllLines(Path.Combine(AgentStore.JobFolder(home,AgentGate.Job),"events.jsonl"));
        need(events.Any(e => e.Contains("\"event\":\"plan\"")) && events.Any(e => e.Contains("\"event\":\"result\"")),"the job's events written for the MCP server");
        shell.JobEnd(Cli.Interrupted);
        var state = Confined.ReadJson(home,Path.Combine(AgentStore.JobFolder(home,"job:20261210-190000-00aa"),"state.json"),4096);
        need(state["state"] as string == "interrupted" && (int)state["code"] == Cli.Interrupted && AgentStore.CurrentJob(home) == null && !Product.CleanEngineEnvironment,"its end: the state said, current.json gone");
        AgentGate.Job = "job:20261210-191000-00bb"; p.agentMinutes = 30; AgentGate.Bounds = AgentPolicy.Of(p);
        var clock = DateTime.UtcNow; shell.JobClock = () => clock;
        shell.agentStopped = false; shell.stoppedByPlayer = false; games = 0;
        shell.CliBenchProbe = job => { games++; clock = clock.AddMinutes(14); return Task.FromResult(new CliRunEnd { Folder = job.Folder, Result = CliChecksResult(job.Plan,60,48) }); };
        lines.Clear();
        CliRun = Req("bench","1","--matrix","taa=0,2","--origin","agent","--json");
        task = shell.CliMatrixRun(CliRun,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
        need(task.Wait(TimeSpan.FromSeconds(60)) && task.Result == Cli.Interrupted && games == 2 && Docs(lines).Any(x => x.Get("reason_id") as string == "budget_exceeded"),
            "30 minutes: the third game (28 + 4 > 30) does not start, budget_exceeded (" + games + " games)");
        shell.JobClock = null;
        AgentGate.Job = "job:20261210-192000-00cc"; p.agentMinutes = 30; AgentGate.Bounds = AgentPolicy.Of(p);
        shell.agentStopped = false; shell.agentStopReason = null; shell.stoppedByPlayer = false; games = 0;
        var spent = TimeSpan.FromMinutes(5);
        shell.JobElapsedProbe = () => spent;
        bool endedAtDeadline = false;
        shell.CliBenchProbe = job => {
            games++;
            if (games == 2) {
                spent = TimeSpan.FromMinutes(31);
                shell.JobTick();
                endedAtDeadline = shell.agentStopped && shell.agentStopReason == "budget_exceeded";
            }
            return Task.FromResult(new CliRunEnd { Folder = job.Folder, Result = CliChecksResult(job.Plan,60,48) });
        };
        lines.Clear();
        CliRun = Req("bench","1","--matrix","taa=0,2","--origin","agent","--json");
        task = shell.CliMatrixRun(CliRun,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
        need(task.Wait(TimeSpan.FromSeconds(60)) && task.Result == Cli.Interrupted && games == 2 && endedAtDeadline,"the minutes spent during a game: it is ended at once, code 5 (" + games + " games)");
        var late = Docs(lines).Last(x => x["event"] as string == "result");
        need(late["status"] as string == "interrupted" && late["reason"] as string == "budget_exceeded","the job: interrupted, budget_exceeded");
        shell.JobElapsedProbe = null;
        AgentStore.ClearCurrent(home,AgentGate.Job);
        AgentGate.Job = "job:20261210-193000-00dd";
        shell.agentStopped = false; shell.agentStopReason = null; shell.stoppedByPlayer = false; games = 0;
        shell.CliBenchProbe = job => {
            games++;
            var res = CliChecksResult(job.Plan,60,48);
            res.Overall.DriverCores = 0.9;
            return Task.FromResult(new CliRunEnd { Folder = job.Folder, Result = res });
        };
        shell.CliIdleProbe = () => { AgentStore.AskStop(home,AgentGate.Job); return Task.FromResult(0); };
        lines.Clear();
        CliRun = Req("bench","1","--matrix","taa=0,2","--origin","agent","--json");
        task = shell.CliMatrixRun(CliRun,g,"series-x",Benchmark.Builtin,null,GraphicsSettings.PathIn(shell.TitleHome(g)));
        need(task.Wait(TimeSpan.FromSeconds(60)) && task.Result == Cli.Interrupted && games == 1,"a stop asked while waiting to replay a game: no replay (" + games + " games)");
        shell.CliIdleProbe = null;
        AgentStore.ClearCurrent(home,AgentGate.Job);
        CliRun = Req("launch","1");
        shell.ApplySession(new System.Diagnostics.ProcessStartInfo("x.exe") { UseShellExecute = false });
        need(File.Exists(Path.Combine(shell.sessionFolder,CliResults.MarksFile)) && (bool)CliResults.Marks(shell.sessionFolder)["automated"],
            "a launch's session marked automated");
        CliRun = null;
        Files.RemoveTree(shell.sessionFolder);
        shell.ApplySession(new System.Diagnostics.ProcessStartInfo("x.exe") { UseShellExecute = false });
        need(!File.Exists(Path.Combine(shell.sessionFolder,CliResults.MarksFile)),"the window's own session: no mark");
        CliRun = Req("bench","1","--json");
        string blocked = Path.Combine(root,"blocked-run");
        Directory.CreateDirectory(Path.Combine(blocked,CliResults.MarksFile));
        int reached = 0;
        shell.CliBenchProbe = job => { reached++; return Task.FromResult(new CliRunEnd { Folder = job.Folder }); };
        var unmarked = shell.CliRunBench(new CliJob { Game = g, Plan = new List<BenchPass>(), Folder = blocked });
        need(unmarked.Wait(TimeSpan.FromSeconds(10)) && unmarked.Result.Result == null && reached == 0 && !shell.CliMark(blocked),"a run that cannot be marked is not started");
        CliRun = null;
        Console.WriteLine("cliStop: a stop asked between two games ends the job with code 5, its events and state written; a game that would pass the bounds does not start; the minutes spent end a game under way at once; a stop asked while waiting to replay a game prevents the replay; a launch's session marked automated, the window's not; a run that cannot be marked not started");
    }

    static void YieldChecks(string root,string home,Action<bool,string> need,List<string> lines) {
        var p = new Preferences { onboarded = true, language = "en", agentOn = true };
        GameEntry g;
        var shell = AgentShell(root,home,p,out g);
        string runAnswer = AgentStore.Sub(home,AgentStore.RunAnswer), runRequest = AgentStore.Sub(home,AgentStore.RunRequest);
        Directory.CreateDirectory(AgentStore.Agent(home));
        Func<string> answer = () => File.Exists(runAnswer) ? File.ReadAllText(runAnswer) : null;
        Action ask = () => File.WriteAllText(runRequest,"job:20261210-200000-0001");
        shell.playing = true; ask(); shell.AgentRunRequested();
        need(answer() == "window_busy" && !File.Exists(runRequest),"a game: the window stays (window_busy)");
        shell.playing = false; shell.warmGame = g; ask(); shell.AgentRunRequested();
        need(answer() == "prep_running","a preparation: the window stays (prep_running)");
        shell.warmGame = null; shell.page = "settings"; shell.section = "agents";
        shell.SayHolder();
        var holder = AgentStore.Holder(home);
        need(holder != null && holder["page"] as string == "settings:agents" && holder["state"] as string == "idle","its page said for its reopening");
        ask(); shell.AgentRunRequested();
        need(answer() == "yielded","idle: the window steps aside");
        File.WriteAllText(runAnswer,"window_busy");
        int code;
        var none = AgentGate.Yield(home,() => { File.WriteAllText(runAnswer,"window_busy"); return null; },out code);
        need(none == null && code == Cli.Busy && Cli.LastReason == "window_busy","the window busy: code 4, window_busy");
        int tries = 0;
        var got = AgentGate.Yield(home,() => ++tries < 2 ? null : new FileStream(Path.Combine(root,"lock-" + tries),FileMode.Create),out code);
        need(got != null && code == Cli.Ok,"the window gone: the lock taken");
        got.Dispose();
        CliRun = Req("bench","1","--origin","agent");
        var previous = AgentBanner.OpenProbe;
        try {
            AgentBanner.OpenProbe = (step,steps) => true;
            File.WriteAllText(Path.Combine(home,AgentStore.OpenRequest),"open");
            shell.OpenRequested();
            need(shell.agentStopped && shell.agentStopReason == "player_wants_to_play" && shell.agentReopen,"Kelvaroq opened: the job stops, the window opens after");
            shell.agentStopped = false;
            AgentBanner.OpenProbe = (step,steps) => false;
            File.WriteAllText(Path.Combine(home,AgentStore.OpenRequest),"open");
            shell.OpenRequested();
            need(!shell.agentStopped,"Let it finish: the job goes on");
        } finally { AgentBanner.OpenProbe = previous; }
        Console.WriteLine("cliYield: the window stays during a game and a preparation, steps aside idle with its page kept; the command reads its answer or takes the lock; Kelvaroq opened during a job asks Stop and open or Let it finish");
    }

    static void SteamChecks(string root,string home,Action<bool,string> need,List<string> lines) {
        var p = new Preferences { onboarded = true, language = "en", agentOn = true };
        GameEntry g;
        var shell = AgentShell(root,home,p,out g);
        need(!shell.CliSteamRequested(),"the window's own: Steam's usual path");
        CliRun = Req("bench","1","--origin","agent","--json");
        File.WriteAllText(Path.Combine(home,Product.SteamRequest),"title.exe");
        lines.Clear();
        need(shell.CliSteamRequested(),"a command's: the command answers");
        need(shell.agentStopped && shell.agentStopReason == "player_wants_to_play" && shell.ExitStatus == Cli.Interrupted,"the job stops for the player: code 5");
        need(Docs(lines).Any(x => x.Get("reason_id") as string == "player_wants_to_play"),"player_wants_to_play said");
        Console.WriteLine("cliSteamYield: a start from Steam stops a command's job with code 5 (player_wants_to_play), the window's own path unchanged");
    }

    static void ApplyChecks(string root,string home,Action<bool,string> need,List<string> lines) {
        var p = new Preferences { onboarded = true, language = "en", agentOn = true };
        GameEntry g;
        var shell = AgentShell(root,home,p,out g);
        string file = GraphicsSettings.PathIn(shell.TitleHome(g));
        var before = GraphicsSettings.LoadFile(file);
        int code;
        AgentPolicy.ConsentProbe = ask => "granted";
        Func<Cli.Request,int> apply = request => {
            if (request == null) return Cli.Usage;
            int gate = AgentGate.AskPlayer(request,home);
            return gate == Cli.Ok ? shell.CliApply(request) : gate;
        };
        Cli.Sink = lines.Add;
        var save = Req("profile","save","Fast","--set","upscaler=fsr","--set","upscaler_mode=performance","--json");
        code = CliGate.Pass(save,home,new string[0]);
        if (code == Cli.Ok) code = CliInfo.Change(save,home);
        need(code == Cli.Ok,"a profile saved");
        CliRun = Req("settings","apply","1","--profile","Fast","--origin","agent","--json");
        lines.Clear();
        code = apply(CliRun);
        var said = Docs(lines).Last();
        need(code == Cli.Ok && said["mode"] as string == "apply" && AgentStore.IsBackup(said["backup"] as string),"applied, its backup said");
        need(shell.CliApply(CliRun) == Cli.Consent,"an approval cannot be reused");
        var changed = Req("settings","apply","1","--profile","Fast");
        need(AgentGate.AskPlayer(changed,home) == Cli.Ok,"profile approved before edit");
        string profileFile = Path.Combine(CliProfiles.Folder(home),"Fast.json");
        string original = File.ReadAllText(profileFile);
        File.WriteAllText(profileFile,original.Replace("\"fsr\"","\"off\""));
        try {
            string previous = File.ReadAllText(file);
            need(shell.CliApply(changed) == Cli.Consent && File.ReadAllText(file) == previous,"a changed profile cannot use its old approval");
        } finally { File.WriteAllText(profileFile,original); }
        var after = GraphicsSettings.LoadFile(file);
        need(after.Upscaler == "fsr" && after.DlssMode == "performance" && after.Resolution == before.Resolution,"the profile's fields written, the others kept");
        string backups = Path.Combine(AgentStore.Sub(home,AgentStore.Backups),TitleKey(g));
        need(File.Exists(Path.Combine(backups,(string)said["backup"] + ".json")),"the backup in agent\\backups");
        var restore = Req("settings","restore","1","--backup",(string)said["backup"]);
        need(AgentGate.AskPlayer(restore,home) == Cli.Ok,"backup approved before edit");
        string backupFile = Path.Combine(backups,(string)said["backup"] + ".json");
        string backupText = File.ReadAllText(backupFile), beforeRestore = File.ReadAllText(file);
        try {
            File.WriteAllText(backupFile,backupText + " ");
            need(shell.CliApply(restore) == Cli.Consent && File.ReadAllText(file) == beforeRestore,"changed backup refused before restore");
        } finally { File.WriteAllText(backupFile,backupText); }
        need(apply(Req("settings","restore","1","--backup","../../settings","--origin","agent")) != Cli.Ok,"a backup's id with a path refused");
        need(apply(Req("settings","restore","1","--backup","20200101-000000","--origin","agent")) == Cli.NoGame,"an unknown backup: not found");
        lines.Clear();
        code = apply(Req("settings","restore","1","--origin","agent","--json"));
        need(code == Cli.Ok && GraphicsSettings.LoadFile(file).Upscaler == before.Upscaler,"restored: the settings as they were");
        need(Directory.GetFiles(backups,"*.json").Length == 2,"the settings replaced by the restore kept too");
        Func<string,string> raw = f => File.Exists(f) ? Convert.ToBase64String(File.ReadAllBytes(f)) : null;
        Func<int> backupCount = () => Directory.Exists(backups) ? Directory.GetFiles(backups,"*.json").Length : 0;
        File.Delete(file);
        int kept = backupCount();
        code = apply(Req("settings","apply","1","--profile","Nowhere","--origin","agent"));
        need(code != Cli.Ok,"an unknown profile is refused (code " + code + ")");
        need(!File.Exists(file),"an unknown profile on a game without settings: no file created");
        need(backupCount() == kept,"an unknown profile: no backup taken (" + kept + " before, " + backupCount() + " after)");
        string bare = "{\"format\":\"kelvaroq-graphics\",\"version\":1,\"upscaler\":\"fsr\"}";
        File.WriteAllText(file,bare);
        string bytes = raw(file);
        code = apply(Req("settings","apply","1","--profile","Nowhere","--origin","agent"));
        need(code != Cli.Ok && raw(file) == bytes && backupCount() == kept,"an unknown profile on a file without a language: the bytes unchanged");
        File.Delete(file);
        lines.Clear();
        code = apply(Req("settings","apply","1","--profile","Fast","--origin","agent","--json"));
        need(code == Cli.Ok && File.Exists(file),"applied on a game without settings: the file created from the defaults");
        need(GraphicsSettings.LoadFile(file).HasLanguage,"the language in the file the apply creates");
        code = apply(Req("settings","restore","1","--backup",(string)Docs(lines).Last()["backup"],"--origin","agent"));
        need(code == Cli.Ok && !File.Exists(file),"restored: a game that had no settings has none again");
        File.WriteAllText(file,bare);
        bytes = raw(file);
        lines.Clear();
        code = apply(Req("settings","apply","1","--profile","Fast","--origin","agent","--json"));
        string withFile = (string)Docs(lines).Last()["backup"];
        need(code == Cli.Ok && raw(file) != bytes,"applied over a file without a language");
        code = apply(Req("settings","restore","1","--backup",withFile,"--origin","agent"));
        need(code == Cli.Ok && raw(file) == bytes,"restored: the file's exact bytes");
        var player = new Dictionary<string,object> { {"format","kelvaroq-graphics"}, {"version",1}, {"language","en"}, {"motion_blur",false}, {"upscaler","fsr"},
            {"display",new Dictionary<string,object> { {"mode","borderless"}, {"width",1280}, {"height",720}, {"refresh",75} }}, {"audio",new Dictionary<string,object> { {"volume",33}, {"device","speakers"} }} };
        Action<string,Dictionary<string,object>> profile = (name,settings) => Files.WriteAtomic(Path.Combine(CliProfiles.Folder(home),name + ".json"),Files.Json.Serialize(new Dictionary<string,object> {
            {"format",Presets.Format}, {"version",Presets.Version}, {"name",name}, {"graphics_version",GraphicsSettings.Version}, {"saved_at","2026-12-01T00:00:00Z"}, {"settings",settings} }));
        profile("Single",new Dictionary<string,object> { {"upscaler","dlss"} });
        profile("Nested",new Dictionary<string,object> { {"audio",new Dictionary<string,object> { {"volume",80} }}, {"display",new Dictionary<string,object> { {"refresh",144} }} });
        Files.WriteAtomic(file,Files.Json.Serialize(player));
        code = apply(Req("settings","apply","1","--profile","Single","--origin","agent"));
        var doc = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
        var shown = doc.Get("display") as Dictionary<string,object>;
        var sound = doc.Get("audio") as Dictionary<string,object>;
        need(code == Cli.Ok && doc.Get("upscaler") as string == "dlss","a profile with one setting: that setting written");
        need(doc.Get("motion_blur") is bool && !(bool)doc["motion_blur"] && doc.Get("language") as string == "en","a profile with one setting: the other fields kept");
        need(shown != null && shown.Count == 4 && (int)shown["width"] == 1280 && sound != null && sound.Count == 2 && (int)sound["volume"] == 33,"a profile with one setting: the display and audio objects kept");
        code = apply(Req("settings","apply","1","--profile","Nested","--origin","agent"));
        doc = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
        shown = doc.Get("display") as Dictionary<string,object>;
        sound = doc.Get("audio") as Dictionary<string,object>;
        need(code == Cli.Ok,"a profile with nested keys applied");
        need(shown != null && (int)shown["refresh"] == 144 && (int)shown["width"] == 1280 && (int)shown["height"] == 720 && shown["mode"] as string == "borderless","a nested key: written, its siblings kept");
        need(sound != null && (int)sound["volume"] == 80 && sound["device"] as string == "speakers","a nested key in the audio object: written, the device kept");
        need(doc.Get("upscaler") as string == "dlss" && doc.Get("motion_blur") is bool,"a nested key: the rest of the file kept");
        need(!Presets.Applied(player,new Presets.Preset { Name = "Own", Settings = new Dictionary<string,object> { {"upscaler","dlss"} } },DateTime.UtcNow).ContainsKey("motion_blur"),"a player's preset: not merged");
        Directory.CreateDirectory(Presets.Folder(home));
        Files.WriteAtomic(Path.Combine(Presets.Folder(home),"Own.json"),Presets.Export(new Presets.Preset { Name = "Own", Settings = new Dictionary<string,object> { {"upscaler","xess"} } }));
        Files.WriteAtomic(file,Files.Json.Serialize(player));
        code = apply(Req("settings","apply","1","--profile","Own"));
        doc = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
        need(code == Cli.Ok && doc.Get("upscaler") as string == "xess" && doc.Get("motion_blur") is bool && doc.Get("display") is Dictionary<string,object>,
            "a player's preset applied by a command: its keys written, nothing else of the file lost");
        EnginePidsProbe = () => new[]{ 4242 };
        need(apply(Req("settings","apply","1","--profile","Fast")) == Cli.Busy && Cli.LastReason == "engine_running","never while an engine runs");
        Console.WriteLine("cliApply: a profile written into the game's settings after a backup (agent\\backups), its other settings kept, restored; an unknown profile changes nothing, a game without settings has none again after a restore, a partial profile (nested keys too) keeps every other field; ids checked; never while an engine runs");
    }
}
}
