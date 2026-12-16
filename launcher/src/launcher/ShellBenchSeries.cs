// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static readonly string[] SeriesShots = { "bench-series-start", "bench-series", "bench-series-stop" };

    string BenchMeanText(Benchmark.Series s,Func<Benchmark.Stats,double> of,bool spread = true) {
        var mean = s.Mean(of);
        if (!mean.HasValue) return "—";
        var sd = spread ? s.Spread(of) : null;
        return mean.Value.ToString("0.0",locale.Culture) + (sd.HasValue ? " ± " + sd.Value.ToString("0.0",locale.Culture) : "");
    }

    void ShowBenchSeries(GameEntry g,string folder,Benchmark.Series s) {
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { Width = 820, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var face = DialogFace(card,new Thickness(28,24,28,22));
        var stack = new StackPanel();
        Action close = delegate { overlay.Children.Remove(shade); };
        stack.Children.Add(Heading(T("benchTitle"),21,P("Ink")));
        var route = demo ? DemoRoute : folder == null ? Benchmark.Builtin : Benchmark.RouteOf(folder);
        var settings = RecordedBenchSettings(folder);
        var by = Text(BenchRouteCaption(route,Benchmark.SelectedZone(settings)),12.5,P("Muted"));
        by.Margin = new Thickness(0,4,0,14); stack.Children.Add(by);
        BenchPrepLine(stack,folder != null && !demo && BenchPrepMark.Read(RunNote.Home(folder)));
        BenchPrepCounts(stack,BenchPrepDetail.Recorded(locale,settings));
        if (s == null) {
            var none = Text(T("benchNoResults"),13.5,P("Danger"),600); none.Margin = new Thickness(0,0,0,10); stack.Children.Add(none);
        } else {
            var done = s.Done;
            bool all = done.Count == s.Rounds;
            var head = Text(all ? T("benchSeriesDone",s.Rounds) : T("benchSeriesSome",done.Count,s.Rounds),13.5,P(all ? "Ink" : done.Count > 0 ? "Amber" : "Danger"),600);
            head.Margin = new Thickness(0,0,0,10); stack.Children.Add(head);
            if (done.Count > 0) {
                var figures = new System.Windows.Controls.Primitives.UniformGrid { Columns = 4, Margin = new Thickness(0,0,0,10) };
                figures.Children.Add(BenchFigure(T(RunMetrics.Enabled ? "benchRendered" : "benchFps"),BenchMeanText(s,x => x.Fps)));
                figures.Children.Add(BenchFigure(T("benchLow1"),done.All(r => r.Overall.HasLow1) ? BenchMeanText(s,x => x.Low1) : "—"));
                figures.Children.Add(BenchFigure("p95",BenchMeanText(s,x => x.P95,false) + " ms"));
                figures.Children.Add(BenchFigure("p99",BenchMeanText(s,x => x.P99,false) + " ms"));
                stack.Children.Add(figures);
                if (RunMetrics.Enabled && done.All(r => r.Overall.Low01.HasValue))
                    stack.Children.Add(Text(T("benchLow01",BenchMeanText(s,x => x.Low01.Value,false)),12.5,P("Muted")));
                if (done.Count >= 2) { var how = Text(T("benchSeriesHow"),12.5,P("Muted")); how.Margin = new Thickness(0,0,0,4); stack.Children.Add(how); }
            }
            if (s.Duration.HasValue) { var took = Text(BenchTook(s.Duration.Value),12.5,P("Muted")); took.Margin = new Thickness(0,0,0,4); stack.Children.Add(took); }
            if (s.Runs.Count > 0) { var warm = Text(T(s.Runs[0].Warm ? "benchWarmDone" : "benchColdDone"),12.5,P("Muted")); warm.Margin = new Thickness(0,0,0,4); stack.Children.Add(warm); }
            var stopped = s.Runs.LastOrDefault(r => r.Status != "complete");
            if (stopped != null) {
                var which = Text(T("benchRunOf",stopped.Round,s.Rounds),12.5,P("Muted"),600); which.Margin = new Thickness(0,10,0,4); stack.Children.Add(which);
                BenchStatus(stack,stopped);
            }
            stack.Children.Add(BenchSeriesTable(g,folder,s,close));
        }
        var shots = BenchShotsBox(folder,demo || folder == null ? Benchmark.Builtin : Benchmark.RouteOf(folder));
        if (shots != null) stack.Children.Add(shots);
        string noteHome = folder != null && !demo ? RunNote.Home(folder) : null;
        stack.Children.Add(RunNoteEditor(noteHome));
        var actions = new WrapPanel { Margin = new Thickness(0,20,0,0) };
        if (folder != null) {
            string where = folder;
            var open = Btn(T("benchOpenFolder"),delegate { Reveal(where); },"Primary",GlyphOf(0xE838));
            open.Margin = new Thickness(0,0,10,0); actions.Children.Add(open);
        }
        if (s != null && s.Done.Count > 0) {
            var copy = Btn(T("benchCopy"),delegate { Clipboard.SetText(BenchSeriesSummary(s,folder)); Toast(T("benchCopied"),null,"success"); },"Button",GlyphOf(0xE8C8));
            copy.Margin = new Thickness(0,0,10,0); actions.Children.Add(copy);
        }
        var past = Btn(T("benchHistory"),delegate { close(); ShowBenchHistory(g); },"Ghost",GlyphOf(0xE81C));
        past.Margin = new Thickness(0,0,10,0); actions.Children.Add(past);
        actions.Children.Add(Btn(T("close"),delegate { close(); },"Ghost"));
        stack.Children.Add(actions);
        card.Children.Add(face); FitDialog(card,face,stack,actions);
        shade.Children.Add(card);
        shade.MouseDown += (o,e) => { if (e.OriginalSource == shade) close(); };
        shade.KeyDown += (o,e) => { if (e.Key == System.Windows.Input.Key.Escape) { close(); e.Handled = true; } };
        overlay.Children.Add(shade);
        Motion.Enter(card,14);
    }
    FrameworkElement BenchSeriesTable(GameEntry g,string folder,Benchmark.Series s,Action close) {
        var table = new Grid { Margin = new Thickness(0,12,0,0) };
        foreach (var w in new[]{ 1.0, 1.0, 0.9, 0.9, 0.9, 0.9, 1.2 }) table.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(w,GridUnitType.Star) });
        string[] heads = { T("benchRunHead"), T("benchFps"), T("benchLow1"), "p95", "p99", T("benchOverHead"), T("benchHistoryStatus") };
        table.RowDefinitions.Add(new RowDefinition());
        for (int c = 0; c < heads.Length; c++) { var h = Text(heads[c],12.5,P("Muted"),600); Grid.SetColumn(h,c); table.Children.Add(h); }
        for (int k = 1; k <= s.Rounds; k++) {
            var r = s.Runs.FirstOrDefault(x => x.Round == k);
            var o = r != null ? r.Overall : null;
            bool complete = r != null && r.Status == "complete" && o != null;
            table.RowDefinitions.Add(new RowDefinition());
            string[] cells = { T("benchRunName",k), complete ? o.Fps.ToString("0.0",locale.Culture) : "—", complete && o.HasLow1 ? o.Low1.ToString("0.0",locale.Culture) : "—",
                complete ? o.P95.ToString("0.0",locale.Culture) + " ms" : "—", complete ? o.P99.ToString("0.0",locale.Culture) + " ms" : "—",
                complete ? o.Over100.ToString(locale.Culture) : "—" };
            var row = new List<FrameworkElement>();
            for (int c = 0; c < cells.Length; c++) {
                var t = Text(cells[c],13.5,P(complete ? "Ink" : "Muted")); t.Margin = new Thickness(0,7,0,0); t.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetColumn(t,c); Grid.SetRow(t,k); table.Children.Add(t); row.Add(t);
            }
            var badge = r == null ? BenchBadge(T("benchRunNotRun"),"Field","Faint") : complete ? BenchBadge(T("benchOutcome_complete"),"Field","Muted") :
                r.Failure == "crashed" ? BenchBadge(T("benchOutcome_crash"),"DangerSoft","Danger") : BenchBadge(T("benchOutcome_interrupted"),"AmberSoft","Amber");
            badge.Margin = new Thickness(0,7,0,0); Grid.SetColumn(badge,6); Grid.SetRow(badge,k); table.Children.Add(badge); row.Add(badge);
            if (r == null) continue;
            int round = k; var result = r;
            foreach (var cell in row) {
                cell.Cursor = System.Windows.Input.Cursors.Hand;
                cell.MouseLeftButtonUp += delegate {
                    close();
                    if (folder == null) { ShowBenchResults(g,null,result); return; }
                    string own = Benchmark.RoundFolder(folder,round);
                    if (demo) { ShowBenchResults(g,own,result); return; }
                    var record = BenchHistory.Read(own);
                    if (record != null) ShowBenchDetail(g,record); else ShowBenchResults(g,own,result);
                };
            }
        }
        return table;
    }
    string BenchSeriesSummary(Benchmark.Series s,string folder) {
        var first = folder != null && !demo ? BenchHistory.Read(Benchmark.RoundFolder(folder,1)) : null;
        string runs = String.Join(" · ",Enumerable.Range(1,s.Rounds).Select(k => {
            var r = s.Runs.FirstOrDefault(x => x.Round == k);
            return k + " " + (r != null && r.Status == "complete" && r.Overall != null ? r.Overall.Fps.ToString("0.0",locale.Culture) : "—");
        }));
        return BenchSummaryHead(s.Runs.Count > 0 && s.Runs[0].Warm,first) + Environment.NewLine +
            T("benchCopySeries",BenchMeanText(s,x => x.Fps),s.Done.Count,s.Rounds) + Environment.NewLine + T("benchCopyRuns",runs);
    }

    static Benchmark.Series DemoSeries(bool stop = false) {
        double longer = DemoLonger;
        var s = new Benchmark.Series { Folder = @"%APPDATA%\Kelvaroq\benchmarks\20261207-190000", Rounds = 3, Duration = Math.Round(stop ? 1012 + 2 * longer : 1561 + 4 * longer) };
        var fps = new[]{ 59.4, 58.7, 59.9 };
        for (int k = 1; k <= (stop ? 2 : 3); k++) {
            var r = DemoResult();
            double scale = fps[k - 1] / r.Overall.Fps;
            r.Overall.Fps = fps[k - 1]; r.Overall.Low1 = Math.Round(r.Overall.Low1 * scale,1); r.Overall.P95 = Math.Round(r.Overall.P95 / scale,1); r.Overall.P99 = Math.Round(r.Overall.P99 / scale,1);
            foreach (var z in r.Zones) { z.Fps = Math.Round(z.Fps * scale,1); z.Low1 = Math.Round(z.Low1 * scale,1); }
            r.Round = k; r.Rounds = 3; r.Warm = true; r.Duration = Math.Round(452 + k * 3 + longer);
            if (stop && k == 2) {
                r.Status = "failed"; r.Failure = "plugin"; r.FailureCause = "flight_position_mismatch";
                r.FailureZone = 3; r.FailurePass = 13; r.FailureSeconds = 41.2; r.Measured = 2; r.Duration = 274;
                r.Zones.RemoveRange(2,r.Zones.Count - 2); r.Series.RemoveRange(2,r.Series.Count - 2);
            }
            s.Runs.Add(r);
        }
        return s;
    }
    static List<BenchRecord> DemoSeriesHistory(List<BenchRecord> before) {
        var list = new List<BenchRecord>(before);
        var model = before.First(r => r.Complete);
        var start = before.Max(r => r.At).AddDays(1);
        var series = DemoSeries();
        foreach (var run in series.Runs) {
            var at = start.AddSeconds(run.Round * 455);
            var r = new BenchRecord { Folder = @"%APPDATA%\Kelvaroq\benchmarks\20261207-190000\run-" + run.Round.ToString(CultureInfo.InvariantCulture), Status = "complete",
                Launcher = "0.3.1-test.18", At = at, Warm = true, Quiet = true, Duration = run.Duration, Fps = run.Overall.Fps, Low1 = run.Overall.Low1, P95 = run.Overall.P95,
                P99 = run.Overall.P99, Over100 = run.Overall.Over100, Worst = run.Overall.Worst, Series = "20261207-190000", Round = run.Round, Rounds = series.Rounds };
            r.Zones = run.Zones.Select(z => z == null ? (double?)null : z.Fps).ToArray(); r.Route = DemoRoute.Name;
            r.Settings = new Dictionary<string,object>(model.Settings);
            r.Settings["launcher"] = "0.3.1-test.18"; r.Settings["started_utc"] = at.ToString("o",CultureInfo.InvariantCulture);
            list.Add(r);
        }
        return list.OrderByDescending(r => r.At).ToList();
    }
}
}
