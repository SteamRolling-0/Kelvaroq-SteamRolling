// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal static class CliInfoChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("cliInfo: " + what); }
    static List<Dictionary<string,object>> Said(Func<int> run,out int code) {
        var lines = new List<string>();
        Cli.Sink = lines.Add; Cli.AsJson = true;
        try { code = run(); } finally { Cli.Sink = null; Cli.AsJson = false; }
        return lines.Select(l => Files.Json.Deserialize<Dictionary<string,object>>(l)).ToList();
    }
    static Cli.Request Parse(params string[] args) {
        string error;
        var r = Cli.Parse(args,out error);
        Need(r != null,"parse " + String.Join(" ",args) + ": " + error);
        return r;
    }
    static bool Refused(params string[] args) { string error; return Cli.Parse(args,out error) == null; }
    internal static void Run(string root,string home) {
        Need(Cli.Consent == 7 && Cli.Quota == 8,"codes 7 and 8");
        Need(Cli.Help("en").Contains("7 consent") && Cli.Help("fr").Contains("7 accord") && Cli.Help("en").Contains("8 quota"),"codes 7 and 8 in both helps");
        foreach (var c in new[]{"list","config","status","schema","profile","results","sessions","shots"}) Need(Cli.ReadOnly(Parse(c == "profile" || c == "results" || c == "sessions" ? new[]{c,"list"} : c == "shots" ? new[]{c,"list","run:20261209-120000"} : new[]{c})),c + " reads without the lock");
        Need(Cli.ReadOnly(Parse("settings")) && Cli.ReadOnly(Parse("settings","get","1")) && Cli.ReadOnly(Parse("settings","validate","-")) && !Cli.ReadOnly(Parse("settings","apply","1","--profile","x"))
            && !Cli.ReadOnly(Parse("bench","1")) && !Cli.ReadOnly(Parse("send","run:20261209-120000")),"what reads and what does not");
        Need(!Cli.ReadOnly(Parse("stop")) && CliGate.RouteOf(Parse("stop")) == CliGate.Route.Stop && !Cli.ReadOnly(Parse("profile","save","x","--set","upscaler=off"))
            && CliGate.RouteOf(Parse("profile","delete","x")) == CliGate.Route.Profile,"a stop and a profile change run without the lock, never as reads");
        var r = Parse("results","frames","run:20261209-120000","--zone","2","--step-ms","250","--json","--origin","agent");
        Need(r.Sub == "frames" && r.Words.SequenceEqual(new[]{"run:20261209-120000"}) && r.Zone == 2 && r.StepMs == 250 && r.Agent,"results frames' arguments");
        r = Parse("shots","get","run:20261209-120000","zone1-12h-q1","--max-width","640","--crop","0,0,960,540");
        Need(r.Sub == "get" && r.MaxWidth == 640 && r.Crop.SequenceEqual(new[]{0,0,960,540}),"shots get's arguments");
        r = Parse("bench","1","--set","upscaler=dlss","--matrix","upscaler_mode=quality,performance","--order","random","--seed","7","--dry-run","--max-games","10");
        Need(r.Matrixed && r.Sets.Count == 1 && r.Seed == 7 && r.DryRun && r.MaxGames == 10,"a matrix's arguments");
        Need(Parse("status","1","--wait-prep","--timeout","30").WaitPrep && Parse("profile","save","x","--set","reflex=on").Sets.Count == 1,"status --wait-prep, profile save --set");
        Need(Refused("results","show") && Refused("results","compare","a") && Refused("shots","get","run:x") && Refused("status","--wait-prep") && Refused("config","1")
            && Refused("settings","frob") && Refused("settings","apply","1") && Refused("profile","save","x") && Refused("bench","1","--seed","3")
            && Refused("bench","1","--sweep","reflex","--set","upscaler=dlss") && Refused("list","--zone","1") && Refused("bench","1","--max-games","25")
            && Refused("launch","1","--profile","C:\\x.json","--origin","agent") && Refused("results","list","--crop","0,0,1,1") && Refused("shots","list","run:x","--max-width","5000"),
            "wrong arguments of the new commands refused");
        var lines = new List<string>();
        Cli.Sink = lines.Add; Cli.AsJson = true;
        try {
            Cli.Error("x","agent_disabled");
            bool threw = false;
            try { Cli.Error("x","no_such_reason"); } catch (ArgumentException) { threw = true; }
            Need(threw,"a reason outside the list refused by the code itself");
            Cli.AsJson = false; Cli.Error("y","consent_timeout");
        } finally { Cli.Sink = null; Cli.AsJson = false; }
        Need(lines[0].Contains("\"reason_id\":\"agent_disabled\"") && lines[1].Contains("[consent_timeout]"),"reason_id in the JSON and the text");

        string title = Path.Combine(root,"title-info"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        var prefs = new Preferences { onboarded = true, language = "en", agentOn = true };
        AgentPolicy.AvailableProbe = () => true;
        var game = new GameEntry { path = Path.Combine(title,"title.exe"), title = "Stand-in", console = "series-x", profile = "default", shaders = "ready", pipelines = 100, prepared = 100 };
        prefs.library.Add(game);
        prefs.Write(home);
        string titleHome = CliInfo.TitleHome(home,game); Directory.CreateDirectory(titleHome);
        File.WriteAllText(Path.Combine(titleHome,"capabilities.json"),"{\"format\":\"kelvaroq-capabilities\",\"card\":{\"tier\":\"rtx50\"},\"driver_cache_views\":{\"dir\":\"D:\\\\Data\\\\x\"},\"note\":\"D:\\\\Games\\\\x.exe\"}");
        GraphicsSettings.Ensure(titleHome,"en");
        var gs = GraphicsSettings.LoadFile(GraphicsSettings.PathIn(titleHome));
        GameMenu.Choose(gs,GameMenu.Find("reflex"),"boost"); gs.Save(titleHome,"launcher");
        string run = Path.Combine(Benchmark.Runs(home),"20261209-120000"); Directory.CreateDirectory(run);
        Benchmark.Save(run,CliChecksResult(),null);
        File.WriteAllText(Path.Combine(run,Benchmark.PlanFile),"{\"format\":\"kelvaroq-virage-plan\",\"version\":1,\"passes\":[{\"pass\":1,\"zone\":1},{\"pass\":2,\"zone\":2}]}");
        var csv = new System.Text.StringBuilder("elapsed_seconds,qpc_ticks,qpc_hz,swap_chain,frametime_ms,pass,phase,generated\n");
        for (int i = 0; i < 400; i++) {
            double ms = i == 150 ? 120 : i == 300 ? 60 : 16.6;
            int pass = i < 200 ? 1 : 2;
            csv.Append((i * 0.0166).ToString("0.000000",CultureInfo.InvariantCulture)).Append(',').Append(1000000 + i * 166000L).Append(",10000000,0x1,")
               .Append(ms.ToString("0.0000",CultureInfo.InvariantCulture)).Append(',').Append(pass).Append(",flight,0\n");
        }
        File.WriteAllText(Path.Combine(run,"frames.csv"),csv.ToString());
        File.WriteAllText(Path.Combine(run,Benchmark.ProbeFile),"qpc_ns,driver_cores,background_cpu\n100000000,0.2,3\n2100000000,0.3,4\n");
        string shots = Path.Combine(run,BenchCaptures.FolderName); Directory.CreateDirectory(shots);
        Jpeg(Path.Combine(shots,"zone1-12h-q1.jpg"),1920,1080);
        Jpeg(Path.Combine(shots,"zone2-22h-q3.jpg"),1920,1080);
        File.WriteAllText(Path.Combine(shots,BenchCaptures.ManifestFile),"{\"format\":\"kelvaroq-bench-shots\",\"version\":1,\"shots\":[{\"file\":\"zone1-12h-q1.jpg\",\"zone\":1,\"pass\":1,\"checkpoint\":\"quarter\",\"hour\":12,\"width\":1920,\"height\":1080,\"bytes\":1000},"
            + "{\"file\":\"zone2-22h-q3.jpg\",\"zone\":2,\"pass\":2,\"checkpoint\":\"three_quarters\",\"hour\":22,\"width\":1920,\"height\":1080,\"bytes\":1000},{\"file\":\"..\\\\..\\\\settings.jpg\",\"zone\":1}]}");
        string window = Path.Combine(Benchmark.Runs(home),WindowRun); Directory.CreateDirectory(window);
        Benchmark.Save(window,CliChecksResult(),null);
        string other = Path.Combine(Benchmark.Runs(home),"20261209-130000"); Directory.CreateDirectory(other);
        Benchmark.Save(other,CliChecksResult(),null);
        Directory.CreateDirectory(Path.Combine(other,BenchCaptures.FolderName));
        Jpeg(Path.Combine(other,BenchCaptures.FolderName,"zone1-12h-q1.jpg"),1920,1080);
        File.Copy(Path.Combine(shots,BenchCaptures.ManifestFile),Path.Combine(other,BenchCaptures.FolderName,BenchCaptures.ManifestFile));
        string sweep = Path.Combine(Benchmark.Runs(home),"20261209-140000-sweep");
        Directory.CreateDirectory(Path.Combine(sweep,"step-1"));
        Benchmark.Save(Path.Combine(sweep,"step-1"),CliChecksResult(),null);
        File.WriteAllText(Path.Combine(sweep,CliBench.SweepFile),"{\"format\":\"kelvaroq-cli-sweep\",\"version\":1,\"setting\":\"reflex\",\"started_utc\":\"2026-12-09T14:00:00Z\",\"result\":{\"status\":\"done\",\"game\":\"Stand-in\"}}");
        File.WriteAllText(Path.Combine(sweep,CliResults.MarksFile),"{\"origin\":\"agent\",\"automated\":true,\"sweep\":\"sweep:20261209-140000-sweep\"}");
        var schema = CliInfo.SchemaDoc();
        var events = (Dictionary<string,object>)schema["events"];
        Func<string,IList> keysOf = e => (IList)events[e];

        try {
            CliInfo.HardwareProbe = Hardware.Sample;
            AgentPolicy.PowerProbe = () => new AgentPolicy.Power { Battery = false, OnBattery = false };
            int code;
            var docs = Said(() => CliInfo.Run(Parse("config","--json","--origin","agent"),home),out code);
            Need(code == Cli.Ok && docs[0]["event"] as string == "config" && docs[0].Keys.SequenceEqual(CliInfo.ConfigKeys),"config's keys (" + String.Join(",",docs[0].Keys) + ")");
            var card = (Dictionary<string,object>)((ArrayList)docs[0]["cards"])[0];
            Need((string)card["name"] == "NVIDIA GeForce RTX 5080" && (bool)card["rebar"] && !card.ContainsKey("device"),"config's card, without its device id");
            var caps = (Dictionary<string,object>)((Dictionary<string,object>)((ArrayList)docs[0]["games"])[0])["capabilities"];
            Need(!caps.ContainsKey("driver_cache_views") && !caps.ContainsKey("note") && ((Dictionary<string,object>)caps["card"])["tier"] as string == "rtx50","capabilities filtered: no path, no driver cache's files");
            string text = String.Join("\n",docs.Select(d => Files.Json.Serialize(d)));
            Need(!text.Contains(Environment.MachineName) && !text.Contains(Environment.UserName + "\\") && !text.Contains(root),"config says no machine name, user name or path");

            docs = Said(() => CliInfo.Run(Parse("list","--json"),home),out code);
            Need(code == Cli.Ok && docs[0]["event"] as string == "game" && docs[0]["title"] as string == "Stand-in" && (int)docs.Last()["games"] == 1 && docs[0]["path"] != null,"list read without the lock");
            docs = Said(() => CliInfo.Run(Parse("list","--json","--origin","agent"),home),out code);
            Need(docs[0]["path"] == null,"an agent's list: no executable's path");

            CliInfo.EnginesProbe = () => new List<int>();
            docs = Said(() => CliInfo.Run(Parse("status","1","--json"),home),out code);
            Need(code == Cli.Ok && docs[0].Keys.SequenceEqual(CliInfo.StatusKeys) && !(bool)docs[0]["engine_running"] && docs[0]["window"] as string == "closed","status's keys, nothing running");
            var st = (Dictionary<string,object>)((ArrayList)docs[0]["games"])[0];
            Need(st.Keys.SequenceEqual(CliInfo.GameStateKeys) && st["shaders"] as string == "ready","a game's state");
            CliInfo.EnginesProbe = () => new List<int>{ 4242 };
            AgentStore.SayHolder(home,"window","preparing","Stand-in","library");
            docs = Said(() => CliInfo.Run(Parse("status","--json"),home),out code);
            Need((bool)docs[0]["engine_running"] && docs[0]["window"] as string == "open" && ((Dictionary<string,object>)((ArrayList)docs[0]["games"])[0])["shaders"] as string == "building","an engine and the window's preparation: building");
            int waits = 0;
            CliInfo.WaitStep = () => { if (++waits == 2) AgentStore.SayHolder(home,"window","idle",null,"library"); return 2000; };
            docs = Said(() => CliInfo.Run(Parse("status","1","--wait-prep","--timeout","60","--json"),home),out code);
            Need(code == Cli.Ok && waits == 2 && docs.Last()["event"] as string == "result" && docs.Last()["shaders"] as string == "ready","--wait-prep waits for the preparation's end");
            AgentStore.SayHolder(home,"window","preparing","Stand-in","library");
            waits = 0; CliInfo.WaitStep = () => { waits++; return 20000; };
            docs = Said(() => CliInfo.Run(Parse("status","1","--wait-prep","--timeout","30","--json"),home),out code);
            Need(code == Cli.Interrupted && waits == 2,"--wait-prep's timeout: code 5");
            AgentStore.ForgetHolder(home);

            docs = Said(() => CliInfo.Run(Parse("schema","--json"),home),out code);
            Need(code == Cli.Ok && docs[0]["format"] as string == "kelvaroq-cli-schema" && ((ArrayList)docs[0]["reasons"]).Count == Cli.Reasons.Length
                && ((Dictionary<string,object>)docs[0]["exit_codes"]).Count == 9 && ((ArrayList)docs[0]["constraints"]).Count == CliMatrix.Rules.Length,"schema: codes, reasons, constraints");

            docs = Said(() => CliInfo.Run(Parse("results","list","--json"),home),out code);
            var ids = docs.Where(d => d["event"] as string == "run").Select(d => d["id"] as string).ToList();
            Need(code == Cli.Ok && ids.Contains("run:20261209-120000") && ids.Contains("sweep:20261209-140000-sweep") && ids.Contains("sweep:20261209-140000-sweep/step-1"),"results list (" + String.Join(",",ids) + ")");
            var row = docs.First(d => d["event"] as string == "run");
            Need(row.Keys.SequenceEqual(new[]{"event"}.Concat(CliResults.RunKeys)) && ((string)row["folder"]).StartsWith("%KELVAROQ%",StringComparison.Ordinal),"a run's keys, its folder masked");
            Need(ids.Contains("run:" + WindowRun),"a window's run, its folder's suffix 32 hex digits, listed (" + String.Join(",",ids) + ")");
            var zones = (docs.First(d => d["id"] as string == "run:" + WindowRun)["zones"] as ArrayList ?? new ArrayList()).Cast<Dictionary<string,object>>().ToList();
            Need(zones.Count == 2 && zones.All(z => z.Keys.SequenceEqual(CliResults.ZoneKeys)) && (int)zones[1]["zone"] == 2 && Convert.ToDouble(zones[0]["fps"],CultureInfo.InvariantCulture) == 60
                && Convert.ToDouble(zones[0]["worst"],CultureInfo.InvariantCulture) == 40,"a run's zones in its row (" + zones.Count + ")");
            docs = Said(() => CliInfo.Run(Parse("results","show","run:" + WindowRun,"--json"),home),out code);
            Need(code == Cli.Ok && docs[0]["id"] as string == "run:" + WindowRun && docs[0]["results"] is Dictionary<string,object>,"a window's run shown by its id");
            Said(() => CliInfo.Run(Parse("results","show","run:" + WindowRun + "0","--json"),home),out code);
            Need(code == Cli.Usage,"a suffix over 32 characters refused");
            docs = Said(() => CliInfo.Run(Parse("results","list","--json"),home),out code);
            var marks = (Dictionary<string,object>)docs.First(d => d["id"] as string == "sweep:20261209-140000-sweep/step-1")["marks"];
            Need(marks["origin"] as string == "agent" && (bool)marks["automated"] && !(bool)marks["sendable"],"a sweep's step marked automated, never sendable");
            docs = Said(() => CliInfo.Run(Parse("results","show","run:20261209-120000","--json"),home),out code);
            Need(code == Cli.Ok && docs[0]["results"] is Dictionary<string,object> && (int)docs[0]["shots"] == 2,"results show");
            docs = Said(() => CliInfo.Run(Parse("results","frames","run:20261209-120000","--step-ms","1000","--json"),home),out code);
            var frames = docs.Last();
            Need(code == Cli.Ok && frames.Keys.SequenceEqual(CliResults.FramesKeys),"frames' keys (" + String.Join(",",frames.Keys) + ")");
            var stutters = ((ArrayList)frames["stutters"]).Cast<Dictionary<string,object>>().ToList();
            Need(stutters.Count == 2 && (int)stutters[0]["over"] == 100 && (int)stutters[0]["zone"] == 1 && (int)stutters[1]["over"] == 50 && (int)stutters[1]["zone"] == 2,"the stutters over 100 and 50 ms with their zone");
            Need(((ArrayList)frames["probe"]).Count == 2 && ((ArrayList)frames["slices"]).Count >= 6,"the probe on the frames' clock, the slices");
            docs = Said(() => CliInfo.Run(Parse("results","frames","run:20261209-120000","--zone","2","--limit","10","--offset","5","--json"),home),out code);
            Need(code == Cli.Ok && ((ArrayList)docs.Last()["frames"]).Count == 10 && (int)docs.Last()["next_offset"] == 15,"frames paged, one zone");
            docs = Said(() => CliInfo.Run(Parse("results","compare","run:20261209-120000","run:20261209-130000","--json"),home),out code);
            Need(code == Cli.Ok && (bool)docs.Last()["comparable"] && docs.Last()["verdict"] as string == CliBench.NoEffect,"compare: the same figures, no effect");
            foreach (var bad in new[]{"run:..\\..\\settings","run:20261209-120000/..\\..","sweep:20261209-120000","run:C:\\Windows","20261209-12000"}) {
                Said(() => CliInfo.Run(Parse("results","show",bad,"--json"),home),out code);
                Need(code == Cli.Usage,"a bad id refused: " + bad);
            }
            Said(() => CliInfo.Run(Parse("results","show","run:20261209-999999","--json"),home),out code);
            Need(code == Cli.NoGame,"an unknown run: not found");
            string outside = Path.Combine(root,"outside"); Directory.CreateDirectory(outside);
            Need(Confined.Check(home,Path.Combine(home,"..","outside"),out text) == null && text == "outside_root","a path out of the folder refused");
            string link = Path.Combine(Benchmark.Runs(home),"20261209-150000");
            if (Junction(link,outside)) {
                Said(() => CliInfo.Run(Parse("results","show","run:20261209-150000","--json"),home),out code);
                Need(code == Cli.Refused,"a run through a junction refused (code " + code + ")");
                Directory.Delete(link);
            }

            CliShots.AllowedProbe = () => false;
            docs = Said(() => CliInfo.Run(Parse("shots","list","run:20261209-120000","--json","--origin","agent"),home),out code);
            Need(code == Cli.Ok && docs.Count(d => d["event"] as string == "shot") == 2,"shots list: the two captures, never the one that names a path");
            Said(() => CliGate.Pass(Parse("shots","get","run:20261209-120000","zone1-12h-q1","--json","--origin","agent","--owner","0123456789abcdef0123456789abcdef"),home,new string[0]),out code);
            Need(code == Cli.Consent,"a capture refused to an agent without the player's permission: code 7");
            CliShots.AllowedProbe = () => true;
            docs = Said(() => CliInfo.Run(Parse("shots","get","run:20261209-120000","zone1-12h-q1","--crop","960,540,960,540","--max-width","640","--json","--origin","agent"),home),out code);
            var view = docs.Last();
            Need(code == Cli.Ok && view.Keys.SequenceEqual(CliShots.ViewKeys) && (int)view["width"] == 640 && (int)view["height"] == 360 && (int)view["source_width"] == 1920,"a capture cropped and made smaller");
            Need(File.Exists(Path.Combine(AgentStore.Sub(home,AgentStore.View),(string)view["view"])),"the copy in agent\\view");
            Said(() => CliInfo.Run(Parse("shots","get","run:20261209-120000","..\\settings","--json"),home),out code);
            Need(code == Cli.Usage,"a capture's name with a path refused");
            Said(() => CliInfo.Run(Parse("shots","get","run:20261209-120000","zone1-12h-q1","--crop","1800,0,960,540","--json"),home),out code);
            Need(code == Cli.Usage,"a crop out of the picture refused");
            docs = Said(() => CliInfo.Run(Parse("shots","pair","run:20261209-120000","run:20261209-130000","--json"),home),out code);
            Need(code == Cli.Ok && ((ArrayList)docs.Last()["pairs"]).Count == 2,"two runs' captures paired by zone, hour and point");

            AgentPolicy.ConsentProbe = ask => "granted";
            Func<Cli.Request,int> change = q => { int gate = CliGate.Pass(q,home,new string[0]); return gate != Cli.Ok ? gate : CliInfo.Change(q,home); };
            docs = Said(() => change(Parse("profile","save","Quick DLSS","--set","upscaler=dlss","--set","upscaler_mode=performance","--set","taa=2","--json")),out code);
            var saved = (Dictionary<string,object>)docs.Last()["settings"];
            Need(code == Cli.Ok && saved.Keys.OrderBy(k => k).SequenceEqual(new[]{"dlss_mode","title_settings","upscaler"}) && saved["upscaler"] as string == "dlss"
                && saved["dlss_mode"] as string == "performance","a profile from settings: their fields only (" + String.Join(",",saved.Keys) + ")");
            Need(File.Exists(Path.Combine(CliProfiles.Folder(home),"Quick DLSS.json")) && !Directory.Exists(Presets.Folder(home)),"in agent\\profiles, never the player's presets");
            docs = Said(() => CliInfo.Run(Parse("profile","list","--json"),home),out code);
            Need(docs.Count(d => d["event"] as string == "profile") == 1,"profile list");
            Need(Refused("profile","save","Bad","--set","KELVAROQ_MEMORY_CENSUS=1"),"an engine variable never in a profile");
            Said(() => change(Parse("profile","save","Bad","--set","reflex=turbo","--json")),out code);
            Need(code == Cli.Refused,"a value outside the choices refused");
            AgentPolicy.ConsentProbe = null;
            docs = Said(() => CliInfo.Run(Parse("settings","get","1","--json"),home),out code);
            Need(code == Cli.Ok && docs.Last().Keys.SequenceEqual(CliProfiles.GetKeys) && ((Dictionary<string,object>)docs.Last()["settings"])["reflex"] as string == "boost"
                && ((string)docs.Last()["file"]).StartsWith("%KELVAROQ%",StringComparison.Ordinal),"settings get: the game's values, its file masked");
            Confined.InputProbe = () => new MemoryStream(System.Text.Encoding.UTF8.GetBytes("{\"upscaler\":\"off\",\"upscaler_mode\":\"quality\",\"KELVAROQ_TRACY\":\"1\"}"));
            docs = Said(() => CliInfo.Run(Parse("settings","validate","-","--json","--origin","agent"),home),out code);
            Confined.InputProbe = null;
            var keys = ((ArrayList)docs.Last()["keys"]).Cast<Dictionary<string,object>>().ToList();
            Need(code == Cli.Refused && !(bool)docs.Last()["valid"] && keys.Single(k => (string)k["key"] == "KELVAROQ_TRACY")["reason"] as string == "forbidden_variable"
                && ((ArrayList)docs.Last()["constraints"]).Count == 1,"validate: an engine variable refused, upscaler_mode without DLSS or FSR said");
            string parseError;
            Need(Cli.Parse(new[]{"settings","validate",Path.Combine(root,"elsewhere.json"),"--json"},out parseError) == null,"a file named on the command line refused: the standard input only");

            docs = Said(() => CliInfo.Change(Parse("stop","--json"),home),out code);
            Need(code == Cli.Ok && docs.Last()["status"] as string == "none","stop without a job");
            int pid; using (var self = Process.GetCurrentProcess()) pid = self.Id;
            AgentStore.WriteCurrent(home,new Dictionary<string,object> { {"job_id","job:20261209-120000-abcd"}, {"pid",pid}, {"state","running"} });
            docs = Said(() => CliInfo.Change(Parse("stop","--json"),home),out code);
            Need(code == Cli.Ok && docs.Last()["status"] as string == "requested" && AgentStore.StopAsked(home,"job:20261209-120000-abcd") && !AgentStore.StopAsked(home,"job:20261209-120000-abcd"),
                "stop asked of the job under way, read once");
            Need(AgentStore.IsJob("job:20261209-120000-abcd") && !AgentStore.IsJob("job:../x") && AgentStore.IsJob(AgentStore.NewJob(DateTime.UtcNow)),"a job's id");
            AgentStore.Audit(home,"agent","results list","--json",null,0,0.2);
            var audit = AgentStore.AuditTail(home,5);
            Need(audit.Count >= 1 && audit[0]["command"] as string == "results list" && (int)audit[0]["code"] == 0,"agent\\audit.jsonl");
        } finally {
            CliInfo.HardwareProbe = null; CliInfo.EnginesProbe = null; AgentPolicy.PowerProbe = null; CliShots.AllowedProbe = null; AgentPolicy.AvailableProbe = null;
            CliInfo.WaitStep = () => { System.Threading.Thread.Sleep(2000); return 2000; };
        }
        Console.WriteLine("cliInfo: the new commands' arguments, codes 7 and 8, the reasons; config, status and --wait-prep, schema, results list (a window run's 32-hex id, its zones)/show/frames/compare, captures listed, copied, cropped, paired and refused without permission, profiles, settings get and validate, stop; ids and paths kept inside the folder");
    }
    const string WindowRun = "20261209-160000-0123456789abcdef0123456789abcdef";
    static Benchmark.Result CliChecksResult() { return Shell.CliChecksResult(new List<BenchPass> { new BenchPass { Zone = 1, Round = 1 }, new BenchPass { Zone = 2, Round = 1 } },60,45); }
    static void Jpeg(string path,int w,int h) {
        var pixels = new byte[w * h * 3];
        for (int i = 0; i < pixels.Length; i += 3) { pixels[i] = (byte)(i % 251); pixels[i + 1] = 80; pixels[i + 2] = 160; }
        var image = BitmapSource.Create(w,h,96,96,PixelFormats.Rgb24,null,pixels,w * 3);
        var encoder = new JpegBitmapEncoder { QualityLevel = 70 };
        encoder.Frames.Add(BitmapFrame.Create(image));
        using (var f = File.Create(path)) encoder.Save(f);
    }
    static bool Junction(string link,string target) {
        try {
            var p = Process.Start(new ProcessStartInfo("cmd.exe","/c mklink /J \"" + link + "\" \"" + target + "\"") { CreateNoWindow = true, UseShellExecute = false, RedirectStandardOutput = true });
            p.StandardOutput.ReadToEnd(); p.WaitForExit(10000);
            return Directory.Exists(link) && (File.GetAttributes(link) & FileAttributes.ReparsePoint) != 0;
        } catch (Exception e) { if (e is System.ComponentModel.Win32Exception || e is IOException || e is InvalidOperationException) return false; throw; }
    }
}
}
