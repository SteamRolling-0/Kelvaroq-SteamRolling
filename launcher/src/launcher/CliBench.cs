// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace Kelvaroq {
internal static class CliBench {
    internal static readonly string[] StatsKeys = {"fps","low1","p50","p95","p99","over100","worst","samples","displayed"};
    internal static readonly string[] ZoneKeys = new[]{"zone","part"}.Concat(StatsKeys).ToArray();
    internal static readonly string[] RunKeys = {"status","failure","failure_cause","folder","route","warmup_pass","zones","overall"};
    internal static readonly string[] ValueKeys = {"value","status","fps","low1","over100","displayed","fps_pct","low1_pct","over100_delta","verdict","reason","folder"};
    internal static readonly string[] ReferenceKeys = {"value","runs","complete","fps","low1","over100","noise"};
    internal static readonly string[] NoiseKeys = {"fps_pct","low1_pct","over100"};
    internal static readonly string[] HeadKeys = {"schema","command","mode","game","console","profile"};
    internal static readonly string[] BenchKeys = new[]{"event"}.Concat(HeadKeys).Concat(RunKeys).ToArray();
    internal static readonly string[] StepKeys = new[]{"event","step","steps","reference","value"}.Concat(RunKeys).ToArray();
    internal static readonly string[] SweepKeys = new[]{"event"}.Concat(HeadKeys).Concat(new[]{"setting","folder","zones","status","reference","values","possibly_placebo"}).ToArray();
    internal const string NoEffect = "no_measurable_effect", Effect = "effect", Unknown = "unknown", Skipped = "skipped", NotRun = "not_run";
    internal const int ReferenceRuns = 2, MostReferenceRuns = 5;
    internal const string SweepFile = "sweep.json", SweepFormat = "kelvaroq-cli-sweep";

    internal static List<BenchPass> Plan(int[] zones,bool warm,int zoneCount,int runs = 1) {
        var list = (zones ?? Enumerable.Range(1,zoneCount).ToArray()).Where(z => z >= 1 && z <= zoneCount).Distinct().OrderBy(z => z).ToList();
        var plan = new List<BenchPass>();
        if (warm) plan.AddRange(list.Select(z => new BenchPass { Zone = z, Warmup = true }));
        int count = Math.Max(1,Math.Min(runs,Benchmark.MostRunsOf(list.Count,warm)));
        for (int round = 1; round <= count; round++)
            foreach (int zone in list) plan.Add(new BenchPass { Zone = zone, Round = round });
        return plan;
    }

    internal sealed class Value {
        internal string Name;
        internal string Skipped;
    }
    internal static List<Value> Values(MenuSetting s,GraphicsSettings reference,IList<string> asked,Func<string,string> lockOf,Func<string,string> variable,out string refused) {
        refused = null;
        var values = new List<Value>();
        if (s.Env != null && variable != null && !String.IsNullOrEmpty(variable(s.Env))) { refused = s.Key + " is imposed by " + s.Env + ": its values would not apply"; return values; }
        bool upscaled = reference.Upscaler == "dlss" || reference.Upscaler == "fsr";
        if ((s.Key == "upscaler_mode" || s.Key == "upscaler_sharpening") && !upscaled) {
            refused = s.Key + " applies only while DLSS or FSR upscales; the reference's upscaler is " + reference.Upscaler + ": give a --profile with one";
            return values;
        }
        if (s.Key == "render_scale" && (!upscaled || reference.DlssMode != "custom")) {
            refused = "render_scale applies only in the custom upscaler mode with DLSS or FSR: give a --profile with upscaler_mode custom";
            return values;
        }
        if (s.Key == "frame_generator" && reference.FrameGeneration == "off") {
            refused = "frame_generator applies only with frame generation on: give a --profile with it";
            return values;
        }
        string own = GameMenu.Chosen(reference,s);
        var names = asked != null && asked.Count > 0 ? asked.Select(a => a == "default" ? null : a).Distinct().ToList() : s.Choices.Select(c => (string)c).ToList();
        foreach (var name in names) {
            if (name == own) continue;
            string why = null;
            if (s.Key == "taa" && name == "0" && reference.TaaHeld) why = "the engine gives the title 1 for 0 while DLSS or FSR upscales";
            else if (s.Key == "reflex" && name == "off" && reference.FrameGeneration != "off") why = "frame generation turns Reflex on";
            else if (lockOf != null && name != null) why = lockOf(name);
            values.Add(new Value { Name = name, Skipped = why });
        }
        if (!values.Any(v => v.Skipped == null))
            refused = "no value of " + s.Key + " to measure here" + (values.Count > 0 ? " (" + String.Join("; ",values.Select(v => Said(v.Name) + ": " + v.Skipped)) + ")" : " beside the reference's own");
        return values;
    }
    internal static string Said(string value) { return value ?? "default"; }

    internal sealed class Step {
        internal int Number;
        internal bool Reference;
        internal string Value;
    }
    internal static List<Step> Steps(IList<string> values,int referenceRuns,string referenceValue) {
        int m = Math.Max(1,Math.Min(MostReferenceRuns,referenceRuns)), n = values.Count;
        var steps = new List<Step>();
        Action reference = () => steps.Add(new Step { Number = steps.Count + 1, Reference = true, Value = referenceValue });
        reference();
        if (m == 1) { foreach (var v in values) steps.Add(new Step { Number = steps.Count + 1, Value = v }); return steps; }
        int from = 0;
        for (int k = 1; k < m; k++) {
            int to = (int)Math.Round((double)k * n / (m - 1),MidpointRounding.AwayFromZero);
            for (int i = from; i < to; i++) steps.Add(new Step { Number = steps.Count + 1, Value = values[i] });
            from = to;
            reference();
        }
        return steps;
    }

    internal sealed class Measure {
        internal string Status = NotRun, Failure, Folder;
        internal double? Fps, Low1, Displayed;
        internal int? Over100;
        internal bool Complete { get { return Status == "complete" && Fps.HasValue && Low1.HasValue && Over100.HasValue; } }
    }
    internal static Measure MeasureOf(Benchmark.Result r,string folder) {
        var m = new Measure { Folder = folder };
        if (r == null) return m;
        m.Status = r.Status; m.Failure = r.Failure;
        if (r.Overall != null) { m.Fps = r.Overall.Fps; m.Low1 = r.Overall.Low1; m.Over100 = r.Overall.Over100; m.Displayed = r.Overall.Displayed; }
        return m;
    }
    internal sealed class Noise {
        internal int Runs, Complete;
        internal double? Fps, Low1, Over100, FpsPct, Low1Pct, Over100Spread;
        internal bool Known { get { return Complete >= 2; } }
    }
    internal static Noise NoiseOf(IList<Measure> runs) {
        var done = runs.Where(r => r.Complete).ToList();
        var n = new Noise { Runs = runs.Count, Complete = done.Count };
        if (done.Count == 0) return n;
        n.Fps = done.Average(r => r.Fps.Value); n.Low1 = done.Average(r => r.Low1.Value); n.Over100 = done.Average(r => (double)r.Over100.Value);
        if (done.Count < 2) return n;
        n.FpsPct = Spread(done.Select(r => r.Fps.Value).ToList());
        n.Low1Pct = Spread(done.Select(r => r.Low1.Value).ToList());
        n.Over100Spread = done.Max(r => r.Over100.Value) - done.Min(r => r.Over100.Value);
        return n;
    }
    static double? Spread(List<double> v) { double mean = v.Average(); return mean > 0 ? (v.Max() - v.Min()) / mean * 100 : (double?)null; }
    internal sealed class Row {
        internal string Value, Verdict, Reason;
        internal Measure Measure;
        internal double? FpsPct, Low1Pct, Over100Delta;
    }
    internal static Row Compare(string value,Measure m,Noise n) {
        var row = new Row { Value = value, Measure = m };
        if (m == null || m.Status == NotRun) { row.Verdict = NotRun; row.Reason = "the sweep ended before this value"; return row; }
        if (!m.Complete) { row.Verdict = Unknown; row.Reason = "its run did not complete" + (m.Failure != null ? " (" + m.Failure + ")" : ""); return row; }
        if (n.Fps.HasValue && n.Fps.Value > 0) row.FpsPct = (m.Fps.Value - n.Fps.Value) / n.Fps.Value * 100;
        if (n.Low1.HasValue && n.Low1.Value > 0) row.Low1Pct = (m.Low1.Value - n.Low1.Value) / n.Low1.Value * 100;
        if (n.Over100.HasValue) row.Over100Delta = m.Over100.Value - n.Over100.Value;
        if (!n.Known || !n.FpsPct.HasValue || !n.Low1Pct.HasValue || !row.FpsPct.HasValue || !row.Low1Pct.HasValue) {
            row.Verdict = Unknown; row.Reason = "the reference's noise is not known: fewer than two complete runs of the reference"; return row;
        }
        const double slack = 1e-9;
        bool within = Math.Abs(row.FpsPct.Value) <= n.FpsPct.Value + slack && Math.Abs(row.Low1Pct.Value) <= n.Low1Pct.Value + slack
            && Math.Abs(row.Over100Delta.Value) <= n.Over100Spread.Value + slack;
        row.Verdict = within ? NoEffect : Effect;
        return row;
    }
    internal static bool? Placebo(IEnumerable<Row> rows) {
        var measured = rows.Where(r => r.Verdict != Skipped).ToList();
        if (measured.Any(r => r.Verdict == Effect)) return false;
        if (measured.Count > 0 && measured.All(r => r.Verdict == NoEffect)) return true;
        return null;
    }

    static object Round(double? v,int digits) {
        return v.HasValue && !Double.IsNaN(v.Value) && !Double.IsInfinity(v.Value) ? (object)Math.Round(v.Value,digits) : null;
    }
    internal static Dictionary<string,object> StatsJson(Benchmark.Stats s) {
        var d = new Dictionary<string,object>();
        d["fps"] = s == null ? null : Round(s.Fps,2); d["low1"] = s == null ? null : Round(s.Low1,2);
        d["p50"] = s == null ? null : Round(s.P50,2); d["p95"] = s == null ? null : Round(s.P95,2); d["p99"] = s == null ? null : Round(s.P99,2);
        d["over100"] = s == null ? null : (object)s.Over100; d["worst"] = s == null ? null : Round(s.Worst,1);
        d["samples"] = s == null ? null : (object)s.Samples; d["displayed"] = s == null ? null : Round(s.Displayed,2);
        return d;
    }
    internal static Dictionary<string,object> RunJson(Benchmark.Result r,string folder,BenchRoute route,List<BenchPass> plan) {
        route = route ?? Benchmark.Builtin;
        var zones = new List<object>();
        foreach (int z in plan.Where(p => !p.Warmup).Select(p => p.Zone).Distinct().OrderBy(z => z)) {
            var stats = r != null && z - 1 < r.Zones.Count ? r.Zones[z - 1] : null;
            var d = new Dictionary<string,object> { {"zone",z}, {"part",z <= route.Zones.Length ? route.Zones[z - 1].Part : null} };
            foreach (var pair in StatsJson(stats)) d[pair.Key] = pair.Value;
            zones.Add(d);
        }
        return new Dictionary<string,object> { {"status",r == null ? NotRun : r.Status}, {"failure",r == null ? null : r.Failure}, {"failure_cause",r == null ? null : r.FailureCause},
            {"folder",folder}, {"route",route.Name}, {"warmup_pass",plan.Any(p => p.Warmup)}, {"zones",zones}, {"overall",r == null || r.Overall == null ? null : StatsJson(r.Overall)} };
    }
    internal static string RunText(Benchmark.Result r,List<BenchPass> plan) {
        if (r == null) return "No result (the run did not start or left no files).";
        var lines = new List<string> { r.Status + (r.Failure != null ? " (" + r.Failure + (r.FailureCause != null ? ": " + r.FailureCause : "") + ")" : "") };
        foreach (int z in plan.Where(p => !p.Warmup).Select(p => p.Zone).Distinct().OrderBy(z => z)) {
            var s = z - 1 < r.Zones.Count ? r.Zones[z - 1] : null;
            lines.Add("  zone " + z + ": " + StatsText(s));
        }
        lines.Add("  whole: " + StatsText(r.Overall));
        return String.Join(Environment.NewLine,lines);
    }
    internal static string StatsText(Benchmark.Stats s) {
        if (s == null) return "not measured";
        return s.Fps.ToString("0.0",CultureInfo.InvariantCulture) + " fps, 1% low " + s.Low1.ToString("0.0",CultureInfo.InvariantCulture) + ", "
            + s.Over100 + " frame(s) over 100 ms";
    }
    internal static Dictionary<string,object> NoiseJson(Noise n) {
        return new Dictionary<string,object> { {"fps_pct",Round(n.FpsPct,2)}, {"low1_pct",Round(n.Low1Pct,2)}, {"over100",n.Over100Spread.HasValue ? (object)(int)n.Over100Spread.Value : null} };
    }
    internal static Dictionary<string,object> ReferenceJson(string value,Noise n) {
        return new Dictionary<string,object> { {"value",Said(value)}, {"runs",n.Runs}, {"complete",n.Complete}, {"fps",Round(n.Fps,2)}, {"low1",Round(n.Low1,2)},
            {"over100",Round(n.Over100,1)}, {"noise",NoiseJson(n)} };
    }
    internal static Dictionary<string,object> RowJson(Row r) {
        var m = r.Measure;
        return new Dictionary<string,object> { {"value",Said(r.Value)}, {"status",m == null ? (r.Verdict == Skipped ? Skipped : NotRun) : m.Status},
            {"fps",m == null ? null : Round(m.Fps,2)}, {"low1",m == null ? null : Round(m.Low1,2)}, {"over100",m == null || !m.Over100.HasValue ? null : (object)m.Over100.Value},
            {"displayed",m == null ? null : Round(m.Displayed,2)}, {"fps_pct",Round(r.FpsPct,2)}, {"low1_pct",Round(r.Low1Pct,2)}, {"over100_delta",Round(r.Over100Delta,1)},
            {"verdict",r.Verdict}, {"reason",r.Reason}, {"folder",m == null ? null : m.Folder} };
    }
    internal static string RowText(Row r) {
        string head = Said(r.Value) + ": ";
        if (r.Verdict == Skipped || r.Verdict == NotRun || r.Verdict == Unknown) return head + r.Verdict.Replace('_',' ') + (r.Reason != null ? " (" + r.Reason + ")" : "");
        Func<double?,string> pct = v => v.HasValue ? v.Value.ToString("+0.0;-0.0;0.0",CultureInfo.InvariantCulture) + " %" : "?";
        return head + pct(r.FpsPct) + " fps, " + pct(r.Low1Pct) + " 1% low, " + (r.Over100Delta.HasValue ? r.Over100Delta.Value.ToString("+0.#;-0.#;0",CultureInfo.InvariantCulture) : "?")
            + " frame(s) over 100 ms: " + (r.Verdict == NoEffect ? "no measurable effect" : "effect");
    }
    internal static Dictionary<string,object> Head(string command,string mode,string game,string console,string profile) {
        return new Dictionary<string,object> { {"schema",Cli.Schema}, {"command",command}, {"mode",mode}, {"game",game}, {"console",console}, {"profile",profile} };
    }
    internal static Dictionary<string,object> SweepJson(Dictionary<string,object> head,string setting,string folder,List<int> zones,string status,string referenceValue,
            Noise noise,List<Row> rows,bool? placebo) {
        var d = new Dictionary<string,object>(head);
        d["setting"] = setting; d["folder"] = folder; d["zones"] = zones; d["status"] = status;
        d["reference"] = ReferenceJson(referenceValue,noise);
        d["values"] = rows.Select(r => (object)RowJson(r)).ToList();
        d["possibly_placebo"] = placebo;
        return d;
    }
    internal static string SweepText(string setting,string game,List<int> zones,string status,string referenceValue,Noise noise,List<Row> rows,bool? placebo) {
        Func<double?,string> f = v => v.HasValue ? v.Value.ToString("0.0",CultureInfo.InvariantCulture) : "?";
        var lines = new List<string> { "Sweep of " + setting + " on " + game + " (zones " + String.Join(",",zones) + "): " + status,
            "  reference (" + Said(referenceValue) + "), " + noise.Complete + " of " + noise.Runs + " runs complete: " + f(noise.Fps) + " fps, 1% low " + f(noise.Low1) + ", "
                + f(noise.Over100) + " frame(s) over 100 ms; noise " + (noise.Known ? f(noise.FpsPct) + " % fps, " + f(noise.Low1Pct) + " % 1% low, " + f(noise.Over100Spread) + " frame(s)" : "not known") };
        lines.AddRange(rows.Select(r => "  " + RowText(r)));
        lines.Add("  possibly a placebo for performance: " + (placebo.HasValue ? (placebo.Value ? "yes" : "no") : "not known") + " (the picture is not compared)");
        return String.Join(Environment.NewLine,lines);
    }
    internal static List<Row> Rows(List<Value> values,List<Step> steps,IList<Measure> measures,Noise noise) {
        var rows = new List<Row>();
        foreach (var step in steps.Where(s => !s.Reference)) {
            var m = step.Number - 1 < measures.Count ? measures[step.Number - 1] : null;
            rows.Add(Compare(step.Value,m,noise));
        }
        foreach (var v in values.Where(x => x.Skipped != null)) rows.Add(new Row { Value = v.Name, Verdict = Skipped, Reason = v.Skipped });
        return rows;
    }
    internal static List<Measure> ReferenceRunsOf(List<Step> steps,IList<Measure> measures) {
        return steps.Where(s => s.Reference).Select(s => s.Number - 1 < measures.Count ? measures[s.Number - 1] : new Measure()).ToList();
    }
}
}
