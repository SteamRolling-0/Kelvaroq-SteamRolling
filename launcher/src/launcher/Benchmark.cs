// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;

namespace Kelvaroq {
internal sealed class BenchZone {
    internal string Start, End, Part, Motion = "actor", PathCsv;
    internal int Seconds;
    internal Dictionary<string,string> Settings;
}
internal sealed class BenchRoute {
    internal string Name, Track, Commit, Sha256;
    internal BenchZone[] Zones;
    internal bool Builtin;
    internal bool Variant;
    internal int? NudgeSeconds;
    internal bool Camera { get { return Zones != null && Zones.Length > 0 && Zones.All(z => z.Motion == "camera"); } }
}
internal sealed class BenchPass {
    internal int Zone, Round;
    internal bool Warmup;
}

internal static class Benchmark {
    internal const string BuiltinRoute = "virage-reference-1";
    internal const string DefaultRoute = "virage-reference";
    internal const string RouteVariable = "KELVAROQ_BENCH_ROUTE";
    internal const string TracksFile = "tracks.json", TracksFormat = "kelvaroq-virage-tracks";
    internal const int MostZones = 16, MostPasses = 64;
    internal static readonly BenchRoute Builtin = new BenchRoute { Name = BuiltinRoute, Track = "virage-reference", Builtin = true, NudgeSeconds = 25, Zones = new[] {
        new BenchZone { Part = "island-road", Start = "-6322.322 -6898.066 17.42", End = "-6031.066 -6969.968 17.01", Seconds = 60 },
        new BenchZone { Part = "downtown", Start = "-765.245 -810.482 15.82", End = "-710.06 -515.601 15.82", Seconds = 60 },
        new BenchZone { Part = "coast", Start = "2183.743 1087.094 14.36", End = "2108.629 796.65 14.36", Seconds = 60 },
        new BenchZone { Part = "port-road", Start = "-6638.154 4243.032 35.35", End = "-6567.779 4000.799 22.43", Seconds = 51 },
        new BenchZone { Part = "hillside", Start = "-3886.399 2448.029 31.18", End = "-4052.852 2198.443 22.29", Seconds = 60 },
    } };
    internal static bool RoutePicker { get { return Product.Enabled("KELVAROQ_BENCH_ROUTES"); } }
    internal const string WeatherRouteName = "varied-weather-1";
    static readonly long[] WeatherOfZone = { 0xD61BDE01L, 0x7C1C4A13L, 0xBB898D2DL, 0xD61BDE01L, 0x7C1C4A13L };
    internal static readonly BenchRoute Weather = MakeWeather();
    static BenchRoute MakeWeather() {
        var zones = new BenchZone[Builtin.Zones.Length];
        for (int i = 0; i < zones.Length; i++) {
            var b = Builtin.Zones[i];
            var z = new BenchZone { Part = b.Part, Start = b.Start, End = b.End, Seconds = b.Seconds, Motion = b.Motion };
            z.Settings = ActorSettings(z);
            string w = WeatherOfZone[i % WeatherOfZone.Length].ToString(CultureInfo.InvariantCulture);
            z.Settings["FLIGHT_WEATHER"] = w; z.Settings["FLIGHT_WEATHER_AFTER_HALF"] = w;
            zones[i] = z;
        }
        return new BenchRoute { Name = WeatherRouteName, Track = "varied-weather", Variant = true, NudgeSeconds = 25, Zones = zones };
    }
    internal static List<BenchRoute> Offered() {
        var all = new List<BenchRoute>();
        var first = Current;
        all.Add(first);
        if (!RoutePicker) return all;
        foreach (var r in Routes().Concat(new[] { Weather })) if (r.Name != first.Name && all.All(o => o.Name != r.Name)) all.Add(r);
        return all;
    }
    internal static bool Ranked(string run) { return !RouteOf(run).Variant; }
    internal static readonly string[] PassSettings = { "SCENARIO_SECONDS", "FLIGHT_START", "FLIGHT_END", "FLIGHT_VIA", "FLIGHT_TRACE", "FLIGHT_STATIONARY",
        "FLIGHT_FROM_SPAWN", "FLIGHT_INPUT", "FLIGHT_INPUT_REPOSITION", "FLIGHT_SMOOTH", "FLIGHT_ACTOR", "FLIGHT_CAMERA", "FLIGHT_HOUR", "FLIGHT_HOUR_AFTER_HALF",
        "FLIGHT_WEATHER", "FLIGHT_WEATHER_AFTER_HALF", "FLIGHT_STEP_MS", "FLIGHT_PEDESTRIAN_DENSITY", "FLIGHT_VEHICLE_DENSITY", "FLIGHT_HOUR_CHANGES" };
    internal const string PathColumns = "seconds,x,y,z,pitch_deg,yaw_deg";
    internal static BenchRoute RouteForTests;
    internal static string TracksForTests;
    static readonly object routesLock = new object();
    static string routesKey;
    static List<BenchRoute> routesRead = new List<BenchRoute>();
    internal static List<BenchRoute> Routes() { return Routes(TracksForTests ?? Path.Combine(Folder,TracksFile)); }
    internal static List<BenchRoute> Routes(string file) {
        var all = new List<BenchRoute> { Builtin };
        string key = null;
        try { var f = new FileInfo(file); if (f.Exists) key = file + "|" + f.Length + "|" + f.LastWriteTimeUtc.Ticks; }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is NotSupportedException)) throw; }
        if (key == null) return all;
        lock (routesLock) {
            if (key != routesKey) {
                List<BenchRoute> read;
                try { read = ReadTracks(File.ReadAllText(file,Encoding.UTF8)); }
                catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; read = new List<BenchRoute>(); }
                routesRead = read; routesKey = key;
            }
            all.AddRange(routesRead);
        }
        return all;
    }
    internal static List<BenchRoute> ReadTracks(string text) {
        var routes = new List<BenchRoute>();
        Dictionary<string,object> doc;
        try { doc = Files.Json.Deserialize<Dictionary<string,object>>(text); }
        catch (Exception e) { if (e is ArgumentException || e is InvalidOperationException) return routes; throw; }
        if (doc == null || doc.Get("format") as string != TracksFormat || !(doc.Get("version") is int) || (int)doc["version"] != 1) return routes;
        string commit = doc.Get("virage_commit") as string;
        if (commit != null && !System.Text.RegularExpressions.Regex.IsMatch(commit,"^[0-9a-f]{7,40}$")) return routes;
        var list = doc.Get("routes") as System.Collections.ArrayList;
        if (list == null) return routes;
        foreach (var item in list) {
            var r = TrackRoute(item as Dictionary<string,object>,commit);
            if (r != null && r.Name != BuiltinRoute && routes.All(o => o.Name != r.Name)) routes.Add(r);
        }
        return routes;
    }
    static BenchRoute TrackRoute(Dictionary<string,object> d,string commit) {
        string name = d.Get("name") as string, sha = d.Get("track_sha256") as string;
        var zones = d.Get("zones") as System.Collections.ArrayList;
        if (name == null || !System.Text.RegularExpressions.Regex.IsMatch(name,"^[a-z0-9][a-z0-9-]{0,47}$") || zones == null || zones.Count < 1 || zones.Count > MostZones) return null;
        var route = new BenchRoute { Name = name, Track = name, Commit = commit, Sha256 = sha != null && System.Text.RegularExpressions.Regex.IsMatch(sha,"^[0-9a-f]{64}$") ? sha : null,
            NudgeSeconds = d.Get("camera_nudge_s") is int ? (int?)(int)d["camera_nudge_s"] : null };
        var read = new List<BenchZone>();
        foreach (var item in zones) {
            var z = item as Dictionary<string,object>;
            var settings = z.Get("settings") as Dictionary<string,object>;
            string motion = z.Get("motion") as string, part = z.Get("part") as string, path = z.Get("path") as string;
            if (settings == null || !(z.Get("seconds") is int) || part == null || !System.Text.RegularExpressions.Regex.IsMatch(part,"^[a-z0-9][a-z0-9-]{0,63}$")
                || !new[]{"actor","camera","smooth","position"}.Contains(motion)) return null;
            int seconds = (int)z["seconds"];
            var values = new Dictionary<string,string>();
            foreach (var pair in settings) {
                var value = pair.Value as string;
                if (!PassSettings.Contains(pair.Key) || value == null || value.Length == 0 || value.Length >= 4096 || value.Any(c => c < ' ')) return null;
                values[pair.Key] = value;
            }
            string said, start, end;
            if (seconds < 8 || seconds > 3600 || !values.TryGetValue("SCENARIO_SECONDS",out said) || said != seconds.ToString(CultureInfo.InvariantCulture)
                || !values.TryGetValue("FLIGHT_START",out start) || Point(start) == null || !values.TryGetValue("FLIGHT_END",out end) || Point(end) == null) return null;
            if (path != null && (motion != "camera" || !path.StartsWith(PathColumns + "\n",StringComparison.Ordinal) || !path.EndsWith("\n",StringComparison.Ordinal)
                || path.Any(c => c != '\n' && (c < ' ' || c > '~')))) return null;
            read.Add(new BenchZone { Part = part, Motion = motion, Seconds = seconds, Start = start, End = end, Settings = values, PathCsv = path });
        }
        route.Zones = read.ToArray();
        return route;
    }
    internal static BenchRoute Route(string name) {
        if (String.IsNullOrEmpty(name)) return null;
        if (name == BuiltinRoute) return Builtin;
        if (name == WeatherRouteName && RoutePicker) return Weather;
        return Routes().FirstOrDefault(r => r.Name == name);
    }
    internal static BenchRoute Current {
        get { return RouteForTests ?? Route((Environment.GetEnvironmentVariable(RouteVariable) ?? "").Trim()) ?? Route(DefaultRoute) ?? Builtin; }
    }
    internal static string Label(BenchRoute route,string scenario) {
        route = route ?? Builtin;
        string commit = route.Commit ?? VirageCommit;
        return "virage-" + (route.Camera ? "cam-" : "") + commit.Substring(0,7) + (scenario != null && scenario.Length >= 8 ? "-" + scenario.Substring(0,8) : "");
    }
    internal static int SelectedZone(Dictionary<string,object> settings) {
        object value = settings.Get("selected_zone");
        return value is int && (int)value >= 1 && (int)value <= MostZones ? (int)value : 0;
    }
    internal static int ZoneCount(BenchRoute route) { return (route ?? Builtin).Zones.Length; }
    const int Sunny = 0x614A1F91;
    internal const int NudgeSeconds = 25;
    internal const int ExitGraceSeconds = 12;
    internal const double LoadSeconds = 84, PassSeconds = 20.6, ExitSeconds = ExitGraceSeconds;
    const string TitleExe = "419239bf355abb2d4224413c09987a47f51939db90cc55079818a8fc92352922";

    internal static string Folder { get { return Path.Combine(Product.Base,"native","benchmark","virage"); } }
    internal static bool Available { get { return File.Exists(Path.Combine(Folder,"shvi","shvi_core.dll")); } }
    internal static string BundledSave { get { return Path.Combine(Folder,"save"); } }
    internal static bool Supports(GameEntry g) {
        if (g == null || g.path == null) return false;
        using (var sha = SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(Encoding.UTF8.GetBytes(Path.GetFileName(g.path).ToLowerInvariant()))).Replace("-","").ToLowerInvariant() == TitleExe;
    }
    internal static string Runs(string home) { return Path.Combine(home,"benchmarks"); }
    internal static string SaveFolder(string home) { return Path.Combine(home,"benchmark-data"); }

    internal static bool HasGameSave(string data) {
        try {
            if (!Directory.Exists(data)) return false;
            foreach (var title in Directory.GetDirectories(data)) {
                string saves = Path.Combine(title,"saves");
                if (Directory.Exists(saves) && Directory.EnumerateFileSystemEntries(saves,"SARC*",SearchOption.AllDirectories).Any()) return true;
            }
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        return false;
    }
    internal const string OfficialMark = "official.json";
    internal static bool Official(string bundled) {
        try { return bundled != null && File.Exists(Path.Combine(bundled,OfficialMark)); }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; return false; }
    }
    internal static bool FirstScreensPassed(string source,string own,string bundled) {
        return FirstScreensPassed(source,own);
    }
    internal static bool FirstScreensPassed(string source,string own) {
        try {
            if (!Directory.Exists(source)) return true;
            bool any = false;
            foreach (var title in Directory.GetDirectories(source).Where(d => Directory.Exists(Path.Combine(d,"saves")))) {
                any = true;
                string id = Path.GetFileName(title);
                if (Settled(title)) return true;
                if (own != null && Settled(Path.Combine(own,id))) return true;
            }
            return !any;
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; return true; }
    }
    internal static bool Settled(string title) {
        if (Directory.Exists(Path.Combine(title,"storage","settings"))) return true;
        string saves = Path.Combine(title,"saves");
        return Directory.Exists(saves) && Directory.EnumerateDirectories(saves,"SettingsProfileSettings~*",SearchOption.AllDirectories).Any();
    }
    internal static string Waiting(List<Event> events) {
        string waiting = null;
        foreach (var e in events) waiting = e.Kind == "wait" ? (String.IsNullOrEmpty(e.Name) ? "other" : e.Name) : null;
        return waiting;
    }
    internal static string WaitWords(string name) { return "benchWait_" + (name == "first_screens" || name == "dialog" || name == "camera_align" ? name : "other"); }
    internal static string Source(string choice,string bundled,string imported,string own) {
        if (choice == "own" && HasGameSave(own)) return own;
        if (choice == "imported" && HasGameSave(imported)) return imported;
        if (HasGameSave(bundled)) return bundled;
        return HasGameSave(imported) ? imported : own;
    }
    internal static string ImportSave(string picked,string dest,string titleHint) {
        if (String.IsNullOrEmpty(picked) || !Directory.Exists(picked)) return "benchImportNone";
        string title = null;
        if (Directory.Exists(Path.Combine(picked,"saves"))) title = picked;
        else if (String.Equals(Path.GetFileName(picked.TrimEnd('\\','/')),"saves",StringComparison.OrdinalIgnoreCase)) title = Path.GetDirectoryName(picked.TrimEnd('\\','/'));
        else title = Directory.GetDirectories(picked).FirstOrDefault(d => Directory.Exists(Path.Combine(d,"saves")));
        if (title == null) return "benchImportNone";
        string saves = Path.Combine(title,"saves");
        if (!Directory.EnumerateFileSystemEntries(saves,"SARC*",SearchOption.AllDirectories).Any()) return "benchImportEmpty";
        string id = Path.GetFileName(title.TrimEnd('\\','/'));
        bool hex = id.Length == 8 && id.All(c => Uri.IsHexDigit(c));
        if (!hex) id = titleHint;
        if (String.IsNullOrEmpty(id)) return "benchImportNoTitle";
        string temp = dest + ".new";
        if (Directory.Exists(temp)) Directory.Delete(temp,true);
        CopyTree(saves,Path.Combine(temp,id,"saves"));
        string settings = Path.Combine(title,"storage","settings");
        if (Directory.Exists(settings)) CopyTree(settings,Path.Combine(temp,id,"storage","settings"));
        if (Directory.Exists(dest)) Directory.Delete(dest,true);
        Directory.Move(temp,dest);
        return null;
    }
    internal static string TitleIn(string data) {
        try { return Directory.Exists(data) ? Directory.GetDirectories(data).Where(d => Directory.Exists(Path.Combine(d,"saves"))).Select(Path.GetFileName).FirstOrDefault() : null; }
        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; return null; }
    }
    internal static void CopyTree(string from,string to) {
        Directory.CreateDirectory(to);
        foreach (var file in Directory.GetFiles(from)) File.Copy(file,Path.Combine(to,Path.GetFileName(file)),true);
        foreach (var dir in Directory.GetDirectories(from)) CopyTree(dir,Path.Combine(to,Path.GetFileName(dir)));
    }

    internal const string PlanFile = "bench-plan.json", SettingsFile = "bench-settings.json", EndFile = "bench-end.json", ProbeFile = "probe.csv";
    internal static List<BenchPass> Plan(bool warm,int runs = 1,BenchRoute route = null) {
        int zones = ZoneCount(route ?? Current);
        var plan = new List<BenchPass>();
        if (warm) for (int z = 1; z <= zones; z++) plan.Add(new BenchPass { Zone = z, Warmup = true });
        for (int r = 1; r <= Math.Max(1,Math.Min(MostRunsOf(zones,warm),runs)); r++)
            for (int z = 1; z <= zones; z++) plan.Add(new BenchPass { Zone = z, Round = r });
        return plan;
    }
    internal static bool ZonePicker {
        get { return Product.Enabled("KELVAROQ_BENCH_ZONE_PICKER"); }
    }
    internal static List<BenchPass> WindowPlan(bool warm,int runs,BenchRoute route,int zone) {
        if (!ZonePicker || zone == 0) return Plan(warm,runs,route);
        if (zone < 1 || zone > route.Zones.Length) throw new ArgumentOutOfRangeException("zone");
        return CliBench.Plan(new[] { zone },warm,route.Zones.Length,runs);
    }
    internal static int MostRunsOf(int zones,bool warm) { return Math.Max(1,Math.Min(MostRuns,(MostPasses - (warm ? zones : 0)) / Math.Max(1,zones))); }
    internal const int MostRuns = 10;
    internal static readonly int[] RunChoices = { 1, 2, 3, 4, 5, 10 };
    internal static int Rounds(List<BenchPass> plan) { return Math.Max(1,plan.Where(p => !p.Warmup).Select(p => p.Round).DefaultIfEmpty(1).Max()); }
    internal static int RoundOf(List<BenchPass> plan,int pass) { var p = PassOf(plan,pass); return p == null || p.Warmup ? 0 : Math.Max(1,p.Round); }
    internal static void SavePlan(string run,List<BenchPass> plan,int config = 0,int configs = 0,BenchRoute route = null) {
        route = route ?? Current;
        var doc = new Dictionary<string,object> { {"format","kelvaroq-virage-plan"}, {"version",1}, {"rounds",Rounds(plan)} };
        if (configs >= BenchConfigs.Least && config >= 1 && config <= configs) { doc["config"] = config; doc["configs"] = configs; }
        doc["passes"] = plan.Select(p => (object)new Dictionary<string,object> { {"zone",p.Zone}, {"warmup",p.Warmup}, {"round",p.Warmup ? 0 : Math.Max(1,p.Round)} }).ToList();
        var said = new Dictionary<string,object> { {"name",route.Name} };
        if (!route.Builtin) {
            said["track"] = route.Track; said["virage_commit"] = route.Commit; said["track_sha256"] = route.Sha256;
            said["parts"] = route.Zones.Select(z => (object)new Dictionary<string,object> { {"part",z.Part}, {"seconds",z.Seconds}, {"start",z.Start}, {"motion",z.Motion} }).ToList();
        }
        doc["route"] = said;
        Files.WriteAtomic(Path.Combine(run,PlanFile),Files.Json.Serialize(doc));
    }
    internal static BenchRoute RouteOf(string run) { return RouteOf(run,ReadJson); }
    internal static BenchRoute RouteOf(string run,Func<string,Dictionary<string,object>> json) {
        int round; string session = SessionOf(run,out round);
        var doc = json(Path.Combine(session ?? run,PlanFile));
        var said = doc.Get("route") as Dictionary<string,object>;
        string name = said.Get("name") as string;
        if (said == null || name == null || name == BuiltinRoute) return Builtin;
        if (name == WeatherRouteName) return Weather;
        var parts = said.Get("parts") as System.Collections.ArrayList;
        if (parts == null || parts.Count < 1 || parts.Count > MostZones) return Builtin;
        var zones = new List<BenchZone>();
        foreach (var item in parts) {
            var p = item as Dictionary<string,object>;
            string start = p.Get("start") as string;
            if (!(p.Get("seconds") is int) || start == null || Point(start) == null) return Builtin;
            zones.Add(new BenchZone { Part = p.Get("part") as string, Seconds = (int)p["seconds"], Start = start, Motion = p.Get("motion") as string ?? "actor" });
        }
        string commit = said.Get("virage_commit") as string;
        return new BenchRoute { Name = name, Track = said.Get("track") as string ?? name, Sha256 = said.Get("track_sha256") as string, Zones = zones.ToArray(),
            Commit = commit != null && System.Text.RegularExpressions.Regex.IsMatch(commit,"^[0-9a-f]{7,40}$") ? commit : null };
    }
    internal static List<BenchPass> ReadPlan(string run) { return ReadPlan(run,ReadJson); }
    internal static List<BenchPass> ReadPlan(string run,Func<string,Dictionary<string,object>> json) {
        var doc = json(Path.Combine(run,PlanFile));
        var route = RouteOf(run,json);
        var passes = doc != null && doc.ContainsKey("passes") ? doc["passes"] as System.Collections.ArrayList : null;
        var plan = new List<BenchPass>();
        if (passes != null)
            foreach (var item in passes) {
                var p = item as Dictionary<string,object>;
                int zone = p != null && p.ContainsKey("zone") ? Convert.ToInt32(p["zone"],CultureInfo.InvariantCulture) : 0;
                if (zone < 1 || zone > route.Zones.Length) { plan.Clear(); break; }
                bool warmup = p.ContainsKey("warmup") && p["warmup"] is bool && (bool)p["warmup"];
                int round = warmup ? 0 : p.ContainsKey("round") && p["round"] is int ? (int)p["round"] : 1;
                if (round < (warmup ? 0 : 1) || round > MostRuns) { plan.Clear(); break; }
                plan.Add(new BenchPass { Zone = zone, Warmup = warmup, Round = round });
            }
        return plan.Count > 0 && plan.Count <= MostPasses ? plan : Plan(false,1,route);
    }
    internal static void RecordConsole(string run,string console) {
        string path = Path.Combine(run,SettingsFile);
        var doc = ReadJson(path);
        if (doc == null) return;
        string said = console == "series-s" ? "series-s" : "series-x";
        if (doc.Get("console") as string == said) return;
        doc["console"] = said;
        Files.WriteAtomic(path,Files.Json.Serialize(doc));
    }
    internal static string RecordedConsole(string folder) {
        var doc = folder == null ? null : ReadJson(Path.Combine(folder,SettingsFile));
        var said = doc.Get("console") as string;
        return said == "series-s" || said == "series-x" ? said : null;
    }
    internal static string RecordedStandard(string folder) {
        var doc = folder == null ? null : ReadJson(Path.Combine(folder,SettingsFile));
        var said = doc.Get("standard") as string;
        return BenchStandard.Valid(said) ? said : null;
    }
    internal static Dictionary<string,object> ReadJson(string path) {
        try { return File.Exists(path) ? Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path,Encoding.UTF8)) : null; }
        catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException || e is ArgumentException || e is InvalidOperationException) return null; throw; }
    }
    internal sealed class Timing {
        internal double Load = LoadSeconds, Pass = PassSeconds, Exit = ExitSeconds;
        internal int Runs;
    }
    internal static double Estimate(List<BenchPass> plan,Timing t,BenchRoute route = null) {
        route = route ?? Current;
        return t.Load + plan.Sum(p => t.Pass + Seconds(route,p.Zone)) + t.Exit;
    }
    internal static int Seconds(BenchRoute route,int zone) {
        var zones = (route ?? Builtin).Zones;
        return zone >= 1 && zone <= zones.Length ? zones[zone - 1].Seconds : 60;
    }
    internal const string TimeFile = "bench-time.json";
    internal static void SaveTime(string run,long startNs,Timing t,long endNs = 0) {
        var doc = new Dictionary<string,object> { {"format","kelvaroq-virage-time"}, {"version",1}, {"start_qpc_ns",startNs}, {"load_seconds",t.Load},
            {"pass_seconds",t.Pass}, {"exit_seconds",t.Exit}, {"end_qpc_ns",endNs > 0 ? (object)endNs : null} };
        Files.WriteAtomic(Path.Combine(run,TimeFile),Files.Json.Serialize(doc));
    }
    internal static Timing ReadTime(string run,out long startNs,out long endNs) {
        startNs = endNs = 0;
        var doc = ReadJson(Path.Combine(run,TimeFile));
        if (doc == null) return null;
        Func<string,double> real = key => doc.ContainsKey(key) && doc[key] != null ? Convert.ToDouble(doc[key],CultureInfo.InvariantCulture) : 0;
        startNs = (long)real("start_qpc_ns"); endNs = (long)real("end_qpc_ns");
        var t = new Timing();
        if (real("load_seconds") > 0) t.Load = real("load_seconds");
        if (real("pass_seconds") > 0) t.Pass = real("pass_seconds");
        if (real("exit_seconds") > 0) t.Exit = real("exit_seconds");
        return t;
    }

    internal const int CameraHintSeconds = 60;
    internal const string NoticeFile = "bench-notice.json";
    internal static bool HookGateOpen(string run) {
        try {
            string log = Path.Combine(run,"shvi","shvi.log");
            if (!File.Exists(log)) return false;
            using (var s = new FileStream(log,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
            using (var r = new StreamReader(s,Encoding.UTF8)) return r.ReadToEnd().Contains("game-ready gate open");
        } catch (IOException) { return false; } catch (UnauthorizedAccessException) { return false; }
    }
    internal static bool CameraHint(bool anchored,DateTime? gateOpen,DateTime now) {
        return !anchored && gateOpen.HasValue && (now - gateOpen.Value).TotalSeconds >= CameraHintSeconds;
    }
    internal const int FirstScreensSeconds = 150;
    internal static bool FirstScreensHint(bool world,DateTime started,DateTime now) {
        return !world && started != default(DateTime) && (now - started).TotalSeconds >= FirstScreensSeconds;
    }
    internal static void SaveNotice(string run,string notice) {
        Files.WriteAtomic(Path.Combine(run,NoticeFile),Files.Json.Serialize(new Dictionary<string,object> { {"notice",notice}, {"since_qpc_ns",NowNs()} }));
    }

    internal static long NowNs() { return (long)((decimal)Stopwatch.GetTimestamp() * 1000000000m / Stopwatch.Frequency); }
    internal static double? SecondsLeft(List<Event> events,long now,List<BenchPass> plan,Timing t,long startNs,BenchRoute route = null) {
        route = route ?? Current;
        int pass = 0; string phase = null; long since = 0;
        foreach (var e in events) {
            if (e.Kind == "pass") { int n; if (Int32.TryParse(e.Name,out n)) { pass = n; phase = "pass"; since = e.Ns; } }
            else if (e.Kind == "phase" && e.Name == "flight") { phase = "flight"; since = e.Ns; }
            else if (e.Kind == "finish" && e.Name == "flyover") { phase = "done"; since = e.Ns; }
            else if (e.Kind == "finish" && e.Name == "session") return 0;
            else if (e.Kind == "error") return null;
        }
        if (pass > plan.Count) return null;
        double left = 0;
        if (pass < 1) {
            if (startNs <= 0) return null;
            left = Math.Max(0,t.Load - Math.Max(0,(now - startNs) / 1e9));
        } else {
            double elapsed = Math.Max(0,(now - since) / 1e9);
            int seconds = Seconds(route,plan[pass - 1].Zone);
            if (phase == "pass") left = Math.Max(0,t.Pass - elapsed) + seconds;
            else if (phase == "flight") left = Math.Max(0,seconds - elapsed);
        }
        for (int i = Math.Max(pass,0); i < plan.Count; i++) left += t.Pass + Seconds(route,plan[i].Zone);
        return left;
    }
    internal static BenchPass PassOf(List<BenchPass> plan,int pass) { return pass >= 1 && pass <= plan.Count ? plan[pass - 1] : null; }

    internal static Dictionary<string,string> PassEnvironment() { return PassEnvironment(Plan(false)); }
    internal static Dictionary<string,string> PassEnvironment(List<BenchPass> plan,BenchRoute route = null,string run = null) {
        route = route ?? Current;
        var env = new Dictionary<string,string>();
        for (int i = 0; i < plan.Count; i++) {
            var z = route.Zones[plan[i].Zone - 1];
            string p = "BENCHMARK_P" + (i + 1) + "_";
            foreach (var pair in z.Settings ?? ActorSettings(z)) env[p + pair.Key] = pair.Value;
            if (z.PathCsv != null && run != null) env[p + "FLIGHT_PATH"] = PathFile(run,i + 1);
        }
        env["BENCHMARK_PASS_COUNT"] = plan.Count.ToString(CultureInfo.InvariantCulture);
        env["BENCHMARK_SCENARIO_STARTUP_TIMEOUT"] = "300";
        env["BENCHMARK_POST_PHYSICS_TICK"] = "1";
        return env;
    }
    internal static Dictionary<string,string> ActorSettings(BenchZone z) {
        return new Dictionary<string,string> { {"SCENARIO_SECONDS",z.Seconds.ToString(CultureInfo.InvariantCulture)}, {"FLIGHT_START",z.Start}, {"FLIGHT_END",z.End},
            {"FLIGHT_TRACE","0"}, {"FLIGHT_STATIONARY","0"}, {"FLIGHT_FROM_SPAWN","0"}, {"FLIGHT_INPUT","0"}, {"FLIGHT_INPUT_REPOSITION","0"},
            {"FLIGHT_SMOOTH","1"}, {"FLIGHT_ACTOR","1"}, {"FLIGHT_HOUR","12"}, {"FLIGHT_HOUR_AFTER_HALF","22"},
            {"FLIGHT_WEATHER",Sunny.ToString(CultureInfo.InvariantCulture)}, {"FLIGHT_WEATHER_AFTER_HALF","0"}, {"FLIGHT_STEP_MS","50"} };
    }
    internal static string PathFile(string run,int pass) { return Path.Combine(run,"p" + pass.ToString(CultureInfo.InvariantCulture) + "-path.csv"); }
    internal static int WritePaths(string run,List<BenchPass> plan,BenchRoute route) {
        int written = 0;
        for (int i = 0; i < plan.Count; i++) {
            var z = route.Zones[plan[i].Zone - 1];
            if (z.PathCsv == null) continue;
            Files.WriteAtomic(PathFile(run,i + 1),z.PathCsv);
            written++;
        }
        return written;
    }
    internal static double[] Point(string text) {
        var parts = (text ?? "").Split(new[]{' '},StringSplitOptions.RemoveEmptyEntries);
        var p = new double[3];
        for (int i = 0; i < 3; i++) if (i >= parts.Length || !Double.TryParse(parts[i],NumberStyles.Float,CultureInfo.InvariantCulture,out p[i])) return null;
        return p;
    }
    internal static int ZoneAt(double[] position,BenchRoute route = null) {
        if (position == null || position.Length < 2) return 0;
        var zones = (route ?? Current).Zones;
        for (int i = 0; i < zones.Length; i++) {
            var s = Point(zones[i].Start);
            if (s != null && Math.Sqrt((s[0] - position[0]) * (s[0] - position[0]) + (s[1] - position[1]) * (s[1] - position[1])) <= 25) return i + 1;
        }
        return 0;
    }

    internal static int[] HookOnly(System.Collections.Specialized.StringDictionary env,string hook) {
        string hooks = env["KELVAROQ_LOAD_DLLS"], mods = env[Mods.Variable];
        Func<string,int> count = list => String.IsNullOrEmpty(list) ? 0 : list.Split(';').Count(s => s.Trim().Length > 0);
        env.Remove(Mods.Variable);
        env["KELVAROQ_LOAD_DLLS"] = hook;
        return new[]{ count(hooks), count(mods) };
    }
    internal const int HookReadySeconds = 180;
    internal const int HookWorldSeconds = 120, HookLateSeconds = 600;
    internal sealed class HookState {
        internal bool Ready, Ticking;
        internal string Cause, Line;
        internal bool Failed { get { return Cause != null; } }
    }
    internal static string HookLog(string run) { return Path.Combine(run,"shvi","shvi.log"); }
    internal static HookState Hook(string run) {
        var state = new HookState();
        string text;
        try {
            string path = HookLog(run);
            if (!File.Exists(path)) return state;
            using (var s = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
            using (var r = new StreamReader(s,Encoding.UTF8)) text = r.ReadToEnd();
        } catch (IOException) { return state; } catch (UnauthorizedAccessException) { return state; }
        foreach (string raw in text.Split((char)10)) {
            string line = raw.TrimEnd((char)13);
            int at = line.StartsWith("[",StringComparison.Ordinal) ? line.IndexOf("] ",StringComparison.Ordinal) : -1;
            string said = (at > 0 ? line.Substring(at + 2) : line).Trim();
            string cause = HookCause(said);
            if (cause != null && state.Cause == null) { state.Cause = cause; state.Line = said; }
            if (said.StartsWith("ready: ",StringComparison.Ordinal) && cause == null) state.Ready = true;
            if (said.StartsWith("title: first tick",StringComparison.Ordinal)) state.Ticking = true;
        }
        return state;
    }
    static string HookCause(string said) {
        const StringComparison o = StringComparison.Ordinal;
        if (said.StartsWith("tick hook failed",o)) return "taken";
        if (said.StartsWith("required signatures missing",o) || said.StartsWith("unsupported host executable",o) || said.StartsWith("preflight refused",o)) return "unsupported";
        if (said.StartsWith("no plugins in ",o) || said.StartsWith("ready: 0 plugin",o)) return "plugin";
        if (said.StartsWith("plugin benchmark_flyover.asi: ",o) && !said.EndsWith(": load returned 0",o)) return "plugin";
        return null;
    }

    internal const string VirageCommit = "67c564ae59797324b91905f79396ffd505b72144";
    internal static string StopKind(string code,bool inFlight) {
        switch (code ?? "") {
            case "player_or_scene_unavailable": case "player_unavailable": case "camera_not_ready": case "actor_start_teleport_unverified":
            case "input_route_departure_mismatch": case "flight_camera_initial_alignment_failed": case "aircraft_spawn_task_unavailable":
            case "aircraft_not_found": case "aircraft_boarding_failed": case "aircraft_takeoff_unverified":
            case "script_camera_no_owner_tick": case "script_camera_not_created":
                return "start";
            case "post_physics_move_not_scheduled": case "flight_position_mismatch": case "camera_screen_faded": case "camera_not_following_player":
            case "player_or_camera_unavailable_at_checkpoint": case "actor_in_vehicle_or_unavailable": case "actor_altitude_outside_bounds":
            case "actor_camera_or_route_unverified": case "input_route_player_did_not_move": case "flight_clock_readback_mismatch":
            case "clock_readback_mismatch": case "viewpoint_changed": case "aircraft_low_flight_unverified": case "aircraft_camera_not_following":
            case "aircraft_off_route": case "aircraft_destination_not_reached": case "camera_not_on_route":
                return inFlight ? "flight" : "start";
            case "invalid_pass_count": case "pass_setting_too_long": case "invalid_duration": case "invalid_flight_route":
            case "invalid_flight_waypoint": case "aircraft_invalid_route": case "aircraft_start_too_far_from_save":
            case "post_physics_callback_unavailable": case "aircraft_task_api_unavailable": case "actor_telemetry_unavailable":
            case "flight_path_unreadable": case "flight_path_invalid": case "flight_path_needs_camera": case "flight_path_start_mismatch":
            case "script_camera_no_owner_tick_in_host": case "script_camera_native_missing": case "camera_telemetry_unavailable":
                return "setup";
            default:
                return Native(code) ? "setup" : "unknown";
        }
    }
    static bool Native(string code) { return code != null && code.Length > 0 && code == code.ToUpperInvariant() && code.Any(Char.IsLetter); }
    internal static string[] StopText(string code,bool inFlight) {
        string c = code ?? "";
        switch (c) {
            case "flight_position_mismatch": case "actor_camera_or_route_unverified": case "post_physics_move_not_scheduled":
            case "camera_not_following_player": case "actor_altitude_outside_bounds": case "camera_not_on_route":
                return new[] { "benchStop_" + c, inFlight ? "benchAdvice_slow" : "benchWhat_start" };
            case "script_camera_no_owner_tick": case "script_camera_not_created":
                return new[] { "benchStop_script_camera", "benchWhat_plugin" };
            case "camera_telemetry_unavailable":
                return new[] { "benchStop_actor_telemetry_unavailable", "benchAdvice_disk" };
            case "flight_path_unreadable": case "flight_path_invalid": case "flight_path_needs_camera": case "flight_path_start_mismatch":
                return new[] { "benchStop_config", "benchWhat_setup" };
            case "script_camera_no_owner_tick_in_host": case "script_camera_native_missing":
                return new[] { "benchStop_hook", "benchWhat_setup" };
            case "camera_screen_faded":
                return new[] { "benchStop_" + c, inFlight ? "benchAdvice_fade" : "benchWhat_start" };
            case "player_or_camera_unavailable_at_checkpoint": case "input_route_player_did_not_move":
                return new[] { "benchStop_" + c, "benchWhat_plugin" };
            case "actor_in_vehicle_or_unavailable":
                return new[] { "benchStop_" + c, inFlight ? "benchWhat_plugin" : "benchAdvice_vehicle" };
            case "flight_clock_readback_mismatch": case "clock_readback_mismatch":
                return new[] { "benchStop_flight_clock_readback_mismatch", "benchAdvice_mission" };
            case "player_or_scene_unavailable": case "player_unavailable": case "actor_start_teleport_unverified":
            case "flight_camera_initial_alignment_failed": case "input_route_departure_mismatch":
                return new[] { "benchStop_" + c, "benchWhat_start" };
            case "actor_telemetry_unavailable":
                return new[] { "benchStop_" + c, "benchAdvice_disk" };
            case "invalid_pass_count": case "pass_setting_too_long": case "invalid_duration": case "invalid_flight_route":
            case "invalid_flight_waypoint": case "aircraft_invalid_route": case "aircraft_start_too_far_from_save":
                return new[] { "benchStop_config", "benchWhat_setup" };
            case "post_physics_callback_unavailable": case "aircraft_task_api_unavailable":
                return new[] { "benchStop_hook", "benchWhat_setup" };
            default:
                return Native(c) ? new[] { "benchStop_native", "benchWhat_setup" } : new string[] { null, "benchWhat_plugin" };
        }
    }
    internal static string VirageCode(Result r) {
        switch (r == null ? null : r.Failure) {
            case null: return null;
            case "plugin": return "scenario_error";
            case "stalled": return r.FailureDetail == "pictures" ? "frames_stalled" : r.FailureDetail == "world" ? "startup_timeout" : "scenario_timeout";
            case "hook": return "startup_timeout";
            case "save": return "save_failed";
            case "exited": case "crashed": return "game_exited";
            case "cancelled": return "cancelled";
            case "waiting": return "waiting_for_player";
            case "timing": return "scenario_mismatch";
            case "frames": return "frame_data";
            default: return "internal";
        }
    }

    internal sealed class Ending { internal string Kind, Cause, Detail; }
    internal static void SaveEnding(string run,Ending e) {
        if (e == null || e.Kind == null) return;
        Files.WriteAtomic(Path.Combine(run,EndFile),Files.Json.Serialize(new Dictionary<string,object> { {"kind",e.Kind}, {"cause",e.Cause}, {"detail",e.Detail}, {"utc",DateTime.UtcNow.ToString("o",CultureInfo.InvariantCulture)} }));
    }
    internal static Ending ReadEnding(string run) {
        var doc = ReadJson(Path.Combine(run,EndFile));
        if (doc == null || !(doc.ContainsKey("kind") && doc["kind"] is string)) return null;
        return new Ending { Kind = (string)doc["kind"], Cause = doc.ContainsKey("cause") ? doc["cause"] as string : null, Detail = doc.ContainsKey("detail") ? doc["detail"] as string : null };
    }

    internal sealed class Event { internal string Kind, Name; internal long Ns; internal double[] Position; }
    internal static List<Event> Events(string run) {
        var list = new List<Event>();
        string path = Path.Combine(run,"scenario.jsonl");
        string text;
        try {
            if (!File.Exists(path)) return list;
            using (var s = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
            using (var r = new StreamReader(s,Encoding.UTF8)) text = r.ReadToEnd();
        } catch (IOException) { return list; } catch (UnauthorizedAccessException) { return list; }
        int end = text.LastIndexOf((char)10);
        if (end < 0) return list;
        foreach (string line in text.Substring(0,end).Split((char)10)) {
            if (line.Trim().Length == 0) continue;
            Dictionary<string,object> e;
            try { e = Files.Json.Deserialize<Dictionary<string,object>>(line); } catch (ArgumentException) { continue; } catch (InvalidOperationException) { continue; }
            object kind, name, ticks, hz, at;
            if (e == null || !e.TryGetValue("event",out kind) || !e.TryGetValue("name",out name) || !e.TryGetValue("qpc_ticks",out ticks) || !e.TryGetValue("qpc_hz",out hz)) continue;
            long t, f;
            try { t = Convert.ToInt64(ticks,CultureInfo.InvariantCulture); f = Convert.ToInt64(hz,CultureInfo.InvariantCulture); }
            catch (FormatException) { continue; } catch (InvalidCastException) { continue; } catch (OverflowException) { continue; }
            if (t <= 0 || f <= 0) continue;
            double[] position = null;
            var xyz = e.TryGetValue("position",out at) ? at as System.Collections.ArrayList : null;
            if (xyz != null && xyz.Count >= 3)
                try { position = new[]{ Convert.ToDouble(xyz[0],CultureInfo.InvariantCulture), Convert.ToDouble(xyz[1],CultureInfo.InvariantCulture), Convert.ToDouble(xyz[2],CultureInfo.InvariantCulture) }; }
                catch (FormatException) {} catch (InvalidCastException) {}
            list.Add(new Event { Kind = Convert.ToString(kind,CultureInfo.InvariantCulture), Name = Convert.ToString(name,CultureInfo.InvariantCulture), Ns = (long)((decimal)t * 1000000000m / f), Position = position });
        }
        return list;
    }
    internal sealed class Stats {
        internal int Samples, Over100;
        internal double Fps, P50, P95, P99, Worst, Low1;
        internal double? Displayed, Generated, DriverCores, BackgroundCpu;
        internal double? Low01, P999;
        internal bool HasLow1 { get { return !RunMetrics.Enabled || (Samples >= 100 && Low1 > 0); } }
        internal Busy GpuBusy, CpuBusy;
    }
    internal sealed class Busy {
        internal const string GpuColumn = "gpu_busy_ms", CpuColumn = "cpu_busy_ms";
        internal const double Most = 10000;
        internal int Samples;
        internal double P50, P95, P99;
        internal static Busy Of(List<double> ms) {
            if (ms == null || ms.Count == 0) return null;
            var s = ms.OrderBy(x => x).ToList();
            Func<double,double> pick = f => s[Math.Max(0,(int)Math.Ceiling(f * s.Count) - 1)];
            return new Busy { Samples = s.Count, P50 = pick(0.50), P95 = pick(0.95), P99 = pick(0.99) };
        }
        internal static bool Parse(string[] parts,int column,out double ms) {
            ms = 0;
            return column >= 0 && column < parts.Length && Double.TryParse(parts[column].Trim(),NumberStyles.Float,CultureInfo.InvariantCulture,out ms)
                && !Double.IsNaN(ms) && ms >= 0 && ms <= Most;
        }
        internal static Busy Read(Dictionary<string,object> d,string name) {
            double? p50 = Number(d.Get(name + "_p50_ms")), p95 = Number(d.Get(name + "_p95_ms")), p99 = Number(d.Get(name + "_p99_ms"));
            return p50 == null || p95 == null || p99 == null ? null : new Busy { P50 = p50.Value, P95 = p95.Value, P99 = p99.Value };
        }
        static double? Number(object v) {
            return v is int || v is long || v is decimal || v is double ? (double?)Convert.ToDouble(v,CultureInfo.InvariantCulture) : null;
        }
        internal void Into(Dictionary<string,object> d,string name) {
            d[name + "_p50_ms"] = P50; d[name + "_p95_ms"] = P95; d[name + "_p99_ms"] = P99;
        }
    }
    internal const string HookFailureText = "failed: the benchmark's hook could not start";
    internal sealed class Result {
        internal string Status;
        internal bool Whole;
        internal string Failure, FailureCause, FailureDetail;
        internal int FailureZone, FailurePass;
        internal bool FailureWarm;
        internal double? FailureSeconds, FreezeMs, FreezeAt;
        internal Stats Overall;
        internal double? FpsOfZones;
        internal readonly List<Stats> Zones = new List<Stats>();
        internal readonly List<double[]> Series = new List<double[]>();
        internal bool Anchored;
        internal string FrameSource;
        internal bool Warm;
        internal int Measured;
        internal double? Duration, Load, PassTime, Exit;
        internal StringBuilder Frames;
        internal int Round, Rounds;
        internal long RoundStartNs;
        internal BenchEnv Environment;
        internal BenchMem CardMemory;
        internal RunMetrics Metrics;
    }
    static double[] Curve(List<double> ms) {
        if (ms == null || ms.Count == 0) return null;
        int step = Math.Max(1,(int)Math.Ceiling(ms.Count / 600.0));
        var points = new List<double>();
        for (int i = 0; i < ms.Count; i += step) points.Add(ms.Skip(i).Take(step).Max());
        return points.ToArray();
    }
    internal static Stats Summarize(List<double> ms) {
        if (ms == null || ms.Count == 0) return null;
        var s = ms.OrderBy(x => x).ToList();
        Func<double,double> pick = f => s[Math.Max(0,(int)Math.Ceiling(f * s.Count) - 1)];
        int slowest = Math.Max(1,(int)Math.Ceiling(0.01 * s.Count));
        return new Stats { Samples = s.Count, Fps = 1000.0 * s.Count / s.Sum(), P50 = pick(0.50), P95 = pick(0.95), P99 = pick(0.99), Over100 = s.Count(x => x > 100), Worst = s[s.Count - 1],
            Low1 = 1000.0 / s.Skip(s.Count - slowest).Average(),
            Low01 = RunMetrics.Enabled ? RunMetrics.Low01(s) : null,
            P999 = RunMetrics.Enabled && s.Count >= 1000 ? (double?)pick(0.999) : null };
    }
    sealed class Window {
        internal int Pass, Zone; internal bool Warm; internal long Start, End;
        internal readonly List<long> Marks = new List<long>();
        internal string Phase(long ns) {
            int q = 1;
            for (int i = 1; i < Marks.Count; i++) if (ns >= Marks[i]) q = i + 1;
            return "flight_" + q;
        }
        internal int Quarter(long ns) { int q = 0; for (int i = 1; i < Marks.Count; i++) if (ns >= Marks[i]) q = i; return Math.Min(3,q); }
    }
    internal static Result Compute(string run,string hookCause,string hookDetail) {
        return Compute(run,hookCause == null ? null : new Ending { Kind = "hook", Cause = hookCause, Detail = hookDetail });
    }
    internal static Result Compute(string run,Ending ending = null,int round = 0) {
        int of; string sessionFolder = SessionOf(run,out of);
        if (sessionFolder != null && round == 0) return Compute(sessionFolder,ending,of);
        var events = Events(run);
        var plan = ReadPlan(run);
        var route = RouteOf(run);
        int zoneCount = route.Zones.Length;
        if (ending == null) ending = ReadEnding(run);
        var windows = new List<Window>();
        Window open = null;
        int pass = 0, zone = 0; Event error = null; long flightOf = -1, errorFlight = -1; int errorPass = 0, errorZone = 0;
        foreach (var e in events) {
            if (e.Kind == "pass") {
                int n; if (Int32.TryParse(e.Name,out n)) { pass = n; var begun = PassOf(plan,n); zone = begun != null ? begun.Zone : n; open = null; flightOf = -1; }
            } else if (e.Kind == "setup" && e.Name == "teleport") {
                int at = ZoneAt(e.Position,route); if (at > 0) zone = at;
            } else if (e.Kind == "phase" && e.Name == "flight") {
                var flying = PassOf(plan,pass);
                open = new Window { Pass = pass, Zone = zone, Start = e.Ns,
                    Warm = flying == null ? round > 0 : flying.Warmup || (round > 0 && flying.Round != round) };
                open.Marks.Add(e.Ns); flightOf = e.Ns;
            } else if (e.Kind == "checkpoint" && open != null) open.Marks.Add(e.Ns);
            else if (e.Kind == "finish" && e.Name == "flyover" && open != null) { open.End = e.Ns; windows.Add(open); open = null; flightOf = -1; }
            else if (e.Kind == "error" && error == null) { error = e; errorFlight = flightOf; errorPass = pass; errorZone = zone; }
        }
        int lastRound = RoundOf(plan,pass);
        if (round > 0 && error != null && RoundOf(plan,errorPass) != round) { error = null; errorFlight = -1; }
        bool session = events.Any(e => e.Kind == "finish" && e.Name == "session");
        var measuredZones = plan.Where(p => !p.Warmup && (round == 0 || p.Round == round)).Select(p => p.Zone).Distinct().ToList();
        var flown = windows.Where(w => !w.Warm && w.Zone >= 1 && w.Zone <= zoneCount).ToList();
        var result = new Result { Anchored = events.Any(e => e.Kind == "anchor"), Warm = plan.Any(p => p.Warmup), Measured = measuredZones.Count,
            Round = round, Rounds = Rounds(plan) };
        result.Environment = BenchEnvironment.Of(run,flown.Select(w => new KeyValuePair<long,long>(w.Start,w.End)));
        result.CardMemory = BenchMemory.Of(run,flown.Select(w => new KeyValuePair<long,long>(w.Start,w.End)));
        bool allFlown = measuredZones.All(z => flown.Any(w => w.Zone == z));
        bool done = allFlown && (session || round > 0);
        if (error != null) {
            result.Status = "failed"; result.Failure = "plugin"; result.FailureCause = error.Name;
            result.FailurePass = errorPass; result.FailureZone = errorZone;
            if (errorFlight >= 0) result.FailureSeconds = (error.Ns - errorFlight) / 1e9;
        } else if (done) result.Status = "complete";
        else if (round > 0 && lastRound != round) result.Status = "incomplete";
        else if (events.Count == 0 && (Hook(run).Failed || (ending != null && ending.Kind == "hook"))) {
            var hook = Hook(run);
            result.Status = "failed"; result.Failure = "hook";
            result.FailureCause = hook.Failed ? hook.Cause : ending.Cause; result.FailureDetail = hook.Failed ? hook.Line : ending.Detail;
        } else if (ending != null && ending.Kind != null && ending.Kind != "cancelled" && ending.Kind != "hook" && ending.Kind != "waiting") {
            result.Status = "failed"; result.Failure = ending.Kind; result.FailureDetail = ending.Detail;
        } else {
            result.Status = "incomplete";
            if (ending != null && (ending.Kind == "cancelled" || ending.Kind == "waiting")) { result.Failure = ending.Kind; result.FailureDetail = ending.Detail; }
        }
        if (result.Failure != null && result.Failure != "plugin" && pass > 0) {
            result.FailurePass = pass; result.FailureZone = zone;
        }
        var stoppedIn = PassOf(plan,result.FailurePass); result.FailureWarm = stoppedIn != null && stoppedIn.Warmup;
        long startNs, endNs; ReadTime(run,out startNs,out endNs);
        var anchor = events.FirstOrDefault(e => e.Kind == "anchor");
        var ended = events.FirstOrDefault(e => e.Kind == "finish" && e.Name == "session");
        long lastNs = endNs > 0 ? endNs : events.Count > 0 ? events[events.Count - 1].Ns : 0;
        if (round == 0 && startNs > 0 && lastNs > startNs) result.Duration = (lastNs - startNs) / 1e9;
        if (round <= 1 && startNs > 0 && anchor != null && anchor.Ns > startNs) result.Load = (anchor.Ns - startNs) / 1e9;
        if ((round == 0 || round == result.Rounds) && ended != null && endNs > ended.Ns) result.Exit = (endNs - ended.Ns) / 1e9;
        var before = new List<double>(); long passAt = -1, roundFrom = -1, roundTo = -1; int passing = 0;
        foreach (var e in events) {
            if (e.Kind == "pass") {
                int n; passing = Int32.TryParse(e.Name,out n) ? n : 0;
                bool mine = round == 0 || RoundOf(plan,passing) == round;
                passAt = mine ? e.Ns : -1;
                if (mine && roundFrom < 0) roundFrom = e.Ns;
            }
            else if (e.Kind == "phase" && e.Name == "flight" && passAt >= 0) { before.Add((e.Ns - passAt) / 1e9); passAt = -1; }
            else if (e.Kind == "finish" && e.Name == "flyover" && round > 0 && RoundOf(plan,passing) == round) roundTo = e.Ns;
        }
        if (before.Count > 0) { before.Sort(); result.PassTime = before[before.Count / 2]; }
        if (round > 0 && roundFrom > 0) {
            result.RoundStartNs = roundFrom;
            long until = result.Status == "complete" && roundTo > roundFrom ? roundTo : lastNs;
            if (until > roundFrom) result.Duration = (until - roundFrom) / 1e9;
        }
        string frames = Path.Combine(run,"presents.csv");
        result.FrameSource = "engine";
        if (!File.Exists(frames) || new FileInfo(frames).Length < 64) { frames = Path.Combine(run,"presents-hook.csv"); result.FrameSource = "hook"; }
        if (!File.Exists(frames)) {
            result.FrameSource = null;
            if (windows.Count > 0 && result.Status == "complete") { result.Status = "failed"; result.Failure = "frames"; result.FailureCause = "no_frame_file"; }
            return result;
        }
        if (windows.Count == 0 && error == null) return result;
        var settings = ReadJson(Path.Combine(run,SettingsFile));
        bool generating = settings != null && settings.ContainsKey("frame_generation") && settings["frame_generation"] is string && (string)settings["frame_generation"] != "off";
        bool marked = false;
        var shown = new Dictionary<string,Dictionary<int,int>>();
        var made = new Dictionary<string,Dictionary<int,int>>();
        var byChain = new Dictionary<string,Dictionary<int,List<double>>>();
        var gpuByChain = new Dictionary<string,Dictionary<int,List<double>>>();
        var cpuByChain = new Dictionary<string,Dictionary<int,List<double>>>();
        int gpuColumn = -1, cpuColumn = -1;
        var quarters = new Dictionary<string,Dictionary<int,int[]>>();
        var last = new Dictionary<string,KeyValuePair<long,int>>();
        var stopped = new Dictionary<string,List<long>>();
        long stopFrom = errorFlight >= 0 ? errorFlight : -1, stopTo = error != null ? error.Ns + 500000000L : -1;
        var starts = windows.Select(w => w.Start).ToArray();
        var csv = new StringBuilder("elapsed_seconds,qpc_ticks,qpc_hz,swap_chain,frametime_ms,pass,phase,generated\n");
        var firstMeasured = windows.FirstOrDefault(w => !w.Warm);
        long origin = round > 0 && firstMeasured != null ? firstMeasured.Start : windows.Count > 0 ? windows[0].Start : 0;
        string header = null;
        long lastFrame = 0;
        foreach (string line in ReadLines(frames)) {
            if (header == null) {
                header = line;
                var columns = line.Split(',').Select(c => c.Trim()).ToList();
                marked = columns.Contains("generated");
                gpuColumn = columns.IndexOf(Busy.GpuColumn); cpuColumn = columns.IndexOf(Busy.CpuColumn);
                continue;
            }
            var parts = line.Split(',');
            long ticks, hz;
            if (parts.Length < 3 || !Int64.TryParse(parts[0],out ticks) || !Int64.TryParse(parts[1],out hz) || hz <= 0) continue;
            string chain = parts[2].Trim();
            if (chain.Length == 0) continue;
            bool generated = parts.Length > 3 && parts[3].Trim() == "1";
            long ns = (long)((decimal)ticks * 1000000000m / hz);
            if (!generated && ns > lastFrame) lastFrame = ns;
            if (stopFrom >= 0 && !generated && ns >= stopFrom && ns <= stopTo) {
                List<long> l; if (!stopped.TryGetValue(chain,out l)) stopped[chain] = l = new List<long>(); l.Add(ns);
            }
            int at = Array.BinarySearch(starts,ns);
            if (at < 0) at = ~at - 1;
            if (at < 0 || ns >= windows[at].End) { if (!generated) last.Remove(chain); continue; }
            var w = windows[at];
            Count(shown,chain,at);
            double? interval = null;
            if (generated) Count(made,chain,at);
            else {
                KeyValuePair<long,int> prev;
                if (last.TryGetValue(chain,out prev) && prev.Value == at && ticks > prev.Key) {
                    interval = (ticks - prev.Key) * 1000.0 / hz;
                    if (!w.Warm) {
                        Dictionary<int,List<double>> c; if (!byChain.TryGetValue(chain,out c)) byChain[chain] = c = new Dictionary<int,List<double>>();
                        List<double> l; if (!c.TryGetValue(at,out l)) c[at] = l = new List<double>(); l.Add(interval.Value);
                        double busy;
                        if (Busy.Parse(parts,gpuColumn,out busy)) Keep(gpuByChain,chain,at,busy);
                        if (Busy.Parse(parts,cpuColumn,out busy)) Keep(cpuByChain,chain,at,busy);
                        Dictionary<int,int[]> q; if (!quarters.TryGetValue(chain,out q)) quarters[chain] = q = new Dictionary<int,int[]>();
                        int[] n; if (!q.TryGetValue(at,out n)) q[at] = n = new int[4]; n[w.Quarter(ns)]++;
                    }
                }
                last[chain] = new KeyValuePair<long,int>(ticks,at);
            }
            if (round > 0 && w.Warm) continue;
            csv.Append(((ns - origin) / 1e9).ToString("0.000000",CultureInfo.InvariantCulture)).Append(',').Append(ticks).Append(',').Append(hz).Append(',').Append(chain).Append(',')
               .Append(interval.HasValue ? interval.Value.ToString("0.0000",CultureInfo.InvariantCulture) : "").Append(',').Append(w.Pass).Append(',').Append(w.Phase(ns)).Append(',')
               .Append(generated ? "1" : "0").Append('\n');
        }
        result.Frames = csv;
        result.Whole = allFlown && error == null && flown.Count > 0 && lastFrame >= flown.Max(w => w.End) - 1000000000L;
        if (result.Whole && result.Status == "failed" && (result.Failure == "crashed" || result.Failure == "exited")) result.Status = "incomplete";
        if (result.FrameSource == "hook" && generating && !marked && result.Status != "failed") { result.Status = "failed"; result.Failure = "frames"; result.FailureCause = "generated_unknown"; }
        if (error != null && stopped.Count > 0) {
            var chainOf = stopped.OrderByDescending(c => c.Value.Count).First().Value;
            chainOf.Sort();
            for (int i = 1; i < chainOf.Count; i++) {
                long a = chainOf[i - 1], b = chainOf[i];
                if (b < error.Ns - 4000000000L || a > error.Ns) continue;
                double ms = (b - a) / 1e6;
                if (!result.FreezeMs.HasValue || ms > result.FreezeMs.Value) { result.FreezeMs = ms; result.FreezeAt = (a - errorFlight) / 1e9; }
            }
        }
        if (byChain.Count == 0) {
            if (flown.Count > 0 && result.Status == "complete") { result.Status = "failed"; result.Failure = "frames"; result.FailureCause = "no_frames"; }
            return result;
        }
        Func<string,uint> chainId = key => {
            uint id;
            return RunMetrics.Enabled && UInt32.TryParse(key,NumberStyles.None,CultureInfo.InvariantCulture,out id) ? id : UInt32.MaxValue;
        };
        var top = byChain.OrderByDescending(c => c.Value.Values.Sum(l => l.Count)).ThenBy(c => chainId(c.Key)).First();
        Func<string,IEnumerable<int>,Dictionary<string,Dictionary<int,int>>,bool,double?> rate = (chain,ws,counts,zero) => {
            var list = ws.ToList();
            double seconds = list.Sum(i => (windows[i].End - windows[i].Start) / 1e9);
            Dictionary<int,int> per; counts.TryGetValue(chain,out per);
            int n = per == null ? 0 : list.Sum(i => { int c; return per.TryGetValue(i,out c) ? c : 0; });
            return seconds > 0 && (n > 0 || zero) ? (double?)(n / seconds) : null;
        };
        var measuredAt = Enumerable.Range(0,windows.Count).Where(i => !windows[i].Warm && windows[i].Zone >= 1 && windows[i].Zone <= zoneCount).ToList();
        result.Overall = Summarize(top.Value.Values.SelectMany(l => l).ToList());
        if (result.Overall != null) { result.Overall.Displayed = rate(top.Key,measuredAt,shown,false); result.Overall.Generated = rate(top.Key,measuredAt,made,true); }
        var probe = Probe(run);
        if (result.Overall != null) Sampled(result.Overall,probe,measuredAt.Select(i => windows[i]));
        if (result.Overall != null) {
            result.Overall.GpuBusy = Busy.Of(Kept(gpuByChain,top.Key,top.Value.Keys));
            result.Overall.CpuBusy = Busy.Of(Kept(cpuByChain,top.Key,top.Value.Keys));
        }
        for (int z = 1; z <= zoneCount; z++) {
            int which = z;
            var mine = measuredAt.Where(i => windows[i].Zone == which).ToList();
            var ms = new List<double>(); string chainOf = null;
            var gpuMs = new List<double>(); var cpuMs = new List<double>();
            foreach (int i in mine) {
                var best = byChain.Where(c => c.Value.ContainsKey(i)).OrderByDescending(c => c.Value[i].Count).ThenBy(c => chainId(c.Key)).FirstOrDefault();
                if (best.Value == null) continue;
                ms.AddRange(best.Value[i]); chainOf = best.Key;
                gpuMs.AddRange(Kept(gpuByChain,best.Key,new[]{ i })); cpuMs.AddRange(Kept(cpuByChain,best.Key,new[]{ i }));
                int[] q; if (result.Status == "complete" && quarters[best.Key].TryGetValue(i,out q) && windows[i].Marks.Count == 4 && q.Any(c => c == 0)) {
                    result.Status = "failed"; result.Failure = "frames"; result.FailureCause = "quarter_without_frames"; result.FailureZone = which; result.FailurePass = windows[i].Pass;
                }
                if (result.Status == "complete" && windows[i].Marks.Count == 4) {
                    double share = route.Zones[which - 1].Seconds / 4.0;
                    var bounds = windows[i].Marks.Concat(new[]{ windows[i].End }).ToList();
                    for (int k = 1; k < bounds.Count; k++)
                        if (Math.Abs((bounds[k] - bounds[k - 1]) / 1e9 - share) > 1) {
                            result.Status = "failed"; result.Failure = "timing"; result.FailureCause = "quarter_duration"; result.FailureZone = which; result.FailurePass = windows[i].Pass;
                            result.FailureDetail = "quarter " + k + ": " + ((bounds[k] - bounds[k - 1]) / 1e9).ToString("0.00",CultureInfo.InvariantCulture) + " s for " + share.ToString("0.00",CultureInfo.InvariantCulture) + " s";
                            break;
                        }
                }
            }
            var s = Summarize(ms);
            if (s != null && chainOf != null) { s.Displayed = rate(chainOf,mine,shown,false); s.Generated = rate(chainOf,mine,made,true); Sampled(s,probe,mine.Select(i => windows[i])); }
            if (s != null) { s.GpuBusy = Busy.Of(gpuMs); s.CpuBusy = Busy.Of(cpuMs); }
            result.Zones.Add(s);
            result.Series.Add(s != null ? Curve(ms) : null);
        }
        var planned = Enumerable.Range(1,zoneCount).Where(z => measuredZones.Contains(z)).ToList();
        var failed = PassOf(plan,result.FailurePass); result.FailureWarm = failed != null && failed.Warmup;
        if (planned.Count > 0 && planned.All(z => result.Zones[z - 1] != null)) result.FpsOfZones = planned.Average(z => result.Zones[z - 1].Fps);
        if (RunMetrics.Enabled) result.Metrics = RunMetrics.Observe(run,plan,result,settings);
        return result;
    }
    static void Keep(Dictionary<string,Dictionary<int,List<double>>> values,string chain,int at,double v) {
        Dictionary<int,List<double>> c; if (!values.TryGetValue(chain,out c)) values[chain] = c = new Dictionary<int,List<double>>();
        List<double> l; if (!c.TryGetValue(at,out l)) c[at] = l = new List<double>(); l.Add(v);
    }
    static List<double> Kept(Dictionary<string,Dictionary<int,List<double>>> values,string chain,IEnumerable<int> windows) {
        var all = new List<double>();
        Dictionary<int,List<double>> c;
        if (!values.TryGetValue(chain,out c)) return all;
        foreach (int i in windows) { List<double> l; if (c.TryGetValue(i,out l)) all.AddRange(l); }
        return all;
    }
    static void Count(Dictionary<string,Dictionary<int,int>> counts,string chain,int at) {
        Dictionary<int,int> c; if (!counts.TryGetValue(chain,out c)) counts[chain] = c = new Dictionary<int,int>();
        int n; c.TryGetValue(at,out n); c[at] = n + 1;
    }
    internal static IEnumerable<string> ReadLines(string path) {
        using (var s = new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete))
        using (var r = new StreamReader(s,Encoding.ASCII)) {
            string line;
            while ((line = r.ReadLine()) != null) yield return line;
        }
    }
    internal static List<double[]> Probe(string run) {
        var list = new List<double[]>();
        string path = Path.Combine(run,ProbeFile);
        try {
            if (!File.Exists(path)) return list;
            foreach (var line in ReadLines(path).Skip(1)) {
                var p = line.Split(',');
                long ns; double driver, cpu;
                if (p.Length >= 3 && Int64.TryParse(p[0],out ns) && Double.TryParse(p[1],NumberStyles.Float,CultureInfo.InvariantCulture,out driver) && Double.TryParse(p[2],NumberStyles.Float,CultureInfo.InvariantCulture,out cpu))
                    list.Add(new[]{ (double)ns, driver, cpu });
            }
        } catch (IOException) {} catch (UnauthorizedAccessException) {}
        return list;
    }
    static void Sampled(Stats s,List<double[]> probe,IEnumerable<Window> ws) {
        var inside = probe.Where(p => ws.Any(w => p[0] >= w.Start && p[0] < w.End)).ToList();
        if (inside.Count == 0) return;
        s.DriverCores = inside.Average(p => p[1]); s.BackgroundCpu = inside.Average(p => p[2]);
    }
    internal const double DriverWarmCores = 0.5, BackgroundLimit = 15;
    internal static bool? Quiet(Stats s) {
        if (s == null || !s.DriverCores.HasValue) return null;
        return s.DriverCores.Value <= DriverWarmCores && (!s.BackgroundCpu.HasValue || s.BackgroundCpu.Value <= BackgroundLimit);
    }
    internal static void Save(string run,Result r,string launcher = null,string session = null,Dictionary<string,object> comparison = null) {
        Func<Stats,object> s = x => {
            if (x == null) return null;
            var d = new Dictionary<string,object> { {"samples",x.Samples}, {"fps_mean",x.Fps}, {"frametime_p50_ms",x.P50},
                {"frametime_p95_ms",x.P95}, {"frametime_p99_ms",x.P99}, {"displayed_fps",x.Displayed}, {"generated_fps",x.Generated}, {"frames_over_100ms",x.Over100},
                {"worst_frame_ms",x.Worst}, {"low_1pct_fps",x.Low1}, {"driver_background_cores",x.DriverCores}, {"background_cpu_percent",x.BackgroundCpu} };
            if (RunMetrics.Enabled) {
                if (!x.HasLow1) d["low_1pct_fps"] = null;
                d["low_0_1pct_fps"] = x.Low01;
                d["frametime_p99_9_ms"] = x.P999;
            }
            if (x.GpuBusy != null) x.GpuBusy.Into(d,"gpu_busy");
            if (x.CpuBusy != null) x.CpuBusy.Into(d,"cpu_busy");
            return (object)d;
        };
        object failure = r.Failure == null ? null : (object)new Dictionary<string,object> { {"code",VirageCode(r)}, {"kind",r.Failure}, {"cause",r.FailureCause}, {"detail",r.FailureDetail},
            {"zone",r.FailureZone > 0 ? (object)r.FailureZone : null}, {"pass",r.FailurePass > 0 ? (object)r.FailurePass : null}, {"seconds",r.FailureSeconds},
            {"freeze_ms",r.FreezeMs}, {"freeze_at_seconds",r.FreezeAt} };
        var route = RouteOf(session ?? run);
        string virage = route.Commit ?? VirageCommit;
        if (launcher != null) {
            var before = ReadJson(Path.Combine(run,"results.json"));
            virage = before != null && before.ContainsKey("virage_commit") ? before["virage_commit"] as string : null;
        }
        string source = r.FrameSource == "hook" ? "ScriptHook's present probe (frame generation's pictures not told apart)" : "engine presents (generated frames left out of frame times)";
        var doc = new Dictionary<string,object> { {"format","kelvaroq-virage-results"}, {"version",2}, {"frame_source",source},
            {"frame_file",r.FrameSource == "hook" ? "presents-hook.csv" : r.FrameSource == "engine" ? "presents.csv" : null}, {"track",route.Track},
            {"route",route.Name}, {"track_sha256",route.Sha256}, {"virage_commit",virage}, {"launcher",launcher ?? Product.Version}, {"status",r.Status}, {"failure",failure},
            {"warmup_pass",r.Warm}, {"quiet",Quiet(r.Overall)}, {"settings",ReadJson(Path.Combine(run,SettingsFile))},
            {"timing",new Dictionary<string,object> { {"duration_seconds",r.Duration}, {"load_seconds",r.Load}, {"pass_seconds",r.PassTime}, {"exit_seconds",r.Exit} }},
            {"summary",s(r.Overall)}, {"fps_mean_of_zones",r.FpsOfZones}, {"zones",r.Zones.Select(s).ToList()} };
        if (r.Environment != null) doc["environment"] = r.Environment.ToJson();
        if (r.CardMemory != null) doc["card_memory"] = r.CardMemory.ToJson();
        if (RunMetrics.Enabled && r.Metrics != null) doc["observed"] = r.Metrics.Values;
        if (session != null) {
            doc["settings"] = ReadJson(Path.Combine(session,SettingsFile));
            doc["series"] = new Dictionary<string,object> { {"id",Path.GetFileName(session.TrimEnd('\\','/'))}, {"round",r.Round}, {"rounds",r.Rounds} };
            doc["started_utc"] = RoundStarted(session,r);
        }
        if (comparison != null) doc["comparison"] = comparison;
        doc["origin"] = CliResults.Origin(run);
        Files.WriteAtomic(Path.Combine(run,"results.json"),Files.Json.Serialize(doc));
        if (r.Frames != null) Files.WriteAtomic(Path.Combine(run,"frames.csv"),r.Frames.ToString());
        var sheet = new StringBuilder("zone,samples,fps_mean,frametime_p50_ms,frametime_p95_ms,frametime_p99_ms,frames_over_100ms,worst_frame_ms,displayed_fps,generated_fps,driver_background_cores,background_cpu_percent\n");
        Action<string,Stats> row = (name,x) => {
            Func<double?,string> f = v => v.HasValue ? v.Value.ToString("0.###",CultureInfo.InvariantCulture) : "";
            sheet.Append(name).Append(',');
            if (x == null) { sheet.Append(",,,,,,,,,,\n"); return; }
            sheet.Append(x.Samples).Append(',').Append(f(x.Fps)).Append(',').Append(f(x.P50)).Append(',').Append(f(x.P95)).Append(',').Append(f(x.P99)).Append(',')
                 .Append(x.Over100).Append(',').Append(f(x.Worst)).Append(',').Append(f(x.Displayed)).Append(',').Append(f(x.Generated)).Append(',')
                 .Append(f(x.DriverCores)).Append(',').Append(f(x.BackgroundCpu)).Append('\n');
        };
        for (int i = 0; i < r.Zones.Count; i++) row((i + 1).ToString(CultureInfo.InvariantCulture),r.Zones[i]);
        row("all",r.Overall);
        Files.WriteAtomic(Path.Combine(run,"summary.csv"),sheet.ToString());
    }
    static string RoundStarted(string session,Result r) {
        long startNs, endNs; ReadTime(session,out startNs,out endNs);
        var settings = ReadJson(Path.Combine(session,SettingsFile));
        DateTime at;
        if (r.RoundStartNs <= 0 || startNs <= 0 || settings == null || !(settings.Get("started_utc") is string) ||
            !DateTime.TryParse((string)settings["started_utc"],CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out at)) return null;
        return at.AddSeconds(Math.Max(0,(r.RoundStartNs - startNs) / 1e9)).ToString("o",CultureInfo.InvariantCulture);
    }

    internal const string SeriesFormat = "kelvaroq-virage-series";
    internal sealed class Series {
        internal string Folder;
        internal int Rounds;
        internal double? Duration;
        internal readonly List<Result> Runs = new List<Result>();
        internal List<Result> Done { get { return Runs.Where(r => r.Status == "complete" && r.Overall != null).ToList(); } }
        internal double? Mean(Func<Stats,double> of) { return MeanOf(Done.Select(r => of(r.Overall)).ToList()); }
        internal double? Spread(Func<Stats,double> of) { return SpreadOf(Done.Select(r => of(r.Overall)).ToList()); }
    }
    internal static double? MeanOf(IList<double> v) { return v.Count == 0 ? null : (double?)v.Average(); }
    internal static double? SpreadOf(IList<double> v) {
        if (v.Count < 2) return null;
        double m = v.Average();
        return Math.Sqrt(v.Sum(x => (x - m) * (x - m)) / (v.Count - 1));
    }
    internal static string RoundFolder(string session,int round) { return Path.Combine(session,"run-" + round.ToString(CultureInfo.InvariantCulture)); }
    internal static string SessionOf(string folder,out int round) {
        round = 0;
        if (String.IsNullOrEmpty(folder)) return null;
        string name = Path.GetFileName(folder.TrimEnd('\\','/'));
        if (name == null || !name.StartsWith("run-",StringComparison.Ordinal) || name.Length < 5 || name.Length > 6 || name[4] == '0'
            || !name.Substring(4).All(ch => ch >= '0' && ch <= '9')) return null;
        int k = Int32.Parse(name.Substring(4),CultureInfo.InvariantCulture);
        if (k < 1 || k > MostRuns) return null;
        string session = Path.GetDirectoryName(folder.TrimEnd('\\','/'));
        if (session == null || !File.Exists(Path.Combine(session,PlanFile))) return null;
        round = k;
        return session;
    }
    internal static bool IsSeries(string session) { return File.Exists(Path.Combine(session,PlanFile)) && Rounds(ReadPlan(session)) > 1; }
    internal static bool IsSeries(string session,Func<string,Dictionary<string,object>> json) { return json(Path.Combine(session,PlanFile)) != null && Rounds(ReadPlan(session,json)) > 1; }
    internal static Series SaveSeries(string session,Ending ending = null,string launcher = null) {
        var plan = ReadPlan(session);
        int begun = 0;
        foreach (var e in Events(session)) { int n; if (e.Kind == "pass" && Int32.TryParse(e.Name,out n)) begun = Math.Max(begun,RoundOf(plan,n)); }
        if (begun == 0) return null;
        var series = new Series { Folder = session, Rounds = Rounds(plan) };
        long startNs, endNs; ReadTime(session,out startNs,out endNs);
        if (startNs > 0 && endNs > startNs) series.Duration = (endNs - startNs) / 1e9;
        for (int k = 1; k <= begun; k++) {
            var r = Compute(session,ending,k);
            string folder = RoundFolder(session,k);
            Directory.CreateDirectory(folder);
            Save(folder,r,launcher,session);
            series.Runs.Add(r);
        }
        var done = series.Done;
        Func<Func<Stats,double>,double?> mean = of => series.Mean(of);
        var route = RouteOf(session);
        var doc = new Dictionary<string,object> { {"format",SeriesFormat}, {"version",1}, {"launcher",launcher ?? Product.Version}, {"track",route.Track}, {"route",route.Name},
            {"virage_commit",route.Commit ?? VirageCommit},
            {"rounds",series.Rounds}, {"begun",series.Runs.Count}, {"complete",done.Count}, {"warmup_pass",plan.Any(p => p.Warmup)},
            {"settings",ReadJson(Path.Combine(session,SettingsFile))},
            {"timing",new Dictionary<string,object> { {"duration_seconds",series.Duration} }},
            {"fps_mean",mean(x => x.Fps)}, {"fps_stdev",series.Spread(x => x.Fps)}, {"low_1pct_fps_mean",done.All(r => r.Overall.HasLow1) ? mean(x => x.Low1) : null},
            {"low_1pct_fps_stdev",done.All(r => r.Overall.HasLow1) ? series.Spread(x => x.Low1) : null},
            {"frametime_p95_ms_mean",mean(x => x.P95)}, {"frametime_p99_ms_mean",mean(x => x.P99)},
            {"runs",series.Runs.Select(r => (object)new Dictionary<string,object> { {"round",r.Round}, {"folder",Path.GetFileName(RoundFolder(session,r.Round))},
                {"status",r.Status}, {"failure",r.Failure}, {"cause",r.FailureCause}, {"fps_mean",r.Overall != null ? (object)r.Overall.Fps : null} }).ToList()} };
        Files.WriteAtomic(Path.Combine(session,"results.json"),Files.Json.Serialize(doc));
        return series;
    }
    internal static Series ReadSeries(string session) {
        var doc = ReadJson(Path.Combine(session,"results.json"));
        if (doc == null || doc.Get("format") as string != SeriesFormat) return null;
        var series = new Series { Folder = session, Rounds = doc.Get("rounds") is int ? (int)doc["rounds"] : 0 };
        var timing = doc.Get("timing") as Dictionary<string,object>;
        if (timing != null && timing.Get("duration_seconds") != null && !(timing["duration_seconds"] is string)) series.Duration = Convert.ToDouble(timing["duration_seconds"],CultureInfo.InvariantCulture);
        for (int k = 1; k <= MostRuns; k++) {
            var run = ReadJson(Path.Combine(RoundFolder(session,k),"results.json"));
            if (run == null) break;
            series.Runs.Add(ResultOf(run,k,series.Rounds));
        }
        if (series.Rounds < series.Runs.Count) series.Rounds = series.Runs.Count;
        return series.Runs.Count > 0 ? series : null;
    }
    internal static Result ResultOf(Dictionary<string,object> doc,int round,int rounds) {
        Func<object,double?> real = v => v == null || v is bool || v is string ? null : (double?)Convert.ToDouble(v,CultureInfo.InvariantCulture);
        Func<object,Stats> stats = o => {
            var d = o as Dictionary<string,object>;
            if (d == null || !real(d.Get("fps_mean")).HasValue) return null;
            Func<string,double> f = k => real(d.Get(k)) ?? 0;
            return new Stats { Samples = (int)f("samples"), Fps = f("fps_mean"), P50 = f("frametime_p50_ms"), P95 = f("frametime_p95_ms"), P99 = f("frametime_p99_ms"),
                Over100 = (int)f("frames_over_100ms"), Worst = f("worst_frame_ms"), Low1 = f("low_1pct_fps"), Displayed = real(d.Get("displayed_fps")), Generated = real(d.Get("generated_fps")),
                Low01 = real(d.Get("low_0_1pct_fps")), P999 = real(d.Get("frametime_p99_9_ms")),
                DriverCores = real(d.Get("driver_background_cores")), BackgroundCpu = real(d.Get("background_cpu_percent")),
                GpuBusy = Busy.Read(d,"gpu_busy"), CpuBusy = Busy.Read(d,"cpu_busy") };
        };
        var r = new Result { Status = doc.Get("status") as string, Round = round, Rounds = rounds, Overall = stats(doc.Get("summary")),
            Warm = doc.Get("warmup_pass") is bool && (bool)doc["warmup_pass"], FpsOfZones = real(doc.Get("fps_mean_of_zones")), Anchored = true };
        var failure = doc.Get("failure") as Dictionary<string,object>;
        if (failure != null) {
            r.Failure = failure.Get("kind") as string; r.FailureCause = failure.Get("cause") as string; r.FailureDetail = failure.Get("detail") as string;
            r.FailureZone = failure.Get("zone") is int ? (int)failure["zone"] : 0; r.FailurePass = failure.Get("pass") is int ? (int)failure["pass"] : 0;
            r.FailureSeconds = real(failure.Get("seconds")); r.FreezeMs = real(failure.Get("freeze_ms")); r.FreezeAt = real(failure.Get("freeze_at_seconds"));
        }
        var zones = doc.Get("zones") as System.Collections.ArrayList;
        if (zones != null) foreach (var z in zones) { r.Zones.Add(stats(z)); r.Series.Add(null); }
        r.Measured = r.Zones.Count(z => z != null);
        var timing = doc.Get("timing") as Dictionary<string,object>;
        if (timing != null) r.Duration = real(timing.Get("duration_seconds"));
        r.Environment = BenchEnv.FromJson(doc.Get("environment") as Dictionary<string,object>);
        r.CardMemory = BenchMem.FromJson(doc.Get("card_memory") as Dictionary<string,object>);
        if (RunMetrics.Enabled) r.Metrics = RunMetrics.Read(doc.Get("observed") as Dictionary<string,object>);
        return r;
    }
}
}
