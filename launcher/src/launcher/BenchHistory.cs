// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal sealed class BenchRecord {
    internal string Folder, Status, Failure, FailureCause, Launcher;
    internal DateTime At;
    internal bool TooFewIntervals;
    internal double? Fps, P95, P99, Worst, Driver, Background, Low1;
    internal double? Duration, Load, PassTime, Exit;
    internal int? Over100;
    internal bool Warm;
    internal bool? Quiet;
    internal double?[] Zones = new double?[Benchmark.ZoneCount(Benchmark.Builtin)];
    internal string Route;
    internal Dictionary<string,object> Settings;
    internal string Series;
    internal int Round, Rounds;
    internal bool Configs;
    internal BenchEnv Environment;
    internal string Note;
    internal bool PrepIncomplete;
    internal bool Complete { get { return Status == "complete" && Fps.HasValue; } }
    internal string Outcome { get { return Complete ? "complete" : Failure == "crashed" ? "crash" : "interrupted"; } }
    internal string Version { get { return Setting("launcher") ?? Launcher ?? Setting("engine"); } }
    internal string Fingerprint { get { return BenchHistory.Fingerprint(Settings,Warm); } }
    internal string Setting(string key) { object v; return Settings != null && Settings.TryGetValue(key,out v) && v != null ? Convert.ToString(v,CultureInfo.InvariantCulture) : null; }
}

internal static class BenchHistory {
    internal static readonly string[] Compared = { "console", "resolution", "upscaler", "upscaler_mode", "frame_generation", "frame_multiplier", "ray_tracing", "reflex",
        "frame_rate_cap", "pure", "save", "save_sha256", "gpu", "gpu_driver", "zones", "route" };
    internal const double WarmNoise = 1.0, ColdNoise = 3.0;

    internal static string Fingerprint(Dictionary<string,object> settings,bool warm) {
        if (settings == null) return null;
        var sb = new StringBuilder(warm ? "warm" : "cold");
        foreach (var key in Compared) {
            object v; sb.Append('|').Append(key).Append('=');
            if (settings.TryGetValue(key,out v) && v != null) sb.Append(Convert.ToString(v,CultureInfo.InvariantCulture));
        }
        return sb.ToString();
    }
    internal static List<BenchRecord> Load(string runs,int max = 200,bool upgrade = false) {
        var list = new List<BenchRecord>();
        try {
            if (!Directory.Exists(runs)) return list;
            foreach (var dir in Directory.GetDirectories(runs).OrderByDescending(d => Path.GetFileName(d),StringComparer.Ordinal).Take(max)) {
                if (BenchConfigs.IsSession(dir)) {
                    for (int k = 1; k <= BenchConfigs.Most; k++) {
                        string one = BenchConfigs.ConfigFolder(dir,k);
                        if (!Directory.Exists(one)) break;
                        var c = Read(one);
                        if (upgrade && c == null && File.Exists(Path.Combine(one,"scenario.jsonl")))
                            try { var s = BenchConfigs.Read(dir); if (s != null) { Benchmark.Save(one,Benchmark.Compute(one),null,null,BenchConfigs.Block(s,k)); c = Read(one); } }
                            catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is FormatException || e is OverflowException || e is InvalidOperationException || e is ArgumentException)) throw; }
                        if (c != null) list.Add(c);
                    }
                    continue;
                }
                if (Benchmark.IsSeries(dir)) {
                    var saved = Benchmark.ReadJson(Path.Combine(dir,"results.json"));
                    if (upgrade && saved == null && File.Exists(Path.Combine(dir,"scenario.jsonl")))
                        try { if (Benchmark.SaveSeries(dir) != null) saved = Benchmark.ReadJson(Path.Combine(dir,"results.json")); }
                        catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is FormatException || e is OverflowException || e is InvalidOperationException || e is ArgumentException)) throw; }
                    if (saved != null && saved.Get("format") as string == Benchmark.SeriesFormat) {
                        for (int k = 1; k <= Benchmark.MostRuns; k++) { var one = Read(Benchmark.RoundFolder(dir,k)); if (one == null) break; list.Add(one); }
                        continue;
                    }
                }
                var r = Read(dir);
                if (upgrade && (r == null ? File.Exists(Path.Combine(dir,"scenario.jsonl")) : r.Fps.HasValue && !r.Low1.HasValue && !r.TooFewIntervals && File.Exists(Path.Combine(dir,"presents.csv"))))
                    try { Benchmark.Save(dir,Benchmark.Compute(dir),r != null ? r.Launcher : null); r = Read(dir) ?? r; }
                    catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is FormatException || e is OverflowException || e is InvalidOperationException || e is ArgumentException)) throw; }
                if (r != null) list.Add(r);
            }
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException)) throw; }
        return list.OrderByDescending(r => r.At).ToList();
    }
    internal static readonly string[] Shown = { "launcher", "engine", "console", "resolution", "upscaler", "upscaler_mode", "frame_generation", "frame_multiplier",
        "ray_tracing", "reflex", "frame_rate_cap", "pure", "save", "save_sha256", "warmup_pass", "route", "zones", "gpu", "gpu_driver" };
    internal static List<string> AllDifferences(BenchRecord a,BenchRecord b) {
        var order = Shown.ToList(); order.Insert(order.IndexOf("frame_generation") + 1,"frame_generator");
        var keys = order.Where(k => k == "frame_generator" ? !SameGenerator(a,b) : a.Setting(k) != b.Setting(k)).ToList();
        if (a.Warm != b.Warm && !keys.Contains("warmup_pass")) keys.Add("warmup_pass");
        return keys;
    }
    internal static List<BenchRecord> Listed(IEnumerable<BenchRecord> runs,bool hide) {
        return runs.Where(r => !hide || r.Outcome != "interrupted").ToList();
    }
    internal static bool Fills(BenchRecord r,string column) {
        switch (column) {
            case "console": return r.Setting("console") != null;
            case "settings": return r.Setting("upscaler") != null || r.Setting("frame_generation") != null || r.Setting("ray_tracing") != null;
            case "card": return r.Setting("gpu") != null;
            case "fps": return r.Complete;
            case "low1": return r.Complete && r.Low1.HasValue;
            case "over": return r.Complete && r.Over100.HasValue;
            case "duration": return r.Duration.HasValue;
            default: return true;
        }
    }
    internal static bool Shows(IList<BenchRecord> runs,string column) {
        if (column == "card") return runs.Select(r => r.Setting("gpu")).Where(v => v != null).Distinct(StringComparer.OrdinalIgnoreCase).Count() > 1;
        return runs.Any(r => Fills(r,column));
    }
    internal static double[] Ticks(double min,double max,int most = 4) {
        if (Double.IsNaN(min) || Double.IsInfinity(min)) min = 0;
        if (Double.IsNaN(max) || Double.IsInfinity(max)) max = min;
        if (max < min) { double t = min; min = max; max = t; }
        double raw = Math.Max(max - min,1) / Math.Max(1,most);
        double magnitude = Math.Pow(10,Math.Floor(Math.Log10(raw)));
        double[] nice = { 1, 2, 5, 10, 20 };
        int k = 0;
        while (k < nice.Length - 1 && nice[k] * magnitude < raw - 1e-9) k++;
        double step = Math.Max(1,nice[k] * magnitude), lo, hi;
        while (true) {
            lo = Math.Floor(min / step + 1e-9) * step; hi = Math.Ceiling(max / step - 1e-9) * step;
            if (hi - lo < step) hi = lo + step;
            if ((hi - lo) / step <= most + 1 + 1e-9 || k == nice.Length - 1) break;
            step = Math.Max(1,nice[++k] * magnitude);
        }
        var ticks = new List<double>();
        for (int i = 0; lo + i * step <= hi + step / 2; i++) ticks.Add(Math.Round(lo + i * step,6));
        return ticks.ToArray();
    }
    internal static BenchRecord Read(string folder) { return Read(folder,Benchmark.ReadJson,true); }
    internal static BenchRecord Read(string folder,Func<string,Dictionary<string,object>> json,bool note) {
        var doc = json(Path.Combine(folder,"results.json"));
        if (doc == null || (doc.ContainsKey("format") ? doc["format"] as string : null) != "kelvaroq-virage-results") return null;
        var r = new BenchRecord { Folder = folder, Status = doc.ContainsKey("status") ? doc["status"] as string : null, Launcher = doc.ContainsKey("launcher") ? doc["launcher"] as string : null };
        r.Settings = doc.ContainsKey("settings") ? doc["settings"] as Dictionary<string,object> : null;
        r.Warm = doc.ContainsKey("warmup_pass") && doc["warmup_pass"] is bool && (bool)doc["warmup_pass"];
        r.Quiet = doc.ContainsKey("quiet") && doc["quiet"] is bool ? (bool?)(bool)doc["quiet"] : null;
        var failure = doc.ContainsKey("failure") ? doc["failure"] as Dictionary<string,object> : null;
        if (failure != null) { r.Failure = failure.ContainsKey("kind") ? failure["kind"] as string : null; r.FailureCause = failure.ContainsKey("cause") ? failure["cause"] as string : null; }
        var summary = doc.ContainsKey("summary") ? doc["summary"] as Dictionary<string,object> : null;
        if (summary != null) {
            r.Fps = Real(summary,"fps_mean"); r.P95 = Real(summary,"frametime_p95_ms"); r.P99 = Real(summary,"frametime_p99_ms");
            r.Worst = Real(summary,"worst_frame_ms"); r.Driver = Real(summary,"driver_background_cores"); r.Background = Real(summary,"background_cpu_percent");
            var over = Real(summary,"frames_over_100ms"); r.Over100 = over.HasValue ? (int?)(int)over.Value : null;
            r.TooFewIntervals = RunMetrics.Enabled && Real(summary,"samples") < 100;
            r.Low1 = r.TooFewIntervals ? null : Real(summary,"low_1pct_fps");
        }
        var timing = doc.ContainsKey("timing") ? doc["timing"] as Dictionary<string,object> : null;
        r.Duration = Real(timing,"duration_seconds"); r.Load = Real(timing,"load_seconds"); r.PassTime = Real(timing,"pass_seconds"); r.Exit = Real(timing,"exit_seconds");
        var zones = doc.ContainsKey("zones") ? doc["zones"] as ArrayList : null;
        if (zones != null && zones.Count > r.Zones.Length) r.Zones = new double?[Math.Min(Benchmark.MostZones,zones.Count)];
        if (zones != null) for (int i = 0; i < zones.Count && i < r.Zones.Length; i++) r.Zones[i] = Real(zones[i] as Dictionary<string,object>,"fps_mean");
        r.Route = doc.Get("route") as string;
        r.Environment = BenchEnv.FromJson(doc.Get("environment") as Dictionary<string,object>);
        r.Note = note ? RunNote.Read(RunNote.Home(folder)) : null;
        r.PrepIncomplete = BenchPrepMark.Read(RunNote.Home(folder),json);
        var series = doc.ContainsKey("series") ? doc["series"] as Dictionary<string,object> : null;
        if (series != null && series.Get("id") is string && series.Get("round") is int && (int)series["round"] >= 1) {
            r.Series = (string)series["id"]; r.Round = (int)series["round"]; r.Rounds = series.Get("rounds") is int ? Math.Max(r.Round,(int)series["rounds"]) : r.Round;
        }
        var compared = doc.Get("comparison") as Dictionary<string,object>;
        if (compared != null && compared.Get("id") is string && compared.Get("config") is int && (int)compared["config"] >= 1) {
            r.Configs = true; r.Series = (string)compared["id"]; r.Round = (int)compared["config"];
            r.Rounds = compared.Get("configs") is int ? Math.Max(r.Round,(int)compared["configs"]) : r.Round;
        }
        DateTime at;
        string started = doc.Get("started_utc") as string ?? r.Setting("started_utc");
        if (started != null && DateTime.TryParse(started,CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out at)) r.At = at;
        else if (DateTime.TryParseExact(Path.GetFileName(folder),"yyyyMMdd-HHmmss",CultureInfo.InvariantCulture,DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal,out at)) r.At = at;
        else if (note) r.At = File.GetLastWriteTimeUtc(Path.Combine(folder,"results.json"));
        if (r.Round > 0 && !(doc.Get("started_utc") is string)) r.At = r.At.AddSeconds(r.Round);
        return r;
    }
    static double? Real(Dictionary<string,object> d,string key) {
        object v;
        if (d == null || !d.TryGetValue(key,out v) || v == null) return null;
        try { double x = Convert.ToDouble(v,CultureInfo.InvariantCulture); return Double.IsNaN(x) || Double.IsInfinity(x) ? null : (double?)x; }
        catch (FormatException) { return null; } catch (InvalidCastException) { return null; }
    }
    internal static Benchmark.Timing Timing(List<BenchRecord> all) {
        var t = new Benchmark.Timing();
        Func<Func<BenchRecord,double?>,double,double?> median = (of,most) => {
            var v = all.OrderByDescending(r => r.At).Select(of).Where(x => x.HasValue && x.Value > 0 && x.Value < most).Select(x => x.Value).Take(5).OrderBy(x => x).ToList();
            return v.Count == 0 ? null : (double?)v[v.Count / 2];
        };
        var load = median(r => r.Load,1800); var pass = median(r => r.PassTime,300); var exit = median(r => r.Exit,Benchmark.ExitGraceSeconds + 5);
        if (load.HasValue) t.Load = load.Value;
        if (pass.HasValue) t.Pass = pass.Value;
        if (exit.HasValue) t.Exit = exit.Value;
        t.Runs = all.Count(r => r.Load.HasValue || r.PassTime.HasValue);
        return t;
    }
    internal static List<BenchRecord> Comparable(List<BenchRecord> all,BenchRecord current) {
        if (current == null || current.Fingerprint == null) return new List<BenchRecord>();
        return all.Where(r => r.Complete && r.Folder != current.Folder && r.At < current.At && r.Fingerprint == current.Fingerprint && SameGenerator(r,current))
            .OrderByDescending(r => r.At).ToList();
    }
    internal static bool SameGenerator(BenchRecord a,BenchRecord b) {
        string x = a.Setting("frame_generator"), y = b.Setting("frame_generator");
        return x == null || y == null || x == y;
    }
    internal static BenchRecord LastComplete(List<BenchRecord> all,BenchRecord current) {
        return all.Where(r => r.Complete && r.Settings != null && r.Folder != current.Folder && r.At < current.At).OrderByDescending(r => r.At).FirstOrDefault();
    }
    internal static List<string> Differences(BenchRecord a,BenchRecord b) {
        var keys = Compared.Where(k => a.Setting(k) != b.Setting(k)).ToList();
        if (!SameGenerator(a,b)) keys.Add("frame_generator");
        if (a.Warm != b.Warm) keys.Insert(0,"warmup");
        return keys;
    }
    internal static double Change(double before,double now) { return before > 0 ? (now - before) / before * 100 : 0; }
    internal static double? Spread(IEnumerable<BenchRecord> runs) {
        var fps = runs.Where(r => r.Fps.HasValue).Select(r => r.Fps.Value).Take(3).ToList();
        if (fps.Count < 2) return null;
        return (fps.Max() - fps.Min()) / fps.Average() * 100;
    }
    internal static string Csv(List<BenchRecord> runs) {
        Func<double?,string> f = v => v.HasValue ? v.Value.ToString("0.###",CultureInfo.InvariantCulture) : "";
        Func<string,string> q = s => s == null ? "" : s.Contains(",") || s.Contains("\"") ? "\"" + s.Replace("\"","\"\"") + "\"" : s;
        int zones = Math.Max(Benchmark.ZoneCount(Benchmark.Builtin),runs.Select(r => r.Zones.Length).DefaultIfEmpty(0).Max());
        bool withZone = runs.Any(r => Benchmark.SelectedZone(r.Settings) > 0);
        var sb = new StringBuilder("started_utc,status,failure,launcher,engine,console,resolution,upscaler,upscaler_mode,frame_generation,ray_tracing,pure,save,warmup_pass,quiet,fps_mean,p95_ms,p99_ms,frames_over_100ms,worst_frame_ms,driver_background_cores,background_cpu_percent,"
            + String.Concat(Enumerable.Range(1,zones).Select(z => "zone" + z.ToString(CultureInfo.InvariantCulture) + "_fps,")) + "folder,series,run,route" + (withZone ? ",selected_zone" : "") + "\n");
        foreach (var r in runs) {
            sb.Append(r.At.ToString("yyyy-MM-ddTHH:mm:ssZ",CultureInfo.InvariantCulture)).Append(',').Append(q(r.Status)).Append(',').Append(q(r.Failure == "plugin" ? r.FailureCause : r.Failure)).Append(',')
              .Append(q(r.Launcher)).Append(',').Append(q(r.Setting("engine"))).Append(',').Append(q(r.Setting("console"))).Append(',').Append(q(r.Setting("resolution"))).Append(',')
              .Append(q(r.Setting("upscaler"))).Append(',').Append(q(r.Setting("upscaler_mode"))).Append(',').Append(q(r.Setting("frame_generation"))).Append(',')
              .Append(q(r.Setting("ray_tracing"))).Append(',').Append(q(r.Setting("pure"))).Append(',').Append(q(r.Setting("save"))).Append(',').Append(r.Warm ? "1" : "0").Append(',')
              .Append(r.Quiet.HasValue ? (r.Quiet.Value ? "1" : "0") : "").Append(',').Append(f(r.Fps)).Append(',').Append(f(r.P95)).Append(',').Append(f(r.P99)).Append(',')
              .Append(r.Over100.HasValue ? r.Over100.Value.ToString(CultureInfo.InvariantCulture) : "").Append(',').Append(f(r.Worst)).Append(',').Append(f(r.Driver)).Append(',').Append(f(r.Background));
            for (int z = 0; z < zones; z++) sb.Append(',').Append(z < r.Zones.Length ? f(r.Zones[z]) : "");
            sb.Append(',').Append(q(r.Series != null ? r.Series + "/" + Path.GetFileName(r.Folder) : Path.GetFileName(r.Folder))).Append(',').Append(q(r.Series)).Append(',')
              .Append(r.Round > 0 ? r.Round.ToString(CultureInfo.InvariantCulture) + "/" + r.Rounds.ToString(CultureInfo.InvariantCulture) : "").Append(',')
              .Append(q(r.Route ?? Benchmark.BuiltinRoute));
            if (withZone) sb.Append(',').Append(q(r.Setting("selected_zone")));
            sb.Append('\n');
        }
        return sb.ToString();
    }
    internal static string SaveDigest(string folder) {
        try {
            if (!Directory.Exists(folder)) return null;
            using (var sha = System.Security.Cryptography.SHA256.Create()) {
                var lines = new StringBuilder();
                foreach (var file in Directory.GetFiles(folder,"*",SearchOption.AllDirectories).OrderBy(p => p,StringComparer.Ordinal)) {
                    string rel = file.Substring(folder.Length).TrimStart('\\','/').Replace('\\','/');
                    if (rel.IndexOf("SettingsProfileSettings~",StringComparison.OrdinalIgnoreCase) >= 0) continue;
                    using (var s = File.OpenRead(file)) lines.Append(BitConverter.ToString(sha.ComputeHash(s)).Replace("-","").ToLowerInvariant()).Append(' ').Append(rel).Append('\n');
                }
                return BitConverter.ToString(sha.ComputeHash(Encoding.UTF8.GetBytes(lines.ToString()))).Replace("-","").ToLowerInvariant();
            }
        } catch (Exception e) { if (e is IOException || e is UnauthorizedAccessException) return null; throw; }
    }
}
}
