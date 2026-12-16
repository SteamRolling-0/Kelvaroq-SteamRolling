// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using Doc = System.Collections.Generic.Dictionary<string,object>;

namespace Kelvaroq {
internal sealed class RunMetrics {
    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_OVERLAY_METRICS"); } }
    internal readonly Doc Values = new Doc();
    internal string Bound { get { return Values.Get("limited_by") as string ?? "unknown"; } }
    internal int? Value(string key) { return Values.Get(key) as int?; }

    internal static double? Low01(List<double> sorted) {
        if (sorted == null || sorted.Count < 1000) return null;
        int n = (sorted.Count + 999) / 1000;
        double total = sorted.Skip(sorted.Count - n).Sum();
        return total > 0 ? (double?)(1000.0 * n / total) : null;
    }

    internal void Sample(List<string> names,string[] cells,int budget) {
        Func<string,int?> mb = key => {
            int at = names.IndexOf(key), n;
            return at >= 0 && at < cells.Length && Int32.TryParse(cells[at],NumberStyles.None,CultureInfo.InvariantCulture,out n)
                && n <= BenchMem.MostCommit ? (int?)n : null;
        };
        var used = mb("card_used_mb");
        if (used > (Value("used_peak_mb") ?? -1) && used <= BenchMem.MostCard) {
            Values["used_peak_mb"] = used;
            Values["budget_at_peak_mb"] = budget > 0 ? (int?)budget : null;
        }
        if (budget > 0 && used > budget && used <= BenchMem.MostCard) Values["over_budget"] = true;
        var ram = mb("private_mb");
        if (ram > (Value("private_peak_mb") ?? -1)) Values["private_peak_mb"] = ram;
        var commit = mb("commit_mb");
        var limit = mb("commit_limit_mb");
        if (commit > 0 && commit > (Value("commit_peak_mb") ?? -1)) {
            Values["commit_peak_mb"] = commit;
            Values["limit_at_peak_mb"] = limit > 0 ? limit : null;
        }
        if (commit > 0 && limit > 0 && commit >= limit - 512) Values["commit_tight"] = true;
    }

    static void Word(Doc from,Doc to,string key,params string[] allowed) {
        var word = from.Get(key) as string;
        if (word != null && allowed.Contains(word)) to[key] = word;
    }
    static void Size(Doc from,Doc to,string key,int max) {
        var v = from.Get(key) as int?;
        if (v >= 0 && v <= max) to[key] = v;
    }
    internal static RunMetrics Read(Doc data) {
        if (data == null) return null;
        var result = new RunMetrics();
        var d = result.Values;
        Word(data,d,"limited_by","gpu","cpu","vram","ram","frame_cap","unknown");
        Word(data,d,"limiter_source","last_flight","run_estimate");
        Word(data,d,"console_active","series-x","series-s");
        Word(data,d,"active_upscaler","dlss","xess","fsr","off");
        Word(data,d,"generator","dlss","xess","fsr");
        Size(data,d,"multiplier",8);
        Size(data,d,"compiled_pipelines",Int32.MaxValue);
        foreach (var k in new[]{"render_width","render_height","output_width","output_height"}) Size(data,d,k,65535);
        foreach (var k in new[]{"used_peak_mb","budget_at_peak_mb","card_total_mb"}) Size(data,d,k,BenchMem.MostCard);
        foreach (var k in new[]{"ram_used_mb","ram_total_mb","private_peak_mb","commit_peak_mb","limit_at_peak_mb"}) Size(data,d,k,BenchMem.MostCommit);
        return result;
    }
    internal static RunMetrics Snapshot(Doc line,int[] render,int[] output) {
        var metrics = Read(line);
        var d = metrics.Values;
        int? limit = line.Get("limiter_index") as int?;
        if (limit >= 0 && limit <= 5) {
            d["limited_by"] = new[]{"unknown","frame_cap","gpu","vram","ram","cpu"}[limit.Value];
            d["limiter_source"] = "last_flight";
        }
        if (render != null) { d["render_width"] = render[0]; d["render_height"] = render[1]; }
        if (output != null) { d["output_width"] = output[0]; d["output_height"] = output[1]; }
        return metrics;
    }

    internal static string Estimate(double? fps,double? cap,double? frame,double? gpu,double? cpu,bool over,bool tight) {
        if (cap > 0 && fps >= cap * 0.97 && fps <= cap * 1.03) return "frame_cap";
        if (over) return "vram";
        if (frame > 0 && gpu >= frame * 0.90) return "gpu";
        if (tight) return "ram";
        if (frame > 0 && gpu < frame * 0.80 && cpu >= frame * 0.90) return "cpu";
        return "unknown";
    }

    internal static RunMetrics Observe(string folder,List<BenchPass> plan,Benchmark.Result result,Doc settings) {
        var mem = result.CardMemory;
        var m = new RunMetrics();
        var d = m.Values;
        bool over = false, tight = false;
        if (mem != null) {
            var peaks = mem.Peaks.Values;
            over = Object.Equals(peaks.Get("over_budget"),true);
            tight = Object.Equals(peaks.Get("commit_tight"),true);
            foreach (var pair in Read(peaks).Values) d[pair.Key] = pair.Value;
        }
        try {
            var span = BenchPipelines.Whole(BenchPipelines.Read(folder),plan,result.Round);
            if (span != null) {
                if (span.Observed != null) foreach (var pair in span.Observed.Values) d[pair.Key] = pair.Value;
                if (span.Compiled >= 0 && span.Compiled <= Int32.MaxValue) d["compiled_pipelines"] = (int)span.Compiled;
            }
        } catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is FormatException || e is OverflowException)) throw;
        }
        var s = result.Overall;
        var cap = settings == null ? (double?)null : CliResults.Real(settings.Get("frame_rate_cap"));
        if (!d.ContainsKey("limiter_source")) d["limiter_source"] = "run_estimate";
        if (s != null && !d.ContainsKey("limited_by")) d["limited_by"] = Estimate(s.Fps,cap,s.P50,
            s.GpuBusy == null ? (double?)null : s.GpuBusy.P50,s.CpuBusy == null ? (double?)null : s.CpuBusy.P50,over,tight);
        return m;
    }
}
}
