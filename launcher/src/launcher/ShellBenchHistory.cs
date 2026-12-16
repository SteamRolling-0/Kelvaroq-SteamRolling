// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    Grid BenchSheet(double width,out StackPanel stack,out Action close,bool fitWidth = false) {
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { VerticalAlignment = VerticalAlignment.Center };
        if (fitWidth) card.MaxWidth = width;
        else { card.Width = width; card.HorizontalAlignment = HorizontalAlignment.Center; }
        var face = DialogFace(card,new Thickness(28,24,28,22));
        var content = new StackPanel();
        card.Children.Add(face); FitDialog(card,face,content);
        shade.Children.Add(card);
        Action closing = delegate { overlay.Children.Remove(shade); };
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) closing(); };
        shade.KeyDown += (s,e) => { if (e.Key == System.Windows.Input.Key.Escape) { closing(); e.Handled = true; } };
        overlay.Children.Add(shade);
        Motion.Enter(card,14);
        stack = content; close = closing;
        return shade;
    }
    Border BenchBadge(string text,string fill,string ink) {
        return new Border { Background = P(fill), Padding = new Thickness(7,1,7,2), VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Left,
            Child = new TextBlock { Text = text, FontSize = 11.5, FontWeight = FontWeights.SemiBold, Foreground = P(ink) } };
    }
    string BenchSettingsLine(BenchRecord r) {
        var parts = new List<string>();
        int zone = Benchmark.SelectedZone(r.Settings);
        if (zone > 0) parts.Add(T("benchZoneName",zone));
        string up = r.Setting("upscaler");
        if (up != null) parts.Add(up == "off" ? "TAA" : up.ToUpperInvariant() + (r.Setting("upscaler_mode") != null ? " " + BenchValue("upscaler_mode",r.Setting("upscaler_mode")) : ""));
        string fg = r.Setting("frame_generation");
        if (fg != null) parts.Add(fg == "off" ? T("benchFgOff") : "FG " + BenchFgWords(fg,r.Setting("frame_multiplier"),r.Setting("frame_generator")));
        string rt = r.Setting("ray_tracing");
        if (rt != null) parts.Add("RT " + BenchValue("ray_tracing",rt));
        return parts.Count == 0 ? "—" : String.Join(" · ",parts);
    }
    internal static string BenchFgWords(string fg,string multiplier,string generator) {
        string amount = multiplier != null ? multiplier + "×" : fg == "dynamic" ? "dyn" : fg.Replace("x","×");
        return (generator == "dlss" || generator == "fsr" || generator == "xess" ? GameMenu.Choice(generator,"en") + " " : "") + amount;
    }
    string BenchConsole(BenchRecord r) {
        string c = r.Setting("console");
        return c == null ? "—" : c == "series-s" ? "Series S" : "Series X";
    }
    string BenchValue(string key,string value) {
        if (value == null) return "—";
        switch (key) {
            case "console": return value == "series-s" ? "Series S" : "Series X";
            case "pure": case "warmup_pass": return T(value == "True" || value == "true" ? "benchYes" : "benchNo");
            case "engine": return value.Length > 8 ? value.Substring(0,8) : value;
            case "save_sha256": return value.Length > 12 ? value.Substring(0,12) : value;
            case "save": return T("benchSaveChoice_" + (value == "own" || value == "imported" ? value : "bundled"));
            case "upscaler_mode": return value.Length > 0 ? Char.ToUpperInvariant(value[0]) + value.Substring(1).Replace('_',' ') : value;
            case "frame_generator": return value == "dlss" || value == "fsr" || value == "xess" ? GameMenu.Choice(value,"en") : value;
            case "frame_rate_cap": return value == "0" ? T("benchNo") : value == "30" ? T("benchCapTitle") : value;
            default: return value;
        }
    }
    string BenchDuration(double? seconds) {
        if (!seconds.HasValue) return "—";
        int s = (int)Math.Round(seconds.Value);
        return (s / 60).ToString(locale.Culture) + ":" + (s % 60).ToString("00",locale.Culture);
    }
    Border BenchOutcome(BenchRecord r) {
        switch (r.Outcome) {
            case "complete": return BenchBadge(T("benchOutcome_complete"),"Field","Muted");
            case "crash": return BenchBadge(T("benchOutcome_crash"),"DangerSoft","Danger");
            default: return BenchBadge(T("benchOutcome_interrupted"),"AmberSoft","Amber");
        }
    }

    internal const string HistoryFooterSwitch = "KELVAROQ_HISTORY_FOOTER";
    internal static bool HistoryFooterEnabled { get { return Product.Enabled(HistoryFooterSwitch); } }

    sealed class HistoryActionSlot : Decorator {
        protected override Size MeasureOverride(Size available) {
            var size = base.MeasureOverride(available);
            double scale = VisualTreeHelper.GetDpi(this).DpiScaleY;
            return new Size(size.Width,size.Height + Math.Ceiling(Theme.RingRoom * scale) / scale);
        }
        protected override Size ArrangeOverride(Size final) {
            Child.Arrange(new Rect(0,0,final.Width,Child.DesiredSize.Height));
            return final;
        }
    }

    void ShowBenchHistory(GameEntry g) {
        StackPanel stack; Action close;
        bool footer = HistoryFooterEnabled;
        BenchSheet(1000,out stack,out close,footer);
        if (footer) {
            var m = stack.Margin;
            stack.Margin = new Thickness(m.Left,m.Top,m.Right,m.Bottom - Theme.RingRoom);
        }
        var title = new DockPanel { Margin = new Thickness(0,0,0,4) };
        title.Children.Add(Heading(T("benchHistoryTitle"),21,P("Ink")));
        stack.Children.Add(title);
        var top = new DockPanel { Margin = new Thickness(0,4,0,14) };
        var filter = new StackPanel { Orientation = Orientation.Horizontal, Visibility = Visibility.Collapsed, Margin = new Thickness(16,0,0,0), VerticalAlignment = VerticalAlignment.Center };
        DockPanel.SetDock(filter,Dock.Right); top.Children.Add(filter);
        var hint = Text(T("benchHistoryHint"),12.5,P("Muted")); top.Children.Add(hint);
        stack.Children.Add(top);
        var body = new StackPanel();
        stack.Children.Add(body);
        var waiting = Text(T("benchHistoryReading"),13,P("Muted")); body.Children.Add(waiting);
        var actions = new WrapPanel { Margin = new Thickness(0,18,0,0) };
        Func<Button,UIElement> slot = button => footer ? (UIElement)new HistoryActionSlot { Child = button } : button;
        var selected = new List<BenchRecord>();
        var compare = Btn(T("benchCompare"),null,"Primary",GlyphOf(0xE8F3));
        compare.IsEnabled = false; compare.Margin = new Thickness(0,0,10,0);
        compare.Click += delegate { if (selected.Count == 2) { close(); var two = selected.OrderBy(x => x.At).ToList(); ShowBenchCompare(g,two[0],two[1]); } };
        actions.Children.Add(slot(compare));
        var export = Btn(T("benchHistoryExport"),null,"Button",GlyphOf(0xE896));
        export.IsEnabled = false; export.Margin = new Thickness(0,0,10,0);
        var exportSlot = slot(export);
        actions.Children.Add(exportSlot);
        actions.Children.Add(slot(Btn(T("close"),delegate { close(); },"Ghost")));
        stack.Children.Add(actions);
        string shot = demo ? benchShot : null; benchShot = null;
        bool preview = shot == "bench-history-seven";
        Action<List<BenchRecord>> fill = runs => {
            body.Children.Remove(waiting);
            if (runs.Count == 0) { body.Children.Add(Text(T("benchHistoryEmpty"),13,P("Muted"))); return; }
            body.Children.Add(BenchTrend(runs.Where(r => r.Complete).OrderBy(r => r.At).ToList(),shot == "bench-history-point" ? 3 : -1));
            var table = new Border();
            body.Children.Add(table);
            bool hide = shot != "bench-history-all";
            Action list = delegate { table.Child = BenchRuns(g,BenchHistory.Listed(runs,hide),selected,compare,close); };
            int interrupted = runs.Count(r => r.Outcome == "interrupted");
            if (interrupted > 0) {
                string name = T("benchHideInterrupted",interrupted);
                var toggle = Switch(name,hide,true,on => { hide = on; list(); });
                var label = Text(name,12.5,P("Muted")); label.Margin = new Thickness(0,0,10,0); label.Cursor = System.Windows.Input.Cursors.Hand;
                label.MouseLeftButtonUp += delegate { toggle.IsChecked = !hide; hide = !hide; list(); };
                filter.Children.Add(label); filter.Children.Add(toggle);
                filter.Visibility = Visibility.Visible;
            }
            list();
            export.IsEnabled = !demo || preview;
            if (demo) return;
            export.Click += delegate {
                try {
                    string path = Path.Combine(Benchmark.Runs(home),"history.csv");
                    Files.WriteAtomic(path,BenchHistory.Csv(runs));
                    Toast(T("benchHistoryExported"),Product.Shown(path),"success");
                    Reveal(Benchmark.Runs(home));
                } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; Toast(T("benchFailedTitle"),locale.Error(e),"error"); }
            };
        };
        if (preview) {
            root.UpdateLayout();
            fill(DemoFooterHistory());
            return;
        }
        if (demo && shot == "bench-history-empty") { fill(new List<BenchRecord>()); return; }
        if (demo) { fill(shot == "bench-history-old" ? DemoBenchHistoryOld() : shot == "bench-history-series" ? DemoSeriesHistory(DemoBenchHistory())
            : shot == "bench-history-cards" ? DemoBenchHistoryCards() : DemoBenchHistory()); return; }
        Task.Run(() => BenchHistory.Load(Benchmark.Runs(home),200,true))
            .ContinueWith(t => fill(t.IsFaulted ? new List<BenchRecord>() : t.Result),TaskScheduler.FromCurrentSynchronizationContext());
    }
    string benchShot;
    static readonly string[] FooterShots = { "bench-history-seven", "bench-history-empty" };
    static readonly string[] BenchShots = new[]{ "bench-history-old", "bench-history-point", "bench-history-all", "bench-history-series", "bench-history-cards" }
        .Concat(FooterShots).ToArray();
    void CaptureHistory(string shot) {
        benchShot = shot;
        ShowBenchHistory(current);
    }
    FrameworkElement BenchTrend(List<BenchRecord> runs,int pin = -1) {
        var box = new StackPanel { Margin = new Thickness(0,0,0,16) };
        var legend = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,0,0,6) };
        foreach (var item in new[]{ new KeyValuePair<string,string>("benchFps","AccentLine"), new KeyValuePair<string,string>("benchLow1","Amber") }) {
            legend.Children.Add(new System.Windows.Shapes.Rectangle { Width = 14, Height = 3, Fill = P(item.Value), VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,6,0) });
            var word = Text(T(item.Key),12,P("Muted")); word.Margin = new Thickness(0,0,18,0); legend.Children.Add(word);
        }
        box.Children.Add(legend);
        if (runs.Count < 2) { box.Children.Add(Text(T("benchTrendFew"),12.5,P("Muted"))); return box; }
        const double W = 940, H = 160, left = 40, right = 14, top = 20, bottom = 10;
        var canvas = new Canvas { Width = W, Height = H, ClipToBounds = true, HorizontalAlignment = HorizontalAlignment.Left, Background = P("Field") };
        var values = runs.SelectMany(r => new[]{ r.Fps, r.Low1 }).Where(v => v.HasValue).Select(v => v.Value).ToList();
        var ticks = BenchHistory.Ticks(values.Min(),values.Max());
        double lo = ticks[0], hi = ticks[ticks.Length - 1];
        Func<int,double> x = i => left + 8 + i * (W - left - 8 - right) / (runs.Count - 1);
        Func<double,double> y = v => top + (hi - v) / (hi - lo) * (H - top - bottom);
        foreach (var v in ticks) {
            canvas.Children.Add(new System.Windows.Shapes.Line { X1 = left, X2 = W - right, Y1 = y(v), Y2 = y(v), Stroke = P("Edge"), StrokeThickness = 1 });
            var label = Text(v.ToString("0",locale.Culture),11,P("Faint")); label.Width = left - 10; label.TextAlignment = TextAlignment.Right;
            Canvas.SetLeft(label,0); Canvas.SetTop(label,y(v) - 8); canvas.Children.Add(label);
        }
        for (int i = 1; i < runs.Count; i++) {
            if (runs[i].Version == runs[i - 1].Version) continue;
            double at = (x(i - 1) + x(i)) / 2;
            canvas.Children.Add(new System.Windows.Shapes.Line { X1 = at, X2 = at, Y1 = 0, Y2 = H, Stroke = P("Faint"), StrokeThickness = 1, StrokeDashArray = new DoubleCollection{ 3,3 } });
            var name = Text(runs[i].Version ?? "?",11,P("Muted")); Canvas.SetLeft(name,at + 4); Canvas.SetTop(name,2); canvas.Children.Add(name);
        }
        var guide = new System.Windows.Shapes.Line { Y1 = 0, Y2 = H, Stroke = P("EdgeStrong"), StrokeThickness = 1, Visibility = Visibility.Collapsed, IsHitTestVisible = false };
        canvas.Children.Add(guide);
        foreach (var serie in new[]{ new KeyValuePair<Func<BenchRecord,double?>,string>(r => r.Fps,"AccentLine"), new KeyValuePair<Func<BenchRecord,double?>,string>(r => r.Low1,"Amber") }) {
            var line = new System.Windows.Shapes.Polyline { Stroke = P(serie.Value), StrokeThickness = 2, StrokeLineJoin = PenLineJoin.Round, IsHitTestVisible = false };
            for (int i = 0; i < runs.Count; i++) {
                var v = serie.Key(runs[i]);
                if (!v.HasValue) continue;
                line.Points.Add(new Point(x(i),y(v.Value)));
                var dot = new System.Windows.Shapes.Rectangle { Width = 6, Height = 6, Fill = P(serie.Value), IsHitTestVisible = false };
                Canvas.SetLeft(dot,x(i) - 3); Canvas.SetTop(dot,y(v.Value) - 3); canvas.Children.Add(dot);
            }
            canvas.Children.Add(line);
        }
        var bubble = new Border { Background = P("Surface"), BorderBrush = P("EdgeStrong"), BorderThickness = new Thickness(1), Padding = new Thickness(10,7,10,8),
            Visibility = Visibility.Collapsed, IsHitTestVisible = false };
        int shown = -1;
        Action place = delegate {
            if (shown < 0) return;
            double at = x(shown), width = bubble.ActualWidth;
            Canvas.SetLeft(bubble,at + 12 + width <= W - 4 ? at + 12 : Math.Max(4,at - 12 - width));
            Canvas.SetTop(bubble,top);
        };
        bubble.SizeChanged += delegate { place(); };
        Action<int> show = i => {
            shown = i;
            var r = runs[i];
            var lines = new StackPanel();
            lines.Children.Add(Text(locale.BenchDate(r.At),12,P("Ink"),600));
            var version = Text(r.Version ?? "—",11.5,P("Muted")); version.Margin = new Thickness(0,1,0,5); lines.Children.Add(version);
            foreach (var figure in new[]{ new { Key = "benchFps", Brush = "AccentLine", Value = r.Fps }, new { Key = "benchLow1", Brush = "Amber", Value = r.Low1 } }) {
                var row = new DockPanel { Margin = new Thickness(0,1,0,0) };
                var mark = new System.Windows.Shapes.Rectangle { Width = 8, Height = 8, Fill = P(figure.Brush), Margin = new Thickness(0,0,7,0), VerticalAlignment = VerticalAlignment.Center };
                row.Children.Add(mark);
                var value = Text(figure.Value.HasValue ? figure.Value.Value.ToString("0.0",locale.Culture) : "—",12,P("Ink"),600); value.Margin = new Thickness(14,0,0,0);
                DockPanel.SetDock(value,Dock.Right); row.Children.Add(value);
                row.Children.Add(Text(T(figure.Key),12,P("Muted")));
                lines.Children.Add(row);
            }
            bubble.Child = lines;
            guide.X1 = guide.X2 = x(i); guide.Visibility = Visibility.Visible;
            bubble.Visibility = Visibility.Visible;
            place();
        };
        Action hide = delegate { shown = -1; guide.Visibility = Visibility.Collapsed; bubble.Visibility = Visibility.Collapsed; };
        double half = (W - left - 8 - right) / (runs.Count - 1) / 2;
        for (int i = 0; i < runs.Count; i++) {
            int at = i;
            var band = new System.Windows.Shapes.Rectangle { Width = 2 * half, Height = H, Fill = Brushes.Transparent };
            var r = runs[i];
            System.Windows.Automation.AutomationProperties.SetName(band,locale.BenchDate(r.At) + ", " + (r.Version ?? "") + ", " + T("benchFps") + " " +
                (r.Fps.HasValue ? r.Fps.Value.ToString("0.0",locale.Culture) : "—") + ", " + T("benchLow1") + " " + (r.Low1.HasValue ? r.Low1.Value.ToString("0.0",locale.Culture) : "—"));
            band.MouseEnter += delegate { show(at); };
            band.MouseLeave += delegate { if (shown == at) hide(); };
            Canvas.SetLeft(band,x(i) - half); Canvas.SetTop(band,0); canvas.Children.Add(band);
        }
        canvas.Children.Add(bubble);
        if (pin >= 0 && pin < runs.Count) show(pin);
        System.Windows.Automation.AutomationProperties.SetName(canvas,T("benchTrend"));
        box.Children.Add(canvas);
        return box;
    }
    sealed class BenchColumn {
        internal string Key, Head; internal double Share; internal bool Figure; internal Func<BenchRecord,string> Cell;
    }
    static string BenchCard(BenchRecord r) {
        string gpu = r.Setting("gpu");
        if (gpu == null) return "—";
        foreach (var word in new[]{ "NVIDIA ", "GeForce ", "AMD ", "Radeon ", "Intel(R) ", "(TM)", "(R)" }) gpu = gpu.Replace(word,"");
        return gpu.Trim().Length > 0 ? gpu.Trim() : r.Setting("gpu");
    }
    FrameworkElement BenchRuns(GameEntry g,List<BenchRecord> runs,List<BenchRecord> selected,Button compare,Action close) {
        var box = new StackPanel();
        if (runs.Count == 0) { box.Children.Add(Text(T("benchHistoryAllHidden"),13,P("Muted"))); return box; }
        var lines = new List<BenchRecord>();
        foreach (var r in runs.Take(60)) {
            if (r.Series == null) { lines.Add(r); continue; }
            if (lines.Any(x => x.Series == r.Series)) continue;
            string id = r.Series;
            lines.AddRange(runs.Take(60).Where(x => x.Series == id).OrderBy(x => x.Round));
        }
        Func<double?,bool,string> real = (v,shown) => v.HasValue && shown ? v.Value.ToString("0.0",locale.Culture) : "—";
        var columns = new List<BenchColumn> {
            new BenchColumn { Key = "when", Head = T("benchHistoryWhen"), Share = 1.45, Cell = r => r.Series != null ? T(r.Configs ? "benchCfgOf" : "benchRunOf",r.Round,r.Rounds) : locale.BenchDate(r.At) },
            new BenchColumn { Key = "version", Head = T("benchVersion"), Share = 1.25, Cell = r => r.Version ?? "—" },
            new BenchColumn { Key = "console", Head = T("benchConsole"), Share = 0.8, Cell = BenchConsole },
            new BenchColumn { Key = "settings", Head = T("benchHistorySettings"), Share = 1.9, Cell = BenchSettingsLine },
            new BenchColumn { Key = "card", Head = T("benchSet_gpu"), Share = 1.1, Cell = BenchCard },
            new BenchColumn { Key = "fps", Head = T("benchFps"), Share = 0.85, Figure = true, Cell = r => real(r.Fps,r.Complete) },
            new BenchColumn { Key = "low1", Head = T("benchLow1"), Share = 0.75, Figure = true, Cell = r => real(r.Low1,r.Complete) },
            new BenchColumn { Key = "over", Head = T("benchOverHead"), Share = 0.75, Figure = true, Cell = r => r.Over100.HasValue && r.Complete ? r.Over100.Value.ToString(locale.Culture) : "—" },
            new BenchColumn { Key = "duration", Head = T("benchDurationHead"), Share = 0.75, Figure = true, Cell = r => BenchDuration(r.Duration) } };
        columns = columns.Where(c => BenchHistory.Shows(lines,c.Key)).ToList();
        Func<Grid> grid = () => {
            var gr = new Grid();
            gr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(32) });
            foreach (var c in columns) gr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(c.Share,GridUnitType.Star) });
            gr.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.1,GridUnitType.Star) });
            return gr;
        };
        var heads = grid();
        Action<string,int,bool> head = (text,at,figure) => {
            var h = Text(text,12,P("Muted"),600); h.VerticalAlignment = VerticalAlignment.Bottom;
            h.Margin = new Thickness(0,0,figure ? 16 : 8,0); h.TextAlignment = figure ? TextAlignment.Right : TextAlignment.Left;
            Grid.SetColumn(h,at); heads.Children.Add(h);
        };
        for (int c = 0; c < columns.Count; c++) head(columns[c].Head,c + 1,columns[c].Figure);
        head(T("benchHistoryStatus"),columns.Count + 1,false);
        var headings = new Border { Child = heads, BorderBrush = P("Edge"), BorderThickness = new Thickness(0,0,0,1), Padding = new Thickness(0,0,0,7) };
        box.Children.Add(headings);
        var rows = new StackPanel();
        var ticks = new Dictionary<BenchRecord,CheckBox>();
        BenchRecord previous = null;
        foreach (var r in lines) {
            var run = r;
            if (r.Series != null && (previous == null || previous.Series != r.Series)) rows.Children.Add(BenchSeriesRow(g,r,lines.Where(x => x.Series == run.Series).ToList(),columns.Count,grid,close));
            previous = r;
            var line = grid();
            var row = new Border { Child = r.Series == null ? WithNoteLine(line,r.Note,r.PrepIncomplete) : line, Background = Brushes.Transparent, MinHeight = 32,
                Cursor = System.Windows.Input.Cursors.Hand };
            row.MouseEnter += delegate { row.Background = P("Field"); };
            row.MouseLeave += delegate { row.Background = Brushes.Transparent; };
            var tick = new CheckBox { IsEnabled = r.Complete, VerticalAlignment = VerticalAlignment.Center, IsChecked = selected.Contains(r), Cursor = System.Windows.Input.Cursors.Arrow,
                ToolTip = r.Complete ? T("benchCompareTick") : T("benchCompareOnlyComplete") };
            ToolTipService.SetShowOnDisabled(tick,true);
            tick.Checked += delegate {
                if (!selected.Contains(run)) selected.Add(run);
                if (selected.Count > 2) { var first = selected[0]; selected.RemoveAt(0); CheckBox other; if (ticks.TryGetValue(first,out other)) other.IsChecked = false; }
                compare.IsEnabled = selected.Count == 2;
            };
            tick.Unchecked += delegate { selected.Remove(run); compare.IsEnabled = selected.Count == 2; };
            ticks[run] = tick;
            line.Children.Add(tick);
            for (int c = 0; c < columns.Count; c++) {
                string cell = columns[c].Cell(r);
                var t = Text(cell,13,P(r.Complete ? "Ink" : "Muted"));
                t.TextWrapping = TextWrapping.NoWrap; t.TextTrimming = TextTrimming.CharacterEllipsis;
                t.Margin = new Thickness(columns[c].Key == "when" && r.Series != null ? 14 : 0,0,columns[c].Figure ? 16 : 8,0); t.TextAlignment = columns[c].Figure ? TextAlignment.Right : TextAlignment.Left;
                if (columns[c].Key == "settings" || columns[c].Key == "card" || columns[c].Key == "version") t.ToolTip = columns[c].Key == "card" ? r.Setting("gpu") : cell;
                FrameworkElement placed = t;
                if (columns[c].Key == "card" && r.Setting("gpu") != null) {
                    string maker = BrandMarks.HardwareBrand(r.Setting("gpu"));
                    t.Text = BrandMarks.Shown(cell,maker);
                    var margin = t.Margin; t.Margin = new Thickness(0);
                    placed = Branded(t,maker,true); placed.Margin = margin;
                }
                Grid.SetColumn(placed,c + 1); line.Children.Add(placed);
            }
            var badge = BenchOutcome(r);
            if (!r.Complete && r.Failure != null) badge.ToolTip = r.Failure == "plugin" ? r.FailureCause : r.Failure;
            Grid.SetColumn(badge,columns.Count + 1); line.Children.Add(badge);
            row.MouseLeftButtonUp += (s,e) => {
                for (var d = e.OriginalSource as DependencyObject; d != null && d != row; d = d is Visual ? VisualTreeHelper.GetParent(d) : LogicalTreeHelper.GetParent(d)) if (d == tick) return;
                close(); ShowBenchDetail(g,run);
            };
            rows.Children.Add(row);
        }
        var scroll = new ScrollViewer { Content = rows, MaxHeight = 288, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Margin = new Thickness(0,4,0,0) };
        scroll.ScrollChanged += delegate {
            double bar = scroll.ComputedVerticalScrollBarVisibility == Visibility.Visible ? Math.Max(0,scroll.ActualWidth - scroll.ViewportWidth) : 0;
            if (Math.Abs(headings.Margin.Right - bar) > 0.5) headings.Margin = new Thickness(0,0,bar,0);
        };
        box.Children.Add(scroll);
        return box;
    }
    FrameworkElement BenchSeriesRow(GameEntry g,BenchRecord first,List<BenchRecord> runs,int columns,Func<Grid> grid,Action close) {
        var line = grid();
        var done = runs.Where(r => r.Complete).Select(r => r.Fps.Value).ToList();
        var mean = Benchmark.MeanOf(done); var sd = Benchmark.SpreadOf(done);
        string text = T(first.Configs ? "benchCfgRow" : "benchSeriesRow",first.Rounds,locale.BenchDate(runs.Min(r => r.At)));
        if (mean.HasValue && !first.Configs) text += " · " + T("benchSeriesFps",mean.Value.ToString("0.0",locale.Culture) + (sd.HasValue ? " ± " + sd.Value.ToString("0.0",locale.Culture) : ""));
        var t = Text(text,13,P("Ink"),600); t.TextWrapping = TextWrapping.NoWrap; t.TextTrimming = TextTrimming.CharacterEllipsis; t.VerticalAlignment = VerticalAlignment.Center;
        Grid.SetColumn(t,1); Grid.SetColumnSpan(t,columns); line.Children.Add(t);
        var row = new Border { Child = WithNoteLine(line,first.Note,first.PrepIncomplete), Background = Brushes.Transparent, MinHeight = 32, Cursor = System.Windows.Input.Cursors.Hand,
            Margin = new Thickness(0,4,0,0) };
        row.MouseEnter += delegate { row.Background = P("Field"); };
        row.MouseLeave += delegate { row.Background = Brushes.Transparent; };
        string session = Path.GetDirectoryName(first.Folder);
        Action open = delegate {
            close();
            if (first.Configs) { if (demo) ShowBenchConfigs(g,DemoConfigs().Folder,DemoConfigs(),DemoConfigsResults()); else ShowBenchConfigs(g,session); return; }
            if (demo) { ShowBenchSeries(g,session,DemoSeries()); return; }
            Benchmark.Series series = null;
            try { series = Benchmark.ReadSeries(session); } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is FormatException || e is InvalidCastException || e is OverflowException)) throw; }
            ShowBenchSeries(g,session,series);
        };
        row.MouseLeftButtonUp += delegate { open(); };
        return row;
    }
    FrameworkElement WithNoteLine(FrameworkElement line,string note,bool prepIncomplete = false) {
        if (String.IsNullOrEmpty(note) && !prepIncomplete) return line;
        var both = new StackPanel();
        both.Children.Add(line);
        if (prepIncomplete) { var prep = Line(T("benchPrepIncomplete"),12,P("Amber")); prep.Margin = new Thickness(32,0,8,String.IsNullOrEmpty(note) ? 6 : 0); both.Children.Add(prep); }
        if (String.IsNullOrEmpty(note)) return both;
        var words = Line(RunNote.OneLine(note),12,P("Muted"));
        words.Margin = new Thickness(32,0,8,6); words.ToolTip = note;
        both.Children.Add(words);
        return both;
    }
    void ShowBenchDetail(GameEntry g,BenchRecord r) {
        if (demo) { ShowBenchResults(g,r.Folder,DemoResult(),r); return; }
        Benchmark.Result again = null;
        try { again = Benchmark.Compute(r.Folder); } catch (Exception e) { if (!(Diagnostics.Unavailable(e) || e is FormatException || e is OverflowException)) throw; }
        ShowBenchResults(g,r.Folder,again,r);
    }
    FrameworkElement BenchSettingsGrid(BenchRecord r) {
        var box = new StackPanel { Margin = new Thickness(0,16,0,0) };
        box.Children.Add(Text(T("benchHistorySettings"),13.5,P("Ink"),600));
        var grid = new Grid { Margin = new Thickness(0,6,0,0) };
        for (int c = 0; c < 4; c++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(c % 2 == 0 ? 1.1 : 1.4,GridUnitType.Star) });
        var keys = BenchHistory.Shown.Where(k => r.Setting(k) != null).ToList();
        int rows = (keys.Count + 1) / 2;
        for (int i = 0; i < rows; i++) grid.RowDefinitions.Add(new RowDefinition());
        for (int i = 0; i < keys.Count; i++) {
            int col = i < rows ? 0 : 2, at = i < rows ? i : i - rows;
            var label = Text(T("benchSet_" + keys[i]),12.5,P("Muted")); label.Margin = new Thickness(0,3,8,0);
            string shown = keys[i] == "frame_generation" && r.Setting("frame_generation") != "off"
                ? BenchFgWords(r.Setting("frame_generation"),r.Setting("frame_multiplier"),r.Setting("frame_generator")) : BenchValue(keys[i],r.Setting(keys[i]));
            var value = Text(shown,12.5,P("Ink")); value.Margin = new Thickness(0,3,12,0); value.TextTrimming = TextTrimming.CharacterEllipsis;
            FrameworkElement cell = value;
            string maker = keys[i] == "gpu" ? BrandMarks.HardwareBrand(r.Setting("gpu")) : null;
            if (maker != null) {
                value.Text = BrandMarks.Shown(shown,maker); value.Margin = new Thickness(0);
                cell = Branded(value,maker); cell.Margin = new Thickness(0,3,12,0);
            }
            Grid.SetColumn(label,col); Grid.SetRow(label,at); Grid.SetColumn(cell,col + 1); Grid.SetRow(cell,at);
            grid.Children.Add(label); grid.Children.Add(cell);
        }
        box.Children.Add(grid);
        return box;
    }
    void ShowBenchCompare(GameEntry g,BenchRecord a,BenchRecord b) {
        StackPanel stack; Action close;
        BenchSheet(860,out stack,out close);
        stack.Children.Add(Heading(T("benchCompareTitle"),21,P("Ink")));
        var table = new Grid { Margin = new Thickness(0,14,0,0) };
        foreach (var w in new[]{ 1.3, 1.2, 1.2, 0.9 }) table.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(w,GridUnitType.Star) });
        int row = 0;
        Action<string,string,string,string,string,bool> line = (label,va,vb,change,tone,strong) => {
            table.RowDefinitions.Add(new RowDefinition());
            var cells = new[]{ label, va, vb, change };
            for (int c = 0; c < 4; c++) {
                var t = Text(cells[c],c == 0 ? 12.5 : 13.5,P(c == 0 ? "Muted" : c == 3 ? tone : "Ink"),strong || c == 3 ? 600 : 400);
                t.Margin = new Thickness(0,5,8,0); t.TextTrimming = TextTrimming.CharacterEllipsis; Grid.SetColumn(t,c); Grid.SetRow(t,row); table.Children.Add(t);
            }
            row++;
        };
        Func<BenchRecord,string> head = r => locale.BenchDate(r.At) + Environment.NewLine + (r.Version ?? "—") + " · " + BenchConsole(r) + Environment.NewLine + BenchSettingsLine(r);
        line("",head(a),head(b),T("benchChangeHead"),"Muted",true);
        Action<string,double?,double?,string,bool> figure = (label,va,vb,format,higher) => {
            string change = "—", tone = "Muted";
            if (va.HasValue && vb.HasValue && va.Value != 0) {
                double pct = (vb.Value - va.Value) / Math.Abs(va.Value) * 100;
                change = pct.ToString("+0.0;-0.0;0.0",locale.Culture) + " %";
                bool better = higher ? pct > 0 : pct < 0;
                tone = Math.Abs(pct) < BenchHistory.WarmNoise ? "Muted" : better ? "Teal" : "Danger";
            }
            line(label,va.HasValue ? va.Value.ToString(format,locale.Culture) : "—",vb.HasValue ? vb.Value.ToString(format,locale.Culture) : "—",change,tone,false);
        };
        figure(T("benchFps"),a.Fps,b.Fps,"0.0",true);
        figure(T("benchLow1"),a.Low1,b.Low1,"0.0",true);
        figure("p95 (ms)",a.P95,b.P95,"0.0",false);
        figure("p99 (ms)",a.P99,b.P99,"0.0",false);
        figure(T("benchOverHead"),a.Over100,b.Over100,"0",false);
        var named = demo ? DemoRoute : b.Folder == null ? Benchmark.Builtin : Benchmark.RouteOf(b.Folder);
        for (int z = 0; z < Math.Max(a.Zones.Length,b.Zones.Length); z++)
            figure(ZoneName(named,z + 1),z < a.Zones.Length ? a.Zones[z] : null,z < b.Zones.Length ? b.Zones[z] : null,"0.0",true);
        line(T("benchDurationHead"),BenchDuration(a.Duration),BenchDuration(b.Duration),"","Muted",false);
        if (a.PrepIncomplete || b.PrepIncomplete)
            line(T("warmTitle"),a.PrepIncomplete ? T("benchPrepIncomplete") : "—",b.PrepIncomplete ? T("benchPrepIncomplete") : "—","","Muted",false);
        if (a.Note != null || b.Note != null) {
            table.RowDefinitions.Add(new RowDefinition());
            var noteHead = Text(T("benchRunNote"),12.5,P("Muted")); noteHead.Margin = new Thickness(0,5,8,0); noteHead.VerticalAlignment = VerticalAlignment.Top;
            Grid.SetRow(noteHead,row); table.Children.Add(noteHead);
            int noteAt = 1;
            foreach (var note in new[]{ a.Note, b.Note }) {
                var said = Text(note ?? "—",12.5,P(note != null ? "Ink" : "Muted"));
                said.Margin = new Thickness(0,5,8,0); said.VerticalAlignment = VerticalAlignment.Top; said.MaxHeight = 54; said.TextTrimming = TextTrimming.CharacterEllipsis;
                if (note != null) said.ToolTip = note;
                Grid.SetRow(said,row); Grid.SetColumn(said,noteAt++); table.Children.Add(said);
            }
            row++;
        }
        stack.Children.Add(table);
        var diffs = BenchHistory.AllDifferences(a,b);
        var title = Text(T("benchCompareSettings"),13.5,P("Ink"),600); title.Margin = new Thickness(0,16,0,4); stack.Children.Add(title);
        if (diffs.Count == 0) stack.Children.Add(Text(T("benchCompareSame"),12.5,P("Muted")));
        foreach (var k in diffs) {
            if (k == "gpu") { stack.Children.Add(BenchCardChange(a.Setting(k),b.Setting(k))); continue; }
            var t = Text(T("benchSet_" + k) + " : " + BenchValue(k,a.Setting(k)) + "  →  " + BenchValue(k,b.Setting(k)),12.5,P("Ink"));
            t.Margin = new Thickness(0,2,0,0); stack.Children.Add(t);
        }
        if (Math.Abs(BenchHistory.Change(a.Fps ?? 0,b.Fps ?? 0)) < (a.Warm && b.Warm ? BenchHistory.WarmNoise : BenchHistory.ColdNoise)) {
            var noise = Text(T("benchCompareNoise",(a.Warm && b.Warm ? BenchHistory.WarmNoise : BenchHistory.ColdNoise).ToString("0",locale.Culture)),12.5,P("Muted"));
            noise.Margin = new Thickness(0,10,0,0); stack.Children.Add(noise);
        }
        var pictures = BenchShotsCompare(a,b,named,head);
        if (pictures != null) stack.Children.Add(pictures);
        var actions = new WrapPanel { Margin = new Thickness(0,20,0,0) };
        var openA = Btn(T("benchCompareOpen",a.At.ToLocalTime().ToString("d",locale.Culture)),delegate { close(); ShowBenchDetail(g,a); },"Button");
        openA.Margin = new Thickness(0,0,10,0); actions.Children.Add(openA);
        var openB = Btn(T("benchCompareOpen",b.At.ToLocalTime().ToString("d",locale.Culture)),delegate { close(); ShowBenchDetail(g,b); },"Button");
        openB.Margin = new Thickness(0,0,10,0); actions.Children.Add(openB);
        actions.Children.Add(Btn(T("benchHistory"),delegate { close(); ShowBenchHistory(g); },"Ghost",GlyphOf(0xE81C)));
        actions.Children.Add(Btn(T("close"),delegate { close(); },"Ghost"));
        stack.Children.Add(actions);
    }
    FrameworkElement BenchCardChange(string a,string b) {
        var line = new WrapPanel { Margin = new Thickness(0,2,0,0) };
        line.Children.Add(Text(T("benchSet_gpu") + " :",12.5,P("Ink")));
        Func<string,FrameworkElement> card = gpu => {
            string maker = BrandMarks.HardwareBrand(gpu);
            var name = Text(BrandMarks.Shown(BenchValue("gpu",gpu),maker),12.5,P("Ink"));
            FrameworkElement shown = maker != null ? (FrameworkElement)Branded(name,maker) : name;
            shown.Margin = new Thickness(6,0,0,0);
            return shown;
        };
        line.Children.Add(card(a));
        var arrow = Text("→",12.5,P("Ink")); arrow.Margin = new Thickness(10,0,4,0); line.Children.Add(arrow);
        line.Children.Add(card(b));
        return line;
    }

    static List<BenchRecord> DemoBenchHistory() {
        var list = new List<BenchRecord>();
        var start = new DateTime(2026,12,1,20,0,0,DateTimeKind.Utc);
        double longer = DemoLonger;
        var rows = new[]{
            new { V = "0.3.1-test.12", Fps = 37.3, Low = 24.1, Over = 34, Status = "complete", Fail = (string)null, Fg = "off", Mode = "performance" },
            new { V = "0.3.1-test.12", Fps = 38.9, Low = 25.6, Over = 12, Status = "complete", Fail = (string)null, Fg = "off", Mode = "performance" },
            new { V = "0.3.1-test.12", Fps = 0.0, Low = 0.0, Over = 0, Status = "failed", Fail = "plugin", Fg = "off", Mode = "performance" },
            new { V = "0.3.1-test.13", Fps = 40.1, Low = 27.0, Over = 9, Status = "complete", Fail = (string)null, Fg = "off", Mode = "performance" },
            new { V = "0.3.1-test.13", Fps = 41.4, Low = 28.8, Over = 3, Status = "complete", Fail = (string)null, Fg = "off", Mode = "performance" },
            new { V = "0.3.1-test.13", Fps = 0.0, Low = 0.0, Over = 0, Status = "failed", Fail = "crashed", Fg = "2x", Mode = "performance" },
            new { V = "0.3.1-test.14", Fps = 41.6, Low = 29.9, Over = 2, Status = "complete", Fail = (string)null, Fg = "off", Mode = "performance" },
            new { V = "0.3.1-test.14", Fps = 38.2, Low = 27.4, Over = 4, Status = "complete", Fail = (string)null, Fg = "off", Mode = "quality" } };
        for (int i = 0; i < rows.Length; i++) {
            var x = rows[i];
            var at = start.AddDays(i * 0.8);
            var r = new BenchRecord { Folder = @"%APPDATA%\Kelvaroq\benchmarks\" + at.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture), Status = x.Status, Failure = x.Fail,
                FailureCause = x.Fail == "plugin" ? "actor_camera_or_route_unverified" : null, Launcher = x.V, At = at, Warm = true, Quiet = true,
                Duration = x.Status == "complete" ? Math.Round(868 + i * 7 + 2 * longer) : 412, Route = DemoRoute.Name, Zones = new double?[DemoRoute.Zones.Length] };
            if (x.Status == "complete") {
                r.Fps = x.Fps; r.Low1 = x.Low; r.Over100 = x.Over; r.P95 = 1000 / x.Fps * 1.18; r.P99 = 1000 / x.Fps * 1.36; r.Worst = 180 + x.Over * 12;
                var zone = new[]{ 1.10, 0.89, 0.98, 0.99, 1.04, 0.97 };
                for (int z = 0; z < r.Zones.Length; z++) r.Zones[z] = Math.Round(x.Fps * zone[z % zone.Length],1);
            }
            r.Settings = new Dictionary<string,object> { {"started_utc",at.ToString("o",CultureInfo.InvariantCulture)}, {"launcher",x.V}, {"engine",new[]{"afd91630272c","94edee2e5a37","7cc0e0e5f68f"}[i / 3]},
                {"console","series-x"}, {"resolution","3840x2160"}, {"upscaler","dlss"}, {"upscaler_mode",x.Mode}, {"frame_generation",x.Fg}, {"frame_multiplier",x.Fg == "off" ? null : (object)2},
                {"frame_generator",x.Fg == "off" ? null : i % 2 == 0 ? "dlss" : "fsr"},
                {"ray_tracing","console"}, {"reflex","on"}, {"frame_rate_cap",0}, {"pure",false}, {"save","bundled"}, {"save_sha256","4dc6a720b1705df4"}, {"warmup_pass",true},
                {"gpu","NVIDIA GeForce RTX 5080"}, {"gpu_driver","591.44"} };
            list.Add(r);
        }
        return list.OrderByDescending(r => r.At).ToList();
    }
    static List<BenchRecord> DemoFooterHistory() {
        var runs = DemoBenchHistory().Where(r => r.Complete).ToList();
        var next = DemoBenchHistory().First();
        next.At = next.At.AddDays(1);
        next.Folder = Path.Combine(Path.GetDirectoryName(next.Folder),next.At.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture));
        next.Settings["started_utc"] = next.At.ToString("o",CultureInfo.InvariantCulture);
        runs.Insert(0,next);
        return runs;
    }
    static List<BenchRecord> DemoBenchHistoryCards() {
        var runs = DemoBenchHistory();
        for (int i = 4; i < runs.Count; i++) {
            runs[i].Settings["gpu"] = i == 4 ? "Intel(R) Arc(TM) B580 Graphics" : "AMD Radeon RX 7800 XT";
            runs[i].Settings["gpu_driver"] = i == 4 ? "32.0.101.6297" : "32.0.12033.1030";
        }
        return runs;
    }
    static List<BenchRecord> DemoBenchHistoryOld() {
        var list = new List<BenchRecord>();
        var start = new DateTime(2026,12,6,21,31,0,DateTimeKind.Utc);
        var rows = new[]{
            new { At = 0, V = "0.3.1-test.7", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 743, V = "0.3.1-test.11", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 764, V = "0.3.1-test.11", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 780, V = "0.3.1-test.11", Fps = 28.6, Low = 9.1, Over = 15 },
            new { At = 791, V = "0.3.1-test.11", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 803, V = "0.3.1-test.11", Fps = 30.4, Low = 6.2, Over = 14 },
            new { At = 929, V = "0.3.1-test.11", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 944, V = "0.3.1-test.13", Fps = 32.0, Low = 8.8, Over = 48 },
            new { At = 982, V = "0.3.1-test.13", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 1010, V = "0.3.1-test.13", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 1015, V = "0.3.1-test.13", Fps = 26.8, Low = 10.3, Over = 7 },
            new { At = 1026, V = "0.3.1-test.13", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 1034, V = "0.3.1-test.13", Fps = 26.0, Low = 7.9, Over = 6 },
            new { At = 1043, V = "0.3.1-test.13", Fps = 0.0, Low = 0.0, Over = 0 },
            new { At = 1075, V = "0.3.1-test.13", Fps = 23.8, Low = 4.9, Over = 12 },
            new { At = 1089, V = "0.3.1-test.13", Fps = 0.0, Low = 0.0, Over = 0 } };
        foreach (var x in rows) {
            var at = start.AddMinutes(x.At);
            var r = new BenchRecord { Folder = @"%APPDATA%\Kelvaroq\benchmarks\" + at.ToString("yyyyMMdd-HHmmss",CultureInfo.InvariantCulture), Launcher = x.V, At = at,
                Status = x.Fps > 0 ? "complete" : "incomplete" };
            if (x.Fps > 0) { r.Fps = x.Fps; r.Low1 = x.Low; r.Over100 = x.Over; r.P95 = 1000 / x.Fps * 1.4; r.P99 = 1000 / x.Fps * 1.9; }
            list.Add(r);
        }
        return list.OrderByDescending(r => r.At).ToList();
    }
}
}
