// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using Microsoft.Win32;

namespace Kelvaroq {
internal static class CliInfo {
    internal static int Run(Cli.Request r,string home) {
        Preferences prefs;
        try { prefs = Preferences.LoadForReport(home); } catch (Exception e) { if (!(e is Problem)) throw; prefs = new Preferences(); }
        if (CliGate.RouteOf(r) != CliGate.Route.Info) return Cli.Fail(Cli.Usage,null,"not a read: " + r.Command + (r.Sub != null ? " " + r.Sub : ""));
        switch (r.Command) {
            case "list": return List(r,prefs);
            case "config": return Config(home,prefs);
            case "status": return r.Job != null ? JobStatus(r,home) : r.WaitPrep ? WaitPrep(r,home) : Status(r,home,prefs,true);
            case "schema": return Schema();
            case "changelog": return CliChangelog.Run(r,home,prefs);
            case "profile": return CliProfiles.Profile(r,home);
            case "settings": return r.Sub == "get" ? CliProfiles.Get(r,home,prefs) : r.Sub == "validate" ? CliProfiles.Validate(r,home) : Cli.Settings(r.Scope);
            case "results": return CliResults.Results(r,home);
            case "sessions": return CliResults.Sessions(r,home);
            case "shots": return CliShots.Run(r,home);
        }
        return Cli.Fail(Cli.Usage,null,"not a read: " + r.Command);
    }
    internal static int Change(Cli.Request r,string home) {
        switch (CliGate.RouteOf(r)) {
            case CliGate.Route.Profile: return CliProfiles.Profile(r,home);
            case CliGate.Route.Stop: return Stop(r,home);
        }
        return Cli.Fail(Cli.Usage,null,"not a change without the launcher: " + r.Command + (r.Sub != null ? " " + r.Sub : ""));
    }

    internal static int List(Cli.Request r,Preferences prefs) {
        int n = 0;
        foreach (var g in prefs.library) {
            n++;
            string console = g.console ?? prefs.console ?? "series-x";
            string path = r.Agent ? null : g.path;
            Cli.Say("game",new Dictionary<string,object> { {"number",n}, {"title",g.Title}, {"path",path}, {"console",console}, {"shaders",g.shaders ?? "never"},
                {"prepared",g.prepared}, {"pipelines",g.pipelines}, {"complete_left",g.fullChecked ? (object)g.fullLeft : null} },
                n.ToString(CultureInfo.InvariantCulture) + "  " + g.Title + "  [" + console + ", shaders " + (g.shaders ?? "never") + "]" + (path != null ? "  " + path : ""));
        }
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","list"}, {"games",n} },n == 0 ? "No game in the library." : n + " game(s).");
        return Cli.Ok;
    }

    internal static readonly string[] ConfigKeys = {"event","schema","command","detected","cards","cpu","memory","windows","displays","hags","power_plan","power","laptop","agent","games"};
    internal static Func<Hardware> HardwareProbe;
    internal static int Config(string home,Preferences prefs) {
        string detected = "cache";
        var hw = HardwareProbe != null ? HardwareProbe() : Hardware.Cached(home);
        if (hw == null && Hardware.Enabled && !Product.EnginePids().Any()) { try { hw = Hardware.Detect(); detected = "now"; } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; } }
        if (hw == null) detected = "none";
        var cards = new List<object>();
        var preferred = hw != null ? hw.Preferred : null;
        foreach (var g in hw != null && hw.gpus != null ? hw.gpus : new Gpu[0])
            cards.Add(new Dictionary<string,object> { {"name",g.name}, {"vendor",g.VendorName}, {"vram_mb",g.vram >> 20}, {"budget_mb",g.budget.HasValue ? (object)(g.budget.Value >> 20) : null},
                {"driver",g.driver}, {"driver_date",g.driver_date}, {"rebar",g.Rebar}, {"gpu_upload_heap",g.upload_heap}, {"dxr",g.dxr.HasValue ? (object)(g.dxr.Value / 10.0) : null},
                {"mesh_shaders",g.mesh}, {"sm66",g.sm66}, {"integrated",g.uma}, {"compatible",g.Compatible}, {"preferred",g == preferred} });
        long ram, limit;
        bool known = Kelvaroq.HardwareProbe.CommitLimit(out ram,out limit);
        var memory = new Dictionary<string,object> { {"total_mb",hw != null && hw.ram.HasValue ? (object)(hw.ram.Value >> 20) : known ? (object)(ram >> 20) : null},
            {"available_mb",AvailableMb()}, {"commit_limit_mb",known ? (object)(limit >> 20) : null}, {"pagefile_mb",known && limit > ram ? (object)((limit - ram) >> 20) : null} };
        string cpu = hw != null ? hw.Cpu : null;
        var power = AgentPolicy.PowerNow();
        var displays = new List<object>();
        try {
            foreach (var d in Displays.Read())
                displays.Add(new Dictionary<string,object> { {"width",d.Width}, {"height",d.Height}, {"refresh",d.Refresh}, {"native_width",d.NativeWidth}, {"native_height",d.NativeHeight},
                    {"primary",d.Primary}, {"aspect",d.Aspect} });
        } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is EntryPointNotFoundException || e is DllNotFoundException)) throw; }
        string plan = null;
        try { var scheme = BenchEnvironment.ActiveScheme(); plan = BenchEnvironment.PlanOf(scheme,scheme.HasValue ? BenchEnvironment.FriendlyName(scheme.Value) : null,BenchEnvironment.FriendlyName); }
        catch (Exception e) { if (!(e is EntryPointNotFoundException || e is DllNotFoundException)) throw; }
        bool laptopCard = hw != null && hw.gpus != null && hw.gpus.Any(g => (g.name ?? "").IndexOf("Laptop",StringComparison.OrdinalIgnoreCase) >= 0);
        var games = new List<object>();
        int n = 0;
        foreach (var g in prefs.library) {
            n++;
            var caps = Confined.ReadJson(home,Path.Combine(TitleHome(home,g),"capabilities.json"),AgentStore.MostResults);
            games.Add(new Dictionary<string,object> { {"number",n}, {"title",g.Title}, {"console",g.console ?? prefs.console ?? "series-x"}, {"capabilities",caps == null ? null : Filtered(caps,0)} });
        }
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","config"}, {"detected",detected}, {"cards",cards},
            {"cpu",new Dictionary<string,object> { {"model",cpu}, {"cores",hw != null ? (object)hw.physical : null}, {"threads",hw != null ? (object)hw.logical : null},
                {"x3d",cpu != null ? (object)(cpu.IndexOf("X3D",StringComparison.OrdinalIgnoreCase) >= 0) : null} }},
            {"memory",memory}, {"windows",new Dictionary<string,object> { {"build",hw != null ? hw.Build : null}, {"release",hw != null ? hw.Release : null} }},
            {"displays",displays}, {"hags",Hags()}, {"power_plan",plan},
            {"power",new Dictionary<string,object> { {"battery",power.Battery}, {"on_battery",power.OnBattery}, {"percent",power.Percent} }},
            {"laptop",power.Battery == true || laptopCard}, {"agent",AgentPolicy.Json(AgentPolicy.Of(prefs))}, {"games",games} };
        var text = new List<string>();
        foreach (Dictionary<string,object> c in cards) text.Add("card: " + c["name"] + " (" + c["vendor"] + ", " + c["vram_mb"] + " MB, driver " + (c["driver"] ?? "?") + ", ReBAR " + Word(c["rebar"]) + ")");
        text.Add("processor: " + (cpu ?? "?") + (hw != null ? " (" + hw.physical + " cores, " + hw.logical + " threads)" : ""));
        text.Add("memory: " + (memory["total_mb"] ?? "?") + " MB, " + (memory["available_mb"] ?? "?") + " MB available");
        text.Add("Windows: " + (hw != null ? hw.Build + " " + hw.Release : "?") + ", hardware scheduling " + Word(said["hags"]) + ", power plan " + (plan ?? "?") + (power.OnBattery == true ? ", ON BATTERY" : ""));
        Cli.Say("config",said,String.Join(Environment.NewLine,text));
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","config"}, {"cards",cards.Count}, {"games",games.Count} },null);
        return Cli.Ok;
    }
    static string Word(object b) { return b is bool ? ((bool)b ? "on" : "off") : "unknown"; }
    static object AvailableMb() {
        var now = new Hardware { physical = 1, logical = 1 };
        try { Kelvaroq.HardwareProbe.Fill(now); } catch (Exception e) { if (!(e is EntryPointNotFoundException || e is DllNotFoundException || Diagnostics.Unavailable(e))) throw; }
        return now.available_ram.HasValue ? (object)(now.available_ram.Value >> 20) : null;
    }
    internal static bool? Hags() {
        try {
            var v = Registry.GetValue(@"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Control\GraphicsDrivers","HwSchMode",null);
            if (v is int) return (int)v == 2;
            return null;
        } catch (Exception e) { if (e is System.Security.SecurityException || e is UnauthorizedAccessException || e is IOException) return null; throw; }
    }
    static readonly string[] Private = {"driver_cache_views","dir","path","paths","folder","exe","executable","user","machine","computer","host","luid","serial","adapter_luid","device_id","install"};
    internal static object Filtered(object v,int depth) {
        if (depth > 6) return null;
        var d = v as Dictionary<string,object>;
        if (d != null) {
            var kept = new Dictionary<string,object>();
            foreach (var p in d) if (!Private.Contains(p.Key)) { var x = Filtered(p.Value,depth + 1); if (x != null || p.Value == null) kept[p.Key] = x; }
            return kept;
        }
        var s = v as string;
        if (s != null) return s.Contains(":\\") || s.StartsWith("\\\\",StringComparison.Ordinal) || s.Contains("%USERPROFILE%") || s.Contains("%LOCALAPPDATA%") ? null : AgentStore.Bounded(s);
        var list = v as IEnumerable;
        if (list != null) return list.Cast<object>().Take(64).Select(x => Filtered(x,depth + 1)).ToList();
        return v;
    }
    internal static string TitleHome(string home,GameEntry g) { return Path.Combine(home,"games",Shell.TitleKey(g)); }
    internal static GameEntry Game(Preferences prefs,string said) {
        if (String.IsNullOrWhiteSpace(said)) return null;
        int n;
        if (Int32.TryParse(said.Trim(),NumberStyles.None,CultureInfo.InvariantCulture,out n)) return n >= 1 && n <= prefs.library.Count ? prefs.library[n - 1] : null;
        var titled = prefs.library.Where(g => String.Equals(g.Title,said.Trim(),StringComparison.OrdinalIgnoreCase)).ToList();
        if (titled.Count == 1) return titled[0];
        string full;
        try { full = Path.GetFullPath(said.Trim()); } catch (Exception e) { if (e is ArgumentException || e is NotSupportedException || e is PathTooLongException) return null; throw; }
        return prefs.library.FirstOrDefault(g => g.path != null && Files.Names.Equals(g.path,full));
    }

    internal static readonly string[] StatusKeys = {"event","schema","command","engine_running","engines","window","window_state","job","agent","games"};
    internal static readonly string[] GameStateKeys = {"number","title","console","shaders","prepared","pipelines","complete_left","prep_incomplete","first_screens"};
    internal static Func<List<int>> EnginesProbe;
    internal static Dictionary<string,object> StatusOf(string home,Preferences prefs,string only) {
        var engines = EnginesProbe != null ? EnginesProbe() : Product.EnginePids();
        var holder = AgentStore.Holder(home);
        string window = holder == null ? "closed" : (string)holder["kind"] == "window" ? "open" : "command";
        string state = holder != null ? holder.Get("state") as string : null;
        string building = holder != null && state == "preparing" ? holder.Get("game") as string : null;
        var job = AgentStore.CurrentJob(home);
        var games = new List<object>();
        int n = 0;
        foreach (var g in prefs.library) {
            n++;
            if (only != null && !(only == n.ToString(CultureInfo.InvariantCulture) || String.Equals(only,g.Title,StringComparison.OrdinalIgnoreCase) || (g.path != null && Files.Names.Equals(g.path,only)))) continue;
            string shaders = building != null && building == g.Title ? "building" : g.shaders == "ready" ? (g.PartlyPrepared ? "partial" : "ready") : "needed";
            games.Add(new Dictionary<string,object> { {"number",n}, {"title",g.Title}, {"console",g.console ?? prefs.console ?? "series-x"}, {"shaders",shaders},
                {"prepared",g.prepared}, {"pipelines",g.pipelines}, {"complete_left",g.fullChecked ? (object)g.fullLeft : null},
                {"prep_incomplete",Shell.PrepIncomplete(g) || shaders == "building"}, {"first_screens",FirstScreens(home,prefs)} });
        }
        object jobSaid = null;
        if (job != null && (AgentGate.Owner == null || job.Get("owner") as string == AgentGate.Owner))
            jobSaid = new Dictionary<string,object> { {"job_id",job.Get("job_id")}, {"state",job.Get("state")}, {"game",job.Get("game")}, {"step",job.Get("step")}, {"steps",job.Get("steps")} };
        else if (job != null) jobSaid = new Dictionary<string,object> { {"job_id",null}, {"state","another"}, {"game",null}, {"step",null}, {"steps",null} };
        return new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","status"}, {"engine_running",engines.Count > 0}, {"engines",engines.Count}, {"window",window},
            {"window_state",state}, {"job",jobSaid}, {"agent",AgentPolicy.Json(AgentPolicy.Of(prefs))}, {"games",games} };
    }
    static bool? FirstScreens(string home,Preferences prefs) {
        try { return Benchmark.FirstScreensPassed(Benchmark.Source(prefs.benchSave,Benchmark.BundledSave,Benchmark.SaveFolder(home),prefs.ActiveData),prefs.ActiveData,Benchmark.BundledSave); }
        catch (Exception e) { if (Diagnostics.Unavailable(e)) return null; throw; }
    }
    internal static int Status(Cli.Request r,string home,Preferences prefs,bool result) {
        if (r.Game != null && Game(prefs,r.Game) == null) return Cli.Fail(Cli.NoGame,"not_found","no such game in the library: " + r.Game + " (see \"list\")");
        var s = StatusOf(home,prefs,r.Game);
        var text = new List<string> { "engine: " + ((bool)s["engine_running"] ? "running (" + s["engines"] + ")" : "none"), "launcher window: " + s["window"] + (s["window_state"] != null ? " (" + s["window_state"] + ")" : "") };
        var job = s["job"] as Dictionary<string,object>;
        if (job != null) text.Add("agent job: " + job["job_id"] + " " + job["state"] + (job["step"] != null ? " step " + job["step"] + "/" + job["steps"] : ""));
        foreach (Dictionary<string,object> g in (List<object>)s["games"])
            text.Add(g["number"] + "  " + g["title"] + "  shaders " + g["shaders"] + " (" + g["prepared"] + "/" + g["pipelines"] + ")" + ((bool)g["prep_incomplete"] ? ", preparation incomplete" : "")
                + (g["first_screens"] as bool? == false ? ", welcome screens not passed" : ""));
        Cli.Say("status",s,String.Join(Environment.NewLine,text));
        if (result) Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","status"} },null);
        return Cli.Ok;
    }
    internal static Func<int> WaitStep = () => { System.Threading.Thread.Sleep(2000); return 2000; };
    internal static int WaitPrep(Cli.Request r,string home) {
        var prefs = Preferences.LoadForReport(home);
        var g = Game(prefs,r.Game);
        if (g == null) return Cli.Fail(Cli.NoGame,"not_found","no such game in the library: " + r.Game + " (see \"list\")");
        long waited = 0;
        string last = null;
        while (true) {
            prefs = Preferences.LoadForReport(home);
            g = Game(prefs,r.Game) ?? g;
            var s = StatusOf(home,prefs,r.Game);
            var mine = ((List<object>)s["games"]).Cast<Dictionary<string,object>>().FirstOrDefault();
            string shaders = mine != null ? mine["shaders"] as string : null;
            if (shaders != "building") { Status(r,home,prefs,false); Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","status"}, {"waited_s",waited / 1000}, {"shaders",shaders} },
                "Preparation not under way: shaders " + shaders + " (waited " + waited / 1000 + " s)"); return Cli.Ok; }
            if (shaders != last) { last = shaders; Cli.Say("progress",new Dictionary<string,object> { {"stage","wait_prep"}, {"game",g.Title}, {"waited_s",waited / 1000} },"waiting for the preparation of " + g.Title); }
            if (waited >= r.Timeout * 1000L) return Cli.Fail(Cli.Interrupted,null,"the preparation of " + g.Title + " is still under way after " + r.Timeout + " s (timeout)");
            waited += WaitStep();
        }
    }

    internal static int Stop(Cli.Request r,string home) {
        if (r.Agent) {
            AgentStore.AskStop(home,r.Job);
            Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","stop"}, {"status","requested"}, {"job_id",r.Job} },"Stop asked of " + r.Job + ".");
            return Cli.Ok;
        }
        var job = AgentStore.CurrentJob(home);
        if (job == null) {
            Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","stop"}, {"status","none"}, {"job_id",null} },"No agent job under way.");
            return Cli.Ok;
        }
        string id = job.Get("job_id") as string;
        AgentStore.AskStop(home,id);
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","stop"}, {"status","requested"}, {"job_id",id} },"Stop asked of " + id + ".");
        return Cli.Ok;
    }

    internal static Func<int> JobWaitStep = () => { System.Threading.Thread.Sleep(500); return 500; };
    internal static readonly string[] Terminal = {"done","interrupted","failed","refused"};
    internal static int JobStatus(Cli.Request r,string home) {
        string folder = AgentStore.JobFolder(home,r.Job);
        long waited = 0;
        while (true) {
            var state = Confined.ReadJson(home,Path.Combine(folder,"state.json"),64 * 1024) ?? new Dictionary<string,object>();
            var events = new List<object>();
            int total = 0;
            foreach (string line in Confined.ReadLines(home,Path.Combine(folder,"events.jsonl"),AgentStore.MostText * 4,AgentStore.MostResults * 4)) {
                if (total++ < r.Cursor || events.Count >= 500) continue;
                try { events.Add(Files.Json.Deserialize<Dictionary<string,object>>(line)); }
                catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; events.Add(new Dictionary<string,object> { {"event","text"}, {"text",AgentStore.Bounded(line)} }); }
            }
            bool ended = Terminal.Contains(state.Get("state") as string);
            if (r.Wait <= 0 || events.Count > 0 || ended || waited >= r.Wait * 1000L) {
                var said = new Dictionary<string,object> { {"job_id",r.Job}, {"state",state.Get("state") ?? "unknown"}, {"code",state.Get("code")}, {"reason",state.Get("reason")},
                    {"step",state.Get("step")}, {"steps",state.Get("steps")}, {"events",events}, {"cursor",Math.Min(total,r.Cursor + events.Count)} };
                Cli.Say("job",said,r.Job + " " + said["state"] + " (" + events.Count + " new event(s))");
                Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","status"}, {"job_id",r.Job} },null);
                return Cli.Ok;
            }
            waited += JobWaitStep();
        }
    }

    internal static Dictionary<string,object> SchemaDoc() {
        var events = new Dictionary<string,object> {
            {"setting",Cli.SettingKeys.ToList()}, {"config",ConfigKeys.ToList()}, {"status",StatusKeys.ToList()}, {"status.games",GameStateKeys.ToList()},
            {"bench.result",CliBench.BenchKeys.ToList()}, {"bench.step",CliBench.StepKeys.ToList()}, {"bench.sweep",CliBench.SweepKeys.ToList()},
            {"bench.zone",CliBench.ZoneKeys.ToList()}, {"bench.value",CliBench.ValueKeys.ToList()}, {"bench.reference",CliBench.ReferenceKeys.ToList()},
            {"matrix.plan",CliMatrix.PlanKeys.ToList()}, {"matrix.game",CliMatrix.GameKeys.ToList()}, {"matrix.result",CliMatrix.ResultKeys.ToList()},
            {"results.run",CliResults.RunKeys.ToList()}, {"results.zone",CliResults.ZoneKeys.ToList()}, {"results.frames",CliResults.FramesKeys.ToList()}, {"results.compare",CliResults.CompareKeys.ToList()},
            {"sessions.session",CliResults.SessionKeys.ToList()}, {"shots.shot",CliShots.ShotKeys.ToList()}, {"shots.view",CliShots.ViewKeys.ToList()}, {"shots.pair",CliShots.PairKeys.ToList()},
            {"profile",CliProfiles.ProfileKeys.ToList()}, {"settings.get",CliProfiles.GetKeys.ToList()}, {"settings.validate",CliProfiles.ValidateKeys.ToList()},
            {"error",new List<string>{"event","message","reason_id"}}, {"job",new List<string>{"event","job_id","origin"}} };
        if (CliChangelog.Enabled) {
            events["changelog"] = CliChangelog.Keys.ToList();
            events["changelog.groups"] = Changelog.Groups.ToList();
            events["changelog.result"] = CliChangelog.ResultKeys.ToList();
        }
        var codes = new Dictionary<string,object> { {"0","done"}, {"1","failed"}, {"2","wrong arguments"}, {"3","game not found"}, {"4","busy"}, {"5","interrupted"},
            {"6","refused"}, {"7","consent missing or refused"}, {"8","quota reached"} };
        var settings = new Dictionary<string,object>();
        foreach (var s in GameMenu.Settings)
            settings[s.Key] = new Dictionary<string,object> { {"choices",s.Choices.ToList()}, {"scope",CliMatrix.ScopeOf(s)}, {"applies",s.When}, {"variable",s.Env},
                {"no_reader",s.NoReader}, {"requires",CliMatrix.RulesOf(s.Key)} };
        return new Dictionary<string,object> { {"format","kelvaroq-cli-schema"}, {"version",1}, {"schema",Cli.Schema},
            {"commands",Cli.Commands.Where(c => c != "help").ToList()}, {"exit_codes",codes}, {"reasons",Cli.Reasons.ToList()}, {"events",events},
            {"settings",settings}, {"constraints",CliMatrix.RulesJson()},
            {"bounds",new Dictionary<string,object> { {"max_games",AgentPolicy.MostGames}, {"max_minutes",AgentPolicy.MostMinutes},
                {"consent_seconds",AgentPolicy.ConsentSeconds}, {"seconds_per_game",AgentPolicy.SecondsPerGame}, {"results_bytes",AgentStore.MostResults}, {"image_bytes",AgentStore.MostImage}} } };
    }
    internal static int Schema() {
        var doc = SchemaDoc();
        Cli.Say("schema",doc,"kelvaroq-cli schema " + Cli.Schema + ": " + ((List<string>)doc["commands"]).Count + " commands, exit codes 0 to 8, "
            + Cli.Reasons.Length + " reasons (--json for the whole document)");
        return Cli.Ok;
    }
}
}
