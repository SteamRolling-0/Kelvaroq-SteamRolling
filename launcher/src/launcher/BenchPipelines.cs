// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class BenchPipelines {
    internal const string FileName = "pipelines.jsonl";
    static readonly string[] Kinds = { "compute", "graphics", "mesh" };

    internal sealed class Line {
        internal string Event, Name;
        internal int Zone;
        internal long Made, ByTitle, Queued, Making, NoBlob, Waits, WaitUs, WaitMaxUs;
        internal long[][] Loaded = new long[3][], Compiled = new long[3][];
        internal int[] Render, Output;
        internal RunMetrics Observed;
        internal bool Moved;
    }
    internal sealed class Span {
        internal int Zone;
        internal long Made, ByTitle, Loaded, Compiled, Waits;
        internal long[] CompiledBy = new long[3];
        internal double CompiledMs, CompiledMaxMs, WaitMs, WaitMaxMs;
        internal long QueuedAtEnd;
        internal RunMetrics Observed;
        internal int[] Render, RenderLeast, RenderMost;
        internal bool Moved;
    }

    internal static List<Line> Read(string folder) {
        var lines = new List<Line>();
        string path = Path.Combine(folder,FileName);
        if (!File.Exists(path)) return lines;
        foreach (var text in Benchmark.ReadLines(path)) {
            Dictionary<string,object> d;
            try { d = Files.Json.Deserialize<Dictionary<string,object>>(text); } catch (ArgumentException) { continue; } catch (InvalidOperationException) { continue; }
            if (d == null || !(d.Get("event") is string)) continue;
            Func<string,long> n = k => Number(d.Get(k)) ?? 0;
            var l = new Line { Event = (string)d["event"], Name = d.Get("name") as string ?? "", Zone = (int)Math.Max(0,Math.Min(64,n("zone"))),
                Made = n("made"), ByTitle = n("made_by_title_threads"), Queued = n("queued"), Making = n("making"), NoBlob = n("no_blob"),
                Waits = n("title_waits"), WaitUs = n("title_wait_us"), WaitMaxUs = n("title_wait_max_us"), Moved = d.Get("render_moved") is bool && (bool)d["render_moved"] };
            l.Loaded = Triples(d.Get("loaded")); l.Compiled = Triples(d.Get("compiled"));
            l.Render = Pair(d.Get("render")); l.Output = Pair(d.Get("output"));
            if (RunMetrics.Enabled) l.Observed = RunMetrics.Snapshot(d,Pair(d.Get("internal")),Pair(d.Get("game_output")));
            lines.Add(l);
        }
        return lines;
    }
    static long? Number(object v) {
        if (v is int) return (int)v;
        if (v is long) return (long)v;
        if (v is decimal) return (long)(decimal)v;
        if (v is double) return (long)(double)v;
        return null;
    }
    static long[][] Triples(object v) {
        var outer = v as ArrayList;
        var r = new long[3][];
        for (int k = 0; k < 3; k++) {
            var inner = outer != null && k < outer.Count ? outer[k] as ArrayList : null;
            r[k] = new long[3];
            for (int i = 0; i < 3 && inner != null && i < inner.Count; i++) r[k][i] = Number(inner[i]) ?? 0;
        }
        return r;
    }
    static int[] Pair(object v) {
        var a = v as ArrayList;
        if (a == null || a.Count != 2) return null;
        long? w = Number(a[0]), h = Number(a[1]);
        return w > 0 && h > 0 && w < 65536 && h < 65536 ? new[]{ (int)w.Value, (int)h.Value } : null;
    }

    internal static Span Between(List<Line> lines,int a,int b) {
        var x = lines[a]; var y = lines[b];
        var s = new Span { Made = y.Made - x.Made, ByTitle = y.ByTitle - x.ByTitle, Waits = y.Waits - x.Waits, WaitMs = (y.WaitUs - x.WaitUs) / 1000.0,
            QueuedAtEnd = y.Queued + y.Making };
        for (int k = 0; k < 3; k++) {
            s.Loaded += y.Loaded[k][0] - x.Loaded[k][0];
            s.CompiledBy[k] = y.Compiled[k][0] - x.Compiled[k][0];
            s.CompiledMs += (y.Compiled[k][1] - x.Compiled[k][1]) / 1000.0;
        }
        s.Compiled = s.CompiledBy.Sum();
        var inside = lines.Skip(a + 1).Take(b - a).ToList();
        s.CompiledMaxMs = inside.Count == 0 ? 0 : inside.Max(l => l.Compiled.Max(t => t[2])) / 1000.0;
        s.WaitMaxMs = inside.Count == 0 ? 0 : inside.Max(l => l.WaitMaxUs) / 1000.0;
        var sizes = lines.Skip(a).Take(b - a + 1).Where(l => l.Render != null).ToList();
        if (sizes.Count > 0) {
            s.Render = sizes.GroupBy(l => l.Render[0] * 65536 + l.Render[1]).OrderByDescending(g => g.Count()).First().First().Render;
            s.RenderLeast = sizes.OrderBy(l => l.Render[0]).First().Render; s.RenderMost = sizes.OrderBy(l => l.Render[0]).Last().Render;
            s.Moved = sizes.Any(l => l.Moved) || s.RenderLeast[0] != s.RenderMost[0];
        }
        return s;
    }
    internal static Span Whole(List<Line> lines,List<BenchPass> plan,int round = 0) {
        int first = -1, last = -1, pass = 0;
        for (int i = 0; i < lines.Count; i++) {
            var l = lines[i];
            if (l.Event == "pass") { int n; pass = Int32.TryParse(l.Name,out n) ? n : 0; continue; }
            var p = Benchmark.PassOf(plan,pass);
            bool mine = p != null && !p.Warmup && (round == 0 || Math.Max(1,p.Round) == round);
            if (!mine) continue;
            if (l.Event == "phase" && l.Name == "flight" && first < 0) first = i;
            if (l.Event == "finish" && l.Name == "flyover") last = i;
        }
        if (first < 0 || last <= first) return null;
        var s = Between(lines,first,last);
        s.Observed = lines[last].Observed;
        var end = lines.LastOrDefault(l => l.Event == "finish" && l.Name == "session");
        if (end != null && round == 0) s.QueuedAtEnd = end.Queued + end.Making;
        return s;
    }

    internal static long? CompiledDuringRun(string folder) {
        try {
            var lines = Read(folder);
            if (lines.Count == 0) return null;
            var whole = Whole(lines,Benchmark.ReadPlan(folder));
            return whole == null ? (long?)null : whole.Compiled;
        } catch (Exception e) {
            if (e is IOException || e is UnauthorizedAccessException || e is FormatException || e is OverflowException) return null;
            throw;
        }
    }
}
}
