// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class CliResults {
    internal static readonly string[] RunKeys = {"id","kind","parent","at","status","fps","low1","over100","worst","zones","route","marks","game","folder"};
    internal static readonly string[] ZoneKeys = {"zone","fps","low1","over100","worst"};
    internal static readonly string[] MarkKeys = {"origin","automated","sweep","step","job_id","throwaway","first_after_prep","prep_incomplete","driver_busy","pc_busy","env_overrides","sendable"};
    internal static readonly string[] FramesKeys = {"event","schema","command","id","zone","step_ms","slices","histogram","stutters","clocks","probe","frames","offset","next_offset"};
    internal static readonly string[] CompareKeys = {"event","schema","command","a","b","comparable","differences","noise_pct","fps_pct","low1_pct","over100_delta","verdict","reason"};
    internal static readonly string[] SessionKeys = {"id","at","game","minutes","fps","low1","over100","vram_peak_mb"};
    internal const string MarksFile = "cli-marks.json";

    internal static int Results(Cli.Request r,string home) {
        switch (r.Sub) {
            case "show": return Show(r,home);
            case "compare": return Compare(r,home);
            case "frames": return Frames(r,home);
            case "csv": return Csv(r,home);
            default: return List(r,home);
        }
    }

    internal static List<Dictionary<string,object>> All(string home,int most) {
        var list = new List<Dictionary<string,object>>();
        Func<string,Dictionary<string,object>> json = f => Confined.ReadJson(home,f,AgentStore.MostResults);
        foreach (var dir in Confined.Entries(home,Benchmark.Runs(home),"*",true).OrderByDescending(d => Path.GetFileName(d),StringComparer.Ordinal)) {
            if (list.Count >= most) break;
            string id = AgentStore.IdOf(home,dir), reason;
            if (id == null || id.Contains("/") || Confined.Folder(home,dir,out reason) == null) continue;
            if (id.StartsWith("sweep:",StringComparison.Ordinal)) {
                var doc = json(Path.Combine(dir,CliBench.SweepFile)) ?? json(Path.Combine(dir,MatrixFile));
                var result = doc.Get("result") as Dictionary<string,object>;
                list.Add(new Dictionary<string,object> { {"id",id}, {"kind","sweep"}, {"parent",null}, {"at",doc.Get("started_utc")}, {"status",result.Get("status") ?? "running"},
                    {"fps",null}, {"low1",null}, {"over100",null}, {"worst",null}, {"zones",null}, {"route",null}, {"marks",Marks(home,dir)}, {"game",result.Get("game")}, {"folder",AgentStore.Masked(home,dir)} });
                foreach (var step in Steps(home,dir,"step-")) {
                    if (list.Count >= most) break;
                    var one = Row(home,step,id); if (one != null) list.Add(one);
                }
                continue;
            }
            var subs = Steps(home,dir,"run-").Concat(Steps(home,dir,"config-")).ToList();
            if (subs.Count > 0 && (!Confined.FileExists(home,Path.Combine(dir,"results.json")) || Benchmark.IsSeries(dir,json))) {
                foreach (var sub in subs) {
                    if (list.Count >= most) break;
                    var one = Row(home,sub,id); if (one != null) list.Add(one);
                }
                continue;
            }
            var row = Row(home,dir,null);
            if (row != null) list.Add(row);
        }
        return list;
    }
    static List<string> Steps(string home,string dir,string kind) {
        return Confined.Entries(home,dir,kind + "*",true).Select(d => Path.GetFileName(d)).Where(AgentStore.IsStep)
            .OrderBy(n => Int32.Parse(n.Substring(kind.Length),CultureInfo.InvariantCulture)).Select(n => Path.Combine(dir,n)).ToList();
    }
    internal const string MatrixFile = "matrix.json";
    static Dictionary<string,object> Row(string home,string folder,string parent) {
        string reason;
        if (Confined.Folder(home,folder,out reason) == null) return null;
        var rec = BenchHistory.Read(folder,f => Confined.ReadJson(home,f,AgentStore.MostResults),false);
        if (rec == null) return null;
        var doc = Confined.ReadJson(home,Path.Combine(folder,"results.json"),AgentStore.MostResults);
        var settings = doc.Get("settings") as Dictionary<string,object>;
        return new Dictionary<string,object> { {"id",AgentStore.IdOf(home,folder)}, {"kind",parent == null ? "run" : "step"}, {"parent",parent},
            {"at",rec.At.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'",CultureInfo.InvariantCulture)}, {"status",rec.Status}, {"fps",Round(rec.Fps)}, {"low1",Round(rec.Low1)},
            {"over100",rec.Over100}, {"worst",Round(rec.Worst)}, {"zones",Zones(doc)}, {"route",rec.Route}, {"marks",Marks(home,folder)}, {"game",settings.Get("game") as string},
            {"folder",AgentStore.Masked(home,folder)} };
    }
    static List<object> Zones(Dictionary<string,object> results) {
        var zones = results.Get("zones") as ArrayList;
        if (zones == null) return null;
        var list = new List<object>();
        for (int i = 0; i < zones.Count; i++) {
            var z = zones[i] as Dictionary<string,object>;
            if (z == null || Real(z.Get("fps_mean")) == null) continue;
            list.Add(new Dictionary<string,object> { {"zone",i + 1}, {"fps",Round(Real(z.Get("fps_mean")))}, {"low1",Round(Real(z.Get("low_1pct_fps")))},
                {"over100",Real(z.Get("frames_over_100ms")).HasValue ? (object)(int)Real(z.Get("frames_over_100ms")).Value : null}, {"worst",Round(Real(z.Get("worst_frame_ms")))} });
        }
        return list;
    }
    internal static double? Real(object v) {
        if (v is int || v is long || v is decimal || v is double) { double d = Convert.ToDouble(v,CultureInfo.InvariantCulture); return Double.IsNaN(d) || Double.IsInfinity(d) ? (double?)null : d; }
        return null;
    }
    static object Round(double? v) { return v.HasValue ? (object)Math.Round(v.Value,2) : null; }
    internal static Dictionary<string,object> Marks(string folder) { return Marks(HomeOf(folder),folder); }
    static string HomeOf(string folder) {
        if (!Confined.Plain(folder ?? "")) return null;
        string whole = Confined.Whole(folder);
        foreach (string above in new[]{"benchmarks",MeasuredSession.Folder}) {
            int at = whole.LastIndexOf("\\" + above + "\\",StringComparison.OrdinalIgnoreCase);
            if (at > 2) return whole.Substring(0,at);
        }
        return null;
    }
    internal static Dictionary<string,object> Marks(string home,string folder) {
        var m = (home != null ? Confined.ReadJson(home,Path.Combine(folder,MarksFile),64 * 1024) : null) ?? new Dictionary<string,object>();
        var parent = Path.GetDirectoryName(folder);
        var up = m.Count == 0 && parent != null && home != null ? Confined.ReadJson(home,Path.Combine(parent,MarksFile),64 * 1024) : null;
        if (up != null) m = up;
        var d = new Dictionary<string,object>();
        foreach (var k in MarkKeys) d[k] = m.Get(k);
        if (d["origin"] == null) { d["origin"] = home != null && (Confined.FileExists(home,Path.Combine(folder,CliBench.SweepFile)) || Confined.FileExists(home,Path.Combine(parent ?? folder,CliBench.SweepFile))) ? "cli" : "window"; }
        if (d["automated"] == null) d["automated"] = (string)d["origin"] != "window";
        if (d["prep_incomplete"] == null) d["prep_incomplete"] = home != null && BenchPrepMark.Read(RunNote.Home(folder),f => Confined.ReadJson(home,f,64 * 1024));
        if (d["sendable"] == null) d["sendable"] = !(bool)d["automated"];
        return d;
    }
    internal static Dictionary<string,object> Origin(string folder) {
        var m = Marks(folder);
        return new Dictionary<string,object> { {"kind",m["origin"]}, {"automated",m["automated"]}, {"sweep",m["sweep"]}, {"step",m["step"]}, {"job_id",m["job_id"]},
            {"throwaway",m["throwaway"]}, {"first_after_prep",m["first_after_prep"]} };
    }
    internal static void WriteMarks(string home,string folder,Dictionary<string,object> marks) {
        Confined.WriteText(home,Path.Combine(folder,MarksFile),Files.Json.Serialize(marks));
    }
    static int List(Cli.Request r,string home) {
        int most = r.Limit > 0 ? r.Limit : 50;
        var list = All(home,most);
        foreach (var row in list)
            Cli.Say("run",row,row["id"] + "  " + row["status"] + (row["fps"] != null ? "  " + row["fps"] + " fps, 1% low " + row["low1"] + ", " + row["over100"] + " over 100 ms" : "")
                + "  [" + ((Dictionary<string,object>)row["marks"])["origin"] + "]");
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","results"}, {"runs",list.Count} },list.Count == 0 ? "No result yet." : list.Count + " result(s).");
        return Cli.Ok;
    }

    static int Show(Cli.Request r,string home) {
        string reason;
        var run = AgentStore.Resolve(home,r.Words[0],out reason);
        if (run == null) return Refuse(reason,r.Words[0]);
        bool full = r.Detail == "full";
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","results"}, {"id",run.Id}, {"kind",run.Kind}, {"parent",run.Parent} };
        try {
            if (run.Kind == "sweep") {
                var doc = Confined.ReadJson(home,Path.Combine(run.Folder,CliBench.SweepFile),AgentStore.MostResults) ?? Confined.ReadJson(home,Path.Combine(run.Folder,MatrixFile),AgentStore.MostResults);
                if (doc == null) return Cli.Fail(Cli.Failed,"not_found","no sweep.json in " + run.Id);
                said["sweep"] = Masked(home,doc);
                said["marks"] = Marks(home,run.Folder);
            } else {
                var results = Confined.ReadJson(home,Path.Combine(run.Folder,"results.json"),AgentStore.MostResults);
                if (results == null) return Cli.Fail(Cli.Failed,"not_found","no results.json in " + run.Id + " (the run left no figures)");
                said["results"] = Masked(home,full ? results : Summary(results));
                said["settings_applied"] = Masked(home,Confined.ReadJson(home,Path.Combine(run.Folder,Benchmark.SettingsFile),AgentStore.MostResults));
                said["marks"] = Marks(home,run.Folder);
                said["pipelines"] = Pipelines(home,run.Folder,full);
                var shots = CliShots.Of(home,run.Folder);
                said["shots"] = shots != null ? shots.Count : 0;
                said["files"] = Confined.Entries(home,run.Folder,"*",false).Select(f => (object)Path.GetFileName(f)).OrderBy(x => x).ToList();
            }
        } catch (InvalidDataException e) { return Cli.Fail(Cli.Refused,"too_large",e.Message); }
        Cli.Say("result",said,run.Id + " (" + run.Kind + ")" + Environment.NewLine + Files.Json.Serialize(said));
        return Cli.Ok;
    }
    static Dictionary<string,object> Summary(Dictionary<string,object> results) {
        var d = new Dictionary<string,object>();
        foreach (var k in new[]{"format","version","route","track","launcher","status","failure","warmup_pass","quiet","timing","summary","fps_mean_of_zones","zones","series","comparison","environment","origin"})
            if (results.ContainsKey(k)) d[k] = results[k];
        var settings = results.Get("settings") as Dictionary<string,object>;
        if (settings != null) d["settings"] = settings;
        return d;
    }
    static Dictionary<string,object> Pipelines(string home,string folder,bool full) {
        string file = Path.Combine(folder,BenchPipelines.FileName);
        if (!Confined.FileExists(home,file)) return null;
        int n = 0; var kept = new List<object>();
        foreach (string line in Confined.ReadLines(home,file)) {
            n++;
            if (full && kept.Count < 200) {
                try { kept.Add(Files.Json.Deserialize<Dictionary<string,object>>(line)); }
                catch (Exception e) { if (!(e is ArgumentException || e is InvalidOperationException)) throw; kept.Add(AgentStore.Bounded(line)); }
            }
        }
        var d = new Dictionary<string,object> { {"lines",n} };
        if (full) d["first"] = kept;
        return d;
    }
    internal static object Masked(string home,object v) {
        var d = v as Dictionary<string,object>;
        if (d != null) { var m = new Dictionary<string,object>(); foreach (var p in d) m[p.Key] = Masked(home,p.Value); return m; }
        var s = v as string;
        if (s != null) return s.Contains(":\\") || s.StartsWith("\\\\",StringComparison.Ordinal) ? AgentStore.Masked(home,s) : AgentStore.Bounded(s);
        var list = v as ArrayList;
        if (list != null) return list.Cast<object>().Select(x => Masked(home,x)).ToList();
        return v;
    }
    static int Refuse(string reason,string id) {
        if (reason == "not_found") return Cli.Fail(Cli.NoGame,"not_found","no such run: " + id + " (see \"results list\")");
        if (reason == "outside_root") return Cli.Fail(Cli.Refused,"outside_root",id + ": outside the Kelvaroq folder");
        return Cli.Fail(Cli.Usage,"bad_id","not a run's id: " + id + " (run:<folder>, sweep:<folder>, sweep:<folder>/step-<n>)");
    }

    static int Compare(Cli.Request r,string home) {
        string reason;
        var a = AgentStore.Resolve(home,r.Words[0],out reason); if (a == null) return Refuse(reason,r.Words[0]);
        var b = AgentStore.Resolve(home,r.Words[1],out reason); if (b == null) return Refuse(reason,r.Words[1]);
        var ra = Confined.ReadJson(home,Path.Combine(a.Folder,"results.json"),AgentStore.MostResults);
        var rb = Confined.ReadJson(home,Path.Combine(b.Folder,"results.json"),AgentStore.MostResults);
        if (ra == null || rb == null) return Cli.Fail(Cli.Failed,"not_found","a run without figures: " + (ra == null ? a.Id : b.Id));
        Func<string,Dictionary<string,object>> json = f => Confined.ReadJson(home,f,AgentStore.MostResults);
        var ka = BenchHistory.Read(a.Folder,json,false); var kb = BenchHistory.Read(b.Folder,json,false);
        string keyA = CliMatrix.Comparable(ra), keyB = CliMatrix.Comparable(rb);
        var diff = BenchHistory.AllDifferences(ka,kb);
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","results"}, {"a",a.Id}, {"b",b.Id}, {"comparable",keyA == keyB}, {"differences",diff.Cast<object>().ToList()} };
        if (keyA != keyB) {
            var fields = CliMatrix.ComparedFields.Where(f => Field(ra,f) != Field(rb,f)).ToList();
            Cli.Error("not comparable: " + String.Join(", ",fields) + " differ (another route, save, version, driver, console or output); compare runs of one bench",
                "not_comparable");
            return Cli.Refused;
        }
        if (!ka.Complete || !kb.Complete) return Cli.Fail(Cli.Failed,"not_found","a run did not complete: " + (!ka.Complete ? a.Id : b.Id));
        double noise = ka.Warm && kb.Warm ? BenchHistory.WarmNoise : BenchHistory.ColdNoise;
        double fps = (kb.Fps.Value - ka.Fps.Value) / ka.Fps.Value * 100;
        double? low = ka.Low1.HasValue && kb.Low1.HasValue && ka.Low1.Value > 0 ? (kb.Low1.Value - ka.Low1.Value) / ka.Low1.Value * 100 : (double?)null;
        int? over = ka.Over100.HasValue && kb.Over100.HasValue ? kb.Over100.Value - ka.Over100.Value : (int?)null;
        bool beyond = Math.Abs(fps) > noise || (low.HasValue && Math.Abs(low.Value) > noise * 2);
        said["noise_pct"] = noise; said["fps_pct"] = Math.Round(fps,2); said["low1_pct"] = low.HasValue ? (object)Math.Round(low.Value,2) : null; said["over100_delta"] = over;
        said["verdict"] = beyond ? CliBench.Effect : CliBench.NoEffect;
        said["reason"] = beyond ? null : "the change stays within the known spread of two identical runs (" + noise + " %): measure the noise with a sweep's references to tell less";
        Cli.Say("result",said,b.Id + " against " + a.Id + ": " + fps.ToString("+0.0;-0.0;0.0",CultureInfo.InvariantCulture) + " % fps" + (beyond ? "" : " (within the noise, " + noise + " %)")
            + (diff.Count > 0 ? "; they differ by " + String.Join(", ",diff) : ""));
        return Cli.Ok;
    }
    static string Field(Dictionary<string,object> results,string f) {
        var settings = results.Get("settings") as Dictionary<string,object>;
        return Convert.ToString(settings.Get(f) ?? results.Get(f),CultureInfo.InvariantCulture);
    }

    internal const int MostCsvLines = 1000, MostCsvLine = 4096;
    static int Csv(Cli.Request r,string home) {
        string reason;
        var run = AgentStore.Resolve(home,r.Words[0],out reason);
        if (run == null) return Refuse(reason,r.Words[0]);
        string file = Path.Combine(run.Folder,"frames.csv");
        if (!Confined.FileExists(home,file)) return Cli.Fail(Cli.Failed,"not_found","no frames.csv in " + run.Id);
        int limit = r.Limit > 0 ? Math.Min(r.Limit,MostCsvLines) : MostCsvLines;
        string header = null;
        var lines = new List<object>();
        int index = 0;
        bool more = false;
        foreach (string line in Confined.ReadLines(home,file,MostCsvLine)) {
            if (header == null) { header = line; continue; }
            if (index++ < r.Offset) continue;
            if (lines.Count >= limit) { more = true; break; }
            lines.Add(line);
        }
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","results"}, {"id",run.Id}, {"header",header}, {"lines",lines}, {"offset",r.Offset},
            {"next",more ? (object)(r.Offset + lines.Count) : null} };
        Cli.Say("result",said,(header ?? "") + Environment.NewLine + String.Join(Environment.NewLine,lines.Cast<string>()));
        return Cli.Ok;
    }
    internal static readonly double[] Bins = {8.33,11.11,16.67,22.22,33.33,50,66.67,100,200};
    static int Frames(Cli.Request r,string home) {
        string reason;
        var run = AgentStore.Resolve(home,r.Words[0],out reason);
        if (run == null) return Refuse(reason,r.Words[0]);
        string file = Path.Combine(run.Folder,"frames.csv");
        if (!Confined.FileExists(home,file)) return Cli.Fail(Cli.Failed,"not_found","no frames.csv in " + run.Id + " (a run of this launcher writes it with its results)");
        Func<string,Dictionary<string,object>> json = f => Confined.ReadJson(home,f,AgentStore.MostResults);
        var plan = Benchmark.ReadPlan(run.Folder,json) ?? (run.Parent != null ? Benchmark.ReadPlan(Path.GetDirectoryName(run.Folder),json) : null);
        Func<int,int> zoneOf = pass => { var p = plan != null ? Benchmark.PassOf(plan,pass) : null; return p != null ? p.Zone : 0; };
        var slices = new SortedDictionary<long,double[]>();
        var histogram = new int[Bins.Length + 1];
        var stutters = new List<object>();
        var page = new List<object>();
        double first = Double.NaN, originNs = Double.NaN;
        int n = 0, line = 0;
        foreach (string text in Confined.ReadLines(home,file)) {
            if (line++ == 0) continue;
            var c = text.Split(',');
            double at, ms; long ticks, hz; int pass;
            if (c.Length < 8 || !Double.TryParse(c[0],NumberStyles.Float,CultureInfo.InvariantCulture,out at)) continue;
            if (Double.IsNaN(originNs) && Int64.TryParse(c[1],out ticks) && Int64.TryParse(c[2],out hz) && hz > 0) originNs = (double)ticks * 1e9 / hz - at * 1e9;
            if (!Int32.TryParse(c[5],out pass)) pass = 0;
            int zone = zoneOf(pass);
            if (r.Zone.HasValue && zone != r.Zone.Value) continue;
            if (c[7].Trim() == "1" || !Double.TryParse(c[4],NumberStyles.Float,CultureInfo.InvariantCulture,out ms)) continue;
            if (Double.IsNaN(first)) first = at;
            n++;
            if (r.Limit > 0 && n > r.Offset && page.Count < r.Limit)
                page.Add(new Dictionary<string,object> { {"t",Math.Round(at,4)}, {"ms",ms}, {"pass",pass}, {"zone",zone}, {"phase",c[6]} });
            long key = (long)Math.Floor(at * 1000 / r.StepMs);
            double[] s;
            if (!slices.TryGetValue(key,out s)) slices[key] = s = new[]{ Double.MaxValue, 0, 0, 0 };
            s[0] = Math.Min(s[0],ms); s[1] += ms; s[2] = Math.Max(s[2],ms); s[3]++;
            int bin = 0; while (bin < Bins.Length && ms > Bins[bin]) bin++;
            histogram[bin]++;
            if (ms > 50 && stutters.Count < 2000)
                stutters.Add(new Dictionary<string,object> { {"t",Math.Round(at,3)}, {"ms",Math.Round(ms,1)}, {"over",ms > 100 ? 100 : 50}, {"zone",zone}, {"pass",pass}, {"phase",c[6]} });
        }
        if (n == 0) return Cli.Fail(Cli.Failed,"not_found","no frame measured in " + run.Id + (r.Zone.HasValue ? " for zone " + r.Zone : ""));
        var sliced = slices.Select(p => (object)new Dictionary<string,object> { {"t",Math.Round(p.Key * r.StepMs / 1000.0,3)}, {"min",Math.Round(p.Value[0],2)},
            {"mean",Math.Round(p.Value[1] / p.Value[3],2)}, {"max",Math.Round(p.Value[2],2)}, {"frames",(int)p.Value[3]} }).Take(3000).ToList();
        var bins = new List<object>();
        for (int i = 0; i <= Bins.Length; i++)
            bins.Add(new Dictionary<string,object> { {"up_to_ms",i < Bins.Length ? (object)Bins[i] : null}, {"frames",histogram[i]} });
        var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","results"}, {"id",run.Id}, {"zone",r.Zone}, {"step_ms",r.StepMs}, {"slices",sliced},
            {"histogram",bins}, {"stutters",stutters}, {"clocks",Aligned(home,Path.Combine(run.Folder,BenchEnvironment.ClocksFile),originNs)},
            {"probe",Aligned(home,Path.Combine(run.Folder,Benchmark.ProbeFile),originNs)}, {"frames",r.Limit > 0 ? page : null}, {"offset",r.Offset},
            {"next_offset",r.Limit > 0 && n > r.Offset + page.Count ? (object)(r.Offset + page.Count) : null} };
        Cli.Say("result",said,run.Id + ": " + n + " frames, " + stutters.Count + " over 50 ms (" + stutters.Cast<Dictionary<string,object>>().Count(s => (int)s["over"] == 100) + " over 100 ms), "
            + sliced.Count + " slices of " + r.StepMs + " ms");
        return Cli.Ok;
    }
    static List<object> Aligned(string home,string file,double originNs) {
        if (!Confined.FileExists(home,file)) return null;
        var rows = new List<object>(); string[] head = null;
        foreach (string text in Confined.ReadLines(home,file)) {
            var c = text.Split(',');
            if (head == null) { head = c.Select(x => x.Trim()).ToArray(); continue; }
            double ns;
            if (c.Length != head.Length || !Double.TryParse(c[0],NumberStyles.Float,CultureInfo.InvariantCulture,out ns)) continue;
            var d = new Dictionary<string,object> { {"t",Double.IsNaN(originNs) ? null : (object)Math.Round((ns - originNs) / 1e9,3)} };
            for (int i = 1; i < head.Length; i++) { double v; d[head[i]] = Double.TryParse(c[i],NumberStyles.Float,CultureInfo.InvariantCulture,out v) ? (object)v : null; }
            rows.Add(d);
            if (rows.Count >= 2000) break;
        }
        return rows;
    }

    internal static int Sessions(Cli.Request r,string home) {
        string root = Path.Combine(home,MeasuredSession.Folder);
        if (r.Sub == "show") {
            string reason;
            string folder = AgentStore.Session(home,r.Words[0],out reason);
            if (folder == null) return reason == "not_found" ? Cli.Fail(Cli.NoGame,"not_found","no such session: " + r.Words[0]) : Cli.Fail(Cli.Usage,reason,"not a session's id: " + r.Words[0]);
            Dictionary<string,object> doc;
            try { doc = Confined.ReadJson(home,Path.Combine(folder,MeasuredSession.ResultsFile),AgentStore.MostResults); }
            catch (InvalidDataException e) { return Cli.Fail(Cli.Refused,"too_large",e.Message); }
            var said = new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","sessions"}, {"id","session:" + Path.GetFileName(folder)}, {"results",Masked(home,doc)},
                {"files",Confined.Entries(home,folder,"*",false).Select(f => (object)Path.GetFileName(f)).OrderBy(x => x).ToList()} };
            Cli.Say("result",said,Files.Json.Serialize(said));
            return Cli.Ok;
        }
        int count = 0;
        foreach (var dir in Confined.Entries(home,root,"*",true).OrderByDescending(d => Path.GetFileName(d),StringComparer.Ordinal).Take(r.Limit > 0 ? r.Limit : 50)) {
                string reason;
                if (Confined.Folder(home,dir,out reason) == null) continue;
                var doc = Confined.ReadJson(home,Path.Combine(dir,MeasuredSession.ResultsFile),AgentStore.MostResults);
                var overall = doc.Get("overall") as Dictionary<string,object> ?? doc.Get("summary") as Dictionary<string,object>;
                var row = new Dictionary<string,object> { {"id","session:" + Path.GetFileName(dir)}, {"at",doc.Get("started_utc") ?? doc.Get("started")}, {"game",doc.Get("game")},
                    {"minutes",doc.Get("measured_minutes") ?? doc.Get("minutes")}, {"fps",overall.Get("fps") ?? overall.Get("fps_mean")}, {"low1",overall.Get("low1") ?? overall.Get("low_1pct_fps")},
                    {"over100",overall.Get("over100") ?? overall.Get("frames_over_100ms")}, {"vram_peak_mb",doc.Get("vram_peak_mb")} };
                count++;
                Cli.Say("session",row,row["id"] + "  " + (row["game"] ?? "") + (row["fps"] != null ? "  " + row["fps"] + " fps" : ""));
            }
        Cli.Say("result",new Dictionary<string,object> { {"schema",Cli.Schema}, {"command","sessions"}, {"sessions",count} },count == 0 ? "No measured session." : count + " session(s).");
        return Cli.Ok;
    }
}
}
