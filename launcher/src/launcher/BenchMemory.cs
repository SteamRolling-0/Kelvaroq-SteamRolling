// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed class BenchMem {
    internal int? BudgetMin, BudgetMedian, PastCapMax, Samples, CommitLimit, CommitMargin;
    internal string CapSource;
    internal readonly RunMetrics Peaks = new RunMetrics();
    internal static readonly string[] Sources = { "dxgi","launcher","margin","physical" };
    internal const int MostCard = 1 << 22, MostCommit = 1 << 24, MostSamples = 100000;
    internal bool Empty { get { return !BudgetMedian.HasValue && !PastCapMax.HasValue && !CommitLimit.HasValue && !CommitMargin.HasValue && CapSource == null; } }
    static int? Bounded(object v,int most) {
        if (!(v is int || v is long)) return null;
        long n = Convert.ToInt64(v,CultureInfo.InvariantCulture);
        return n >= 0 && n <= most ? (int?)n : null;
    }
    internal Dictionary<string,object> ToJson() {
        var d = new Dictionary<string,object>();
        if (BudgetMedian.HasValue) d["card_budget_mb"] = new Dictionary<string,object> { {"min",BudgetMin ?? BudgetMedian.Value}, {"median",BudgetMedian.Value} };
        if (PastCapMax.HasValue) d["past_cap_mb"] = new Dictionary<string,object> { {"max",PastCapMax.Value} };
        if (Samples.HasValue && (BudgetMedian.HasValue || PastCapMax.HasValue)) d["samples"] = Samples.Value;
        if (CommitLimit.HasValue) d["commit_limit_mb"] = CommitLimit.Value;
        if (CommitMargin.HasValue) d["commit_margin_mb"] = CommitMargin.Value;
        if (CapSource != null) d["cap_source"] = CapSource;
        return d;
    }
    internal static BenchMem FromJson(Dictionary<string,object> d) {
        if (d == null) return null;
        var m = new BenchMem();
        var budget = d.Get("card_budget_mb") as Dictionary<string,object>;
        if (budget != null) {
            var median = Bounded(budget.Get("median"),MostCard); var min = Bounded(budget.Get("min"),MostCard);
            if (median.HasValue && min.HasValue && min.Value <= median.Value) { m.BudgetMedian = median; m.BudgetMin = min; }
        }
        var past = d.Get("past_cap_mb") as Dictionary<string,object>;
        if (past != null) m.PastCapMax = Bounded(past.Get("max"),MostCard);
        var samples = Bounded(d.Get("samples"),MostSamples);
        if (samples.HasValue && samples.Value >= 1 && (m.BudgetMedian.HasValue || m.PastCapMax.HasValue)) m.Samples = samples;
        m.CommitLimit = Bounded(d.Get("commit_limit_mb"),MostCommit); m.CommitMargin = Bounded(d.Get("commit_margin_mb"),MostCommit);
        string source = d.Get("cap_source") as string;
        if (source != null && Sources.Contains(source)) m.CapSource = source;
        return m.Empty ? null : m;
    }
}

internal static class BenchMemory {
    internal const string FileName = "memory.csv";
    internal static string LogPath;
    internal static BenchMem Of(string folder,IEnumerable<KeyValuePair<long,long>> flights) {
        var mem = new BenchMem();
        var windows = flights == null ? new List<KeyValuePair<long,long>>() : flights.Where(w => w.Value > w.Key).ToList();
        string path = Path.Combine(folder,FileName);
        if (windows.Count > 0) {
            try {
                var info = new FileInfo(path);
                if (info.Exists && info.Length <= 16 * 1024 * 1024) Cut(File.ReadAllLines(path),windows,mem);
            } catch (IOException) {} catch (UnauthorizedAccessException) {}
        }
        if (LogPath != null) {
            try {
                var since = Shell.RunStart(folder);
                if (File.Exists(LogPath) && File.GetLastWriteTimeUtc(LogPath) >= since) AddLog(mem,SessionFacts.Read(LogPath));
            } catch (IOException) {} catch (UnauthorizedAccessException) {}
        }
        return mem.Empty ? null : mem;
    }
    internal static void Cut(IList<string> lines,IList<KeyValuePair<long,long>> windows,BenchMem mem) {
        if (lines.Count < 2) return;
        var head = lines[0].Trim().Split(',').Select(h => h.Trim()).ToList();
        int ticks = head.IndexOf("qpc_ticks"), hz = head.IndexOf("qpc_hz"), budget = head.IndexOf("card_budget_mb"), past = head.IndexOf("past_cap_mb"),
            limitAt = head.IndexOf("commit_limit_mb");
        int limit = -1;
        bool observed = RunMetrics.Enabled;
        if (ticks < 0 || hz < 0 || budget < 0) return;
        var budgets = new List<int>(); int most = -1;
        for (int i = 1; i < lines.Count; i++) {
            var p = lines[i].Split(',');
            long t, f; int b;
            if (p.Length <= Math.Max(Math.Max(ticks,hz),Math.Max(budget,past)) || lines[i].Length > 512) continue;
            if (!Int64.TryParse(p[ticks],NumberStyles.None,CultureInfo.InvariantCulture,out t) || !Int64.TryParse(p[hz],NumberStyles.None,CultureInfo.InvariantCulture,out f) || t <= 0 || f <= 0) continue;
            if (!Int32.TryParse(p[budget],NumberStyles.None,CultureInfo.InvariantCulture,out b) || b > BenchMem.MostCard) continue;
            long ns = (long)((decimal)t * 1000000000m / f);
            if (!windows.Any(w => ns >= w.Key && (observed ? ns < w.Value : ns <= w.Value))) continue;
            if (observed)
                mem.Peaks.Sample(head,p,b);
            budgets.Add(b);
            int c;
            if (past >= 0 && Int32.TryParse(p[past],NumberStyles.None,CultureInfo.InvariantCulture,out c) && c <= BenchMem.MostCard) most = Math.Max(most,c);
            int l;
            if (limitAt >= 0 && limitAt < p.Length && Int32.TryParse(p[limitAt],NumberStyles.None,CultureInfo.InvariantCulture,out l) && l > 0 && l <= BenchMem.MostCommit) limit = l;
        }
        if (budgets.Count == 0) return;
        budgets.Sort();
        mem.BudgetMin = budgets[0]; mem.BudgetMedian = budgets[budgets.Count / 2];
        if (most >= 0) mem.PastCapMax = most;
        if (limit > 0) mem.CommitLimit = limit;
        mem.Samples = Math.Min(budgets.Count,BenchMem.MostSamples);
    }
    internal static void AddLog(BenchMem mem,SessionFacts f) {
        if (f == null) return;
        if (!mem.CommitLimit.HasValue && f.CommitLimitMb.HasValue && f.CommitLimitMb.Value <= BenchMem.MostCommit) mem.CommitLimit = f.CommitLimitMb;
        if (f.CommitMarginLeastMb.HasValue && f.CommitMarginLeastMb.Value <= BenchMem.MostCommit) mem.CommitMargin = f.CommitMarginLeastMb;
        mem.CapSource = f.CapSource;
    }
}
}
