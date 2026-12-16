// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    void BenchPrepDetailChecks(string root,GameEntry g,Action<bool,string> need) {
        string feature = Environment.GetEnvironmentVariable(BenchPrepDetail.Variable);
        string recovery = Environment.GetEnvironmentVariable(WarmRetry.Switch);
        int runs = prefs.benchRuns;
        try {
            Environment.SetEnvironmentVariable(BenchPrepDetail.Variable,null);
            need(BenchPrepDetail.Enabled,"preparation detail by default");
            Environment.SetEnvironmentVariable(BenchPrepDetail.Variable,"1");
            Environment.SetEnvironmentVariable(WarmRetry.Switch,"1");
            g.worldAt = 0;
            var small = PrepReceipt(63,7,56,0);
            Precompile.Record(g,small);
            need(g.shaders == "ready" && g.pipelines == 63 && g.prepared == 7 && g.waiting == 56
                && g.prepMissing == 56 && g.prepFailed == 0 && !g.PartlyPrepared && !PrepIncomplete(g),"deferred Essential");
            need(!BenchWait.Needed(g,false) && Precompile.AlreadyPrepared(g,56),"no extra notice or retry");
            Precompile.RecordAlreadyPrepared(g,new ScopeCount { Total = 63 },56);
            need(g.prepared == 7 && g.prepMissing == 56 && g.waiting == 56,"unchanged Essential receipt");
            string live = BenchPrepDetail.Current(locale,g);
            need(live.Contains(T("prepWaitingWorld","56")),"missing containers in the live receipt");
            overlay.Children.Clear();
            StartBenchmark(g);
            need(benchGate == null && LogicalAll<TextBlock>(overlay).Any(t => t.Text == live),"ready opens the start card");
            g.worldAt = g.prepAt + 1;
            need(!Precompile.AlreadyPrepared(g,56) && !BenchPrepDetail.Current(locale,g).Contains(T("prepWaitingWorld","56")),"world reached");
            g.worldAt = 0;
            Environment.SetEnvironmentVariable(WarmRetry.Switch,"0");
            need(g.PartlyPrepared && PrepIncomplete(g) && !PrepHoldsBench(g) && BenchPrepDetail.Current(locale,g) == live,"legacy recovery");
            Environment.SetEnvironmentVariable(WarmRetry.Switch,"1");

            var large = PrepReceipt(95621,62302,33319,0);
            var entry = new GameEntry();
            Precompile.Record(entry,large);
            need(Precompile.Whole(large) && large.Done == 95621 && large.SummaryFailed == 33319 && large.Failed == 0
                && entry.prepared == 62302 && entry.waiting == 33319 && entry.prepFailed == 0 && !PrepIncomplete(entry),"processed and made");
            string detail = BenchPrepDetail.Current(locale,entry);
            need(detail.Contains(T("benchPrepPrepared",Grouped(62302),Grouped(95621))) && detail.Contains(T("prepWaitingWorld",Grouped(33319)))
                && Precompile.ProgressFooter(0,large) == "exit code 0, processed 95621 of 95621, failed 0","progress footer");
            Precompile.Record(entry,PrepReceipt(1000,850,100,50));
            detail = BenchPrepDetail.Current(locale,entry);
            need(entry.waiting == 0 && entry.prepared == 850 && entry.PartlyPrepared && PrepIncomplete(entry)
                && detail.Contains(T("prepWaitingWorld","100")) && detail.Contains(T("benchPrepFailures","50")),"partial with mixed causes");
            Precompile.Record(entry,PrepReceipt(63,7,55,1));
            detail = BenchPrepDetail.Current(locale,entry);
            need(entry.waiting == 56 && entry.prepared == 7 && entry.PartlyPrepared && detail.Contains(T("prepWaitingWorld","55"))
                && detail.Contains(T("benchPrepFailures","1")) && !detail.Contains(T("prepWaitingWorld","56")),"retry count includes a failure");

            prefs.benchRuns = 3;
            g.fullWanted = true; g.fullLeft = 1000; g.fullChecked = true;
            warmGame = g; warmFull = true;
            need(PrepIncomplete(g,warmGame) && CompleteDue(g) && BenchPrepDetail.Current(locale,g) == live,"Complete running");
            overlay.Children.Clear();
            StartBenchmark(g);
            need(benchGate != null,"Complete prompts before a series");
            GateButtons(benchGate).ElementAt(1).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            need(benchGate == null && BenchRunCount == 3 && bench == null,"series confirmed without starting an engine");
            CheckPrepSeries(Path.Combine(root,"bench-prep-detail"),g,small,need);
            need(Precompile.ProgressFooter(0,large) == "exit code 0, prepared 95621 of 95621, failed 0","original footer");
        } finally {
            Environment.SetEnvironmentVariable(BenchPrepDetail.Variable,feature);
            Environment.SetEnvironmentVariable(WarmRetry.Switch,recovery);
            warmGame = null; warmFull = false; prefs.benchRuns = runs; overlay.Children.Clear();
        }
    }

    static WarmupProgress PrepReceipt(int total,int made,int missing,int failed) {
        string summary = "precompile: summary: " + total + " jobs, " + made + " made, " + (missing + failed)
            + " failed (shader container missing from created-shaders.bin: " + missing + "; host refused the pipeline: " + failed + ")";
        var report = new PrecompileReport();
        report.Add(summary);
        var last = Precompile.Parse("precompile " + total + " " + total + " " + failed);
        last.Waiting = Precompile.WaitingOnly(summary) ?? 0;
        report.Into(last);
        return Precompile.Outcome(0,null,last);
    }

    void CheckPrepSeries(string folder,GameEntry g,WarmupProgress progress,Action<bool,string> need) {
        Directory.CreateDirectory(folder);
        var route = Benchmark.Builtin;
        var plan = Benchmark.WindowPlan(false,BenchRunCount,route,1);
        Benchmark.SavePlan(folder,plan,route:route);
        KeepPrepMark(g,folder);
        WriteBenchSettings(g,folder,false,false,plan:plan,route:route,selectedZone:1);
        var settings = RecordedBenchSettings(folder);
        need((string)settings["shaders"] == "ready" && (int)settings["pipelines_total"] == 63
            && (int)settings["pipelines_prepared"] == 7 && (int)settings["pipelines_waiting"] == 56,"raw settings");
        string expected = T("benchPrepPrepared","7","63") + "  ·  " + T("benchPrepWaiting","56");
        need(BenchPrepDetail.Recorded(locale,settings) == expected,"benchReadyPreservesDeferredCount");
        Console.WriteLine("benchReadyPreservesDeferredCount: 7/63, 56 waiting");
        foreach (string code in Locale.Codes) {
            var words = new Locale(code);
            string line = BenchPrepDetail.Recorded(words,settings);
            need(line.Contains(words.T("benchPrepPrepared","7","63")) && line.Contains(words.T("benchPrepWaiting","56"))
                && words.T("benchPrepFailures","1").Contains("1") && words.T("benchPrepWaitingRaw","56").Contains("56"),code + " counts");
        }
        var legacy = new Dictionary<string,object> { {"shaders","ready"} };
        need(BenchPrepDetail.Recorded(locale,legacy) == null && BenchPrepDetail.Recorded(locale,null) == null,"no historical counts");
        var overlap = new Dictionary<string,object>(settings);
        overlap["shaders"] = "needed";
        need(BenchPrepDetail.Recorded(locale,overlap) == null,"interrupted progress is not a receipt");
        overlap["shaders"] = "ready";
        overlap["pipelines_prepared"] = 63;
        need(BenchPrepDetail.Recorded(locale,overlap).Contains(T("benchPrepWaitingRaw","56")),"overlapping retry count");
        overlap.Remove("pipelines_waiting");
        need(BenchPrepDetail.Recorded(locale,overlap) == null,"no inferred wait");
        need(BenchPrepDetail.DuringRun(locale,0) == T("benchShadersCompiled","0")
            && BenchPrepDetail.DuringRun(locale,12) == T("benchShadersCompiled","12"),"driver count");

        BenchChecks.MeasurePlan(folder,plan,route);
        var series = Benchmark.SaveSeries(folder);
        string second = Benchmark.RoundFolder(folder,2);
        var record = BenchHistory.Read(second);
        need(series != null && series.Done.Count == 3 && record != null && record.PrepIncomplete
            && BenchPrepDetail.Recorded(locale,RecordedBenchSettings(second)) == expected,"series uses its session receipt");
        var inputs = new[]{ Benchmark.SettingsFile, Benchmark.PlanFile, BenchPrepMark.FileName, "scenario.jsonl", "presents.csv", "results.json" }
            .Select(name => Path.Combine(folder,name)).Concat(series.Runs.Select(r => Path.Combine(Benchmark.RoundFolder(folder,r.Round),"results.json")))
            .ToDictionary(path => path,path => File.ReadAllText(path));
        warmGame = null; warmFull = false; g.fullLeft = 0;
        Precompile.Record(g,PrepReceipt(63,63,0,0));
        need(!PrepIncomplete(g) && g.waiting == 0 && BenchPrepDetail.Current(locale,g) == T("benchPrepPrepared","63","63") + "  ·  " + T("benchPrepWaiting","0")
            && BenchPrepDetail.Recorded(locale,record.Settings) == expected,"later preparation leaves the run unchanged");
        overlay.Children.Clear();
        ShowBenchSeries(g,folder,series);
        need(LogicalAll<TextBlock>(overlay).Any(t => t.Text == expected),"series card");
        Environment.SetEnvironmentVariable(BenchPrepDetail.Variable,"0");
        need(BenchPrepDetail.Current(locale,g) == null && BenchPrepDetail.Recorded(locale,record.Settings) == null
            && BenchPrepDetail.DuringRun(locale,0) == T("benchShadersReady") && !PrepIncomplete(g),"original display");
        var again = Benchmark.SaveSeries(folder);
        need(again != null && inputs.All(pair => File.ReadAllText(pair.Key) == pair.Value),"stable inputs");
        Console.WriteLine("benchPrepDetail: mixed causes, Complete, series, history and rollback OK");
    }
}
}
