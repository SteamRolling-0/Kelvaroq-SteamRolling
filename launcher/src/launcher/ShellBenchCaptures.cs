// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    const double ShotWidth = 192, ShotHeight = 108, PairWidth = 240, PairHeight = 135;

    string ShotHour(int hour) { return new DateTime(2000,1,1,hour,0,0).ToString("t",locale.Culture); }
    string ShotPoint(int point) { return T("benchShotAt_" + point.ToString(System.Globalization.CultureInfo.InvariantCulture)); }

    void ShowPicture(Image image,Func<BitmapSource> decode) {
        if (demo) { image.Source = decode(); return; }
        if (System.Threading.SynchronizationContext.Current == null) return;
        var ui = TaskScheduler.FromCurrentSynchronizationContext();
        Task.Run(decode).ContinueWith(t => { if (t.Status == TaskStatus.RanToCompletion && t.Result != null) image.Source = t.Result; },ui);
    }

    FrameworkElement BenchShotsBox(string folder,BenchRoute route) {
        var shots = BenchCaptures.Read(folder);
        if (shots.Count == 0) return null;
        var box = new StackPanel { Margin = new Thickness(0,16,0,0) };
        box.Children.Add(Text(T("benchShots"),13.5,P("Ink"),600));
        foreach (var zone in shots.GroupBy(s => s.Zone).OrderBy(z => z.Key)) {
            var row = new DockPanel { Margin = new Thickness(0,10,0,0) };
            string place = ZoneName(route,zone.Key);
            var name = Text(place,12.5,P("Muted")); name.Width = 150; name.VerticalAlignment = VerticalAlignment.Top; name.Margin = new Thickness(0,2,12,0);
            DockPanel.SetDock(name,Dock.Left); row.Children.Add(name);
            var tiles = new WrapPanel();
            foreach (var shot in zone.OrderBy(s => s.Point)) {
                var one = shot;
                Button tile = null;
                tile = ShotTile(one,ShotWidth,ShotHeight,place + " · " + ShotHour(one.Hour),delegate {
                    ShowBenchShot(place + " · " + ShotHour(one.Hour),new List<KeyValuePair<string,BenchCaptures.Shot>> { new KeyValuePair<string,BenchCaptures.Shot>(null,one) },tile);
                });
                tile.Margin = new Thickness(0,0,12,6);
                tiles.Children.Add(tile);
            }
            row.Children.Add(tiles);
            box.Children.Add(row);
        }
        return box;
    }
    Button ShotTile(BenchCaptures.Shot shot,double width,double height,string name,Action open) {
        var tile = new Button { Style = S("Tile"), HorizontalAlignment = HorizontalAlignment.Left, ToolTip = name };
        AutomationProperties.SetName(tile,name);
        var stack = new StackPanel();
        var image = new Image { Stretch = Stretch.Uniform };
        stack.Children.Add(new Border { Width = width, Height = height, Background = P("Field"), BorderBrush = P("Edge"), BorderThickness = new Thickness(1), Child = image });
        var hour = Text(ShotHour(shot.Hour),12,P("Muted")); hour.Margin = new Thickness(0,4,0,0); stack.Children.Add(hour);
        tile.Content = stack;
        string path = shot.FilePath; int pixels = (int)Math.Ceiling(width * 2);
        ShowPicture(image,() => BenchCaptures.Picture(path,pixels));
        tile.Click += delegate { Guard(open); };
        return tile;
    }
    FrameworkElement NoShot(double width,double height) {
        var none = Text(T("benchShotNone"),12,P("Faint")); none.HorizontalAlignment = HorizontalAlignment.Center; none.TextAlignment = TextAlignment.Center;
        return new Border { Width = width, Height = height, Background = P("Field"), HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top, Child = none };
    }

    void ShowBenchShot(string title,List<KeyValuePair<string,BenchCaptures.Shot>> sides,IInputElement back) {
        var shade = new Grid { Background = P("Shade") };
        double wide = overlay != null && overlay.ActualWidth > 0 ? overlay.ActualWidth : view.Width;
        double tall = overlay != null && overlay.ActualHeight > 0 ? overlay.ActualHeight : view.Height;
        var card = new Grid { Width = Math.Max(560,Math.Min(sides.Count > 1 ? 1600 : 1280,wide - 80)), HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var face = DialogFace(card,new Thickness(28,24,28,22));
        var stack = new StackPanel();
        stack.Children.Add(Heading(title,19,P("Ink")));
        var row = new UniformGrid { Columns = sides.Count, Margin = new Thickness(0,14,0,0) };
        double most = Math.Max(200,tall - 300);
        for (int i = 0; i < sides.Count; i++) {
            var side = sides[i];
            var column = new StackPanel { Margin = new Thickness(i > 0 ? 6 : 0,0,i < sides.Count - 1 ? 6 : 0,0) };
            if (side.Key != null) { var head = Text(side.Key,12.5,P("Muted")); head.Margin = new Thickness(0,0,0,8); column.Children.Add(head); }
            if (side.Value == null) {
                var none = NoShot(0,Math.Min(most,240)); none.Width = Double.NaN; none.HorizontalAlignment = HorizontalAlignment.Stretch;
                column.Children.Add(none);
            } else {
                var image = new Image { Stretch = Stretch.Uniform, MaxHeight = most, HorizontalAlignment = HorizontalAlignment.Center };
                AutomationProperties.SetName(image,title);
                column.Children.Add(new Border { Background = P("Field"), MinHeight = 120, Child = image });
                string path = side.Value.FilePath;
                ShowPicture(image,() => BenchCaptures.Picture(path,BenchCaptures.MostWidth));
                if (sides.Count > 1) { var hour = Text(ShotHour(side.Value.Hour),12,P("Muted")); hour.Margin = new Thickness(0,4,0,0); column.Children.Add(hour); }
                var open = Btn(T("benchShotOpen"),delegate { Open(path); },"Ghost",GlyphOf(0xE8A7));
                open.FontSize = 12.5; open.HorizontalAlignment = HorizontalAlignment.Left; open.Margin = new Thickness(0,6,0,0);
                column.Children.Add(open);
            }
            row.Children.Add(column);
        }
        stack.Children.Add(row);
        var actions = new WrapPanel { Margin = new Thickness(0,16,0,0) };
        Action close = delegate {
            if (!overlay.Children.Contains(shade)) return;
            overlay.Children.Remove(shade);
            if (back != null) back.Focus();
        };
        var done = Btn(T("close"),delegate { close(); },"Button");
        actions.Children.Add(done);
        stack.Children.Add(actions);
        card.Children.Add(face); FitDialog(card,face,stack,actions);
        shade.Children.Add(card);
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) close(); };
        shade.KeyDown += (s,e) => { if (e.Key == Key.Escape) { close(); e.Handled = true; } };
        AutomationProperties.SetName(card,title);
        overlay.Children.Add(shade);
        Motion.Enter(card,12);
        Dispatcher.BeginInvoke(new Action(delegate { if (overlay.Children.Contains(shade)) done.Focus(); }),DispatcherPriority.Input);
    }

    FrameworkElement BenchShotsCompare(BenchRecord a,BenchRecord b,BenchRoute route,Func<BenchRecord,string> head) {
        List<BenchCaptures.Shot> shotsA = BenchCaptures.Read(a.Folder), shotsB = BenchCaptures.Read(b.Folder);
        var pairs = BenchCaptures.Pairs(shotsA,shotsB);
        if (pairs.Count == 0) return null;
        var box = new StackPanel { Margin = new Thickness(0,16,0,0) };
        var header = new DockPanel();
        var places = BlindChoice.Places(a,shotsA,b,shotsB);
        if (places.Count > 0) {
            Button blind = null;
            blind = Btn(T("blindOpen"),delegate { ShowBlindCompare(a,b,route,places,blind,BlindDraws); },"Ghost",GlyphOf(0xE8B9));
            blind.FontSize = 12.5; blind.VerticalAlignment = VerticalAlignment.Center;
            DockPanel.SetDock(blind,Dock.Right); header.Children.Add(blind);
        }
        header.Children.Add(Text(T("benchShots"),13.5,P("Ink"),600));
        box.Children.Add(header);
        var grid = new Grid { Margin = new Thickness(0,6,0,0) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(160) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1,GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1,GridUnitType.Star) });
        grid.RowDefinitions.Add(new RowDefinition());
        string headA = head(a), headB = head(b);
        for (int c = 0; c < 2; c++) {
            var t = Text(c == 0 ? headA : headB,12,P("Muted")); t.Margin = new Thickness(0,0,8,6); t.VerticalAlignment = VerticalAlignment.Bottom;
            Grid.SetColumn(t,c + 1); grid.Children.Add(t);
        }
        int at = 1;
        foreach (var pair in pairs) {
            var p = pair;
            grid.RowDefinitions.Add(new RowDefinition());
            string place = ZoneName(route,p.Zone), title = place + " · " + ShotPoint(p.Point);
            var label = new StackPanel { Margin = new Thickness(0,8,10,0) };
            label.Children.Add(Text(place,12.5,P("Ink")));
            var point = Text(ShotPoint(p.Point),12,P("Muted")); point.Margin = new Thickness(0,2,0,0); label.Children.Add(point);
            Grid.SetRow(label,at); grid.Children.Add(label);
            var both = new List<KeyValuePair<string,BenchCaptures.Shot>> { new KeyValuePair<string,BenchCaptures.Shot>(headA,p.A), new KeyValuePair<string,BenchCaptures.Shot>(headB,p.B) };
            for (int c = 0; c < 2; c++) {
                var shot = c == 0 ? p.A : p.B;
                FrameworkElement cell;
                if (shot == null) cell = NoShot(PairWidth,PairHeight);
                else {
                    Button tile = null;
                    tile = ShotTile(shot,PairWidth,PairHeight,title + " · " + ShotHour(shot.Hour),delegate { ShowBenchShot(title,both,tile); });
                    cell = tile;
                }
                cell.Margin = new Thickness(0,8,8,0);
                Grid.SetRow(cell,at); Grid.SetColumn(cell,c + 1); grid.Children.Add(cell);
            }
            at++;
        }
        box.Children.Add(grid);
        return box;
    }

    static readonly string[] CaptureShots = { "bench-shots", "bench-shots-large", "bench-shots-compare", "bench-series-shot", "bench-series-return", "bench-series-detail" };
    void CapturesShot(string shot) {
        string older = DemoShotsRun("20261203-201500",false,0), newer = DemoShotsRun("20261206-201500",true,1);
        if (shot.StartsWith("bench-series-",StringComparison.Ordinal)) {
            Benchmark.SavePlan(newer,Benchmark.Plan(true,3,DemoRoute),0,0,DemoRoute);
            if (shot == "bench-series-detail") ShowBenchResults(current,Benchmark.RoundFolder(newer,1),DemoSeries().Runs[0]);
            else ShowBenchSeries(current,newer,DemoSeries());
        } else if (shot == "bench-shots" || shot == "bench-shots-large") ShowBenchResults(current,newer,DemoResult());
        if (shot == "bench-shots-large" || shot == "bench-series-shot" || shot == "bench-series-return") {
            var tile = LogicalAll<Button>(overlay.Children[overlay.Children.Count-1]).First(b => b.Style == S("Tile"));
            tile.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            if (shot == "bench-series-return")
                LogicalAll<Button>(overlay.Children[overlay.Children.Count-1]).Single(b => NameOf(b) == T("close")).RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
        }
        if (shot == "bench-shots-compare") {
            var runs = DemoBenchHistory();
            runs[6].Folder = older; runs[1].Folder = newer;
            ShowBenchCompare(current,runs[6],runs[1]);
        }
    }
    string DemoShotsRun(string name,bool nights,int look) {
        string run = Path.Combine(home,"demo-shots",name), folder = Path.Combine(run,BenchCaptures.FolderName);
        if (File.Exists(Path.Combine(folder,BenchCaptures.ManifestFile))) return run;
        Directory.CreateDirectory(folder);
        var entries = new List<string>();
        for (int z = 1; z <= Benchmark.ZoneCount(Benchmark.Builtin); z++)
            foreach (bool night in nights ? new[]{ false, true } : new[]{ false }) {
                string file = "zone" + z.ToString(CultureInfo.InvariantCulture) + (night ? "-22h-q3.jpg" : "-12h-q1.jpg");
                byte[] bytes = DemoPicture(z,night,look);
                File.WriteAllBytes(Path.Combine(folder,file),bytes);
                entries.Add("{\"file\":\"" + file + "\",\"zone\":" + z.ToString(CultureInfo.InvariantCulture) + ",\"pass\":" + z.ToString(CultureInfo.InvariantCulture)
                    + ",\"checkpoint\":\"" + (night ? "three_quarters" : "quarter") + "\",\"hour\":" + (night ? "22" : "12") + ",\"position\":[0,0,0],\"width\":1280,\"height\":720"
                    + ",\"source\":[2560,1440],\"bytes\":" + bytes.Length.ToString(CultureInfo.InvariantCulture) + ",\"late_ms\":9.8}");
            }
        File.WriteAllText(Path.Combine(folder,BenchCaptures.ManifestFile),"{\"format\":\"" + BenchCaptures.Format + "\",\"version\":1,\"shots\":[" + String.Join(",",entries) + "]}");
        return run;
    }
    static byte[] DemoPicture(int zone,bool night,int look) {
        const int W = 1280, H = 720;
        var random = new Random(zone * 7 + (night ? 1 : 0));
        Func<string,Brush> brush = hex => { var b = new SolidColorBrush((Color)ColorConverter.ConvertFromString(hex)); b.Freeze(); return b; };
        bool water = zone == 1 || zone == 3 || zone == 4, city = zone == 2 || zone == 4, forest = zone == 5;
        string light = look > 0 ? "#FFD98A" : "#E8C070";
        var visual = new DrawingVisual();
        using (var dc = visual.RenderOpen()) {
            var sky = new LinearGradientBrush(night ? Color.FromRgb(8,12,34) : Color.FromRgb(60,128,206),night ? Color.FromRgb(36,52,94) : Color.FromRgb(206,228,244),90);
            dc.DrawRectangle(sky,null,new Rect(0,0,W,H));
            if (night) for (int i = 0; i < 140; i++) { double size = random.NextDouble() < 0.15 ? 3 : 2; dc.DrawRectangle(brush("#DDE6F5"),null,new Rect(random.Next(W),random.Next(H * 55 / 100),size,size)); }
            dc.DrawEllipse(brush(night ? "#E9EEF8" : "#FFE9A6"),null,new Point(260 + zone * 150,night ? 120 : 140),night ? 34 : 52,night ? 34 : 52);
            string[] ground = water ? (night ? new[]{ "#0D1A33", "#0B1428", "#141A22" } : new[]{ "#2F6F9E", "#3F86B5", "#D9C79A" })
                : night ? new[]{ "#121A2E", "#0E1424", "#0A1020" } : new[]{ "#5E7F4F", "#4C6A40", "#3E5634" };
            for (int layer = 0; layer < 3; layer++) {
                var hills = new StreamGeometry();
                double swell = water && layer < 2 ? 6 : 40;
                using (var g = hills.Open()) {
                    double baseY = H * (0.62 + layer * 0.1);
                    g.BeginFigure(new Point(0,H),true,true);
                    for (int x = 0; x <= W; x += 40) g.LineTo(new Point(x,baseY - swell * Math.Sin((x + zone * 97 + layer * 211) / (120.0 + layer * 40)) - 18 * layer),true,true);
                    g.LineTo(new Point(W,H),true,true);
                }
                hills.Freeze();
                dc.DrawGeometry(brush(ground[layer]),null,hills);
            }
            for (int i = 0; i < 26; i++) {
                double x = i * 50 + random.Next(10), w = 34 + random.Next(16), h = zone == 4 ? 50 + random.Next(80) : 80 + random.Next(forest ? 90 : 220);
                if (city) {
                    double foot = zone == 4 ? H * 0.6 : H * 0.7;
                    dc.DrawRectangle(brush(night ? "#161D33" : "#7D8A9C"),null,new Rect(x,foot - h,w,h + (zone == 4 ? 4 : H * 0.3)));
                    if (night)
                        for (double y = foot - h + 10; y < foot - 6; y += 18)
                            for (double wx = x + 5; wx < x + w - 8; wx += 10)
                                if (random.NextDouble() < 0.35 + 0.15 * look) dc.DrawRectangle(brush(light),null,new Rect(wx,y,5,7));
                } else if (forest) {
                    var fir = new StreamGeometry();
                    using (var g = fir.Open()) { g.BeginFigure(new Point(x,H * 0.8),true,true); g.LineTo(new Point(x + w / 2,H * 0.8 - h),true,true); g.LineTo(new Point(x + w,H * 0.8),true,true); }
                    fir.Freeze();
                    dc.DrawGeometry(brush(night ? "#0B1A14" : "#2F5233"),null,fir);
                }
            }
            if (water && !city && night)
                for (int i = 0; i < 18; i++) dc.DrawRectangle(brush(light),null,new Rect(40 + i * 70 + random.Next(16),H * 0.86 + random.Next(20),4,4));
        }
        var bitmap = new RenderTargetBitmap(W,H,96,96,PixelFormats.Pbgra32);
        bitmap.Render(visual);
        var encoder = new JpegBitmapEncoder { QualityLevel = 85 };
        encoder.Frames.Add(BitmapFrame.Create(bitmap));
        using (var s = new MemoryStream()) { encoder.Save(s); return s.ToArray(); }
    }
}
}
