// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal sealed partial class Shell {
    static readonly string[] BlindWords = { "blindOpen", "blindTitle", "blindAsk", "blindLeft", "blindRight", "blindNone", "blindLeftPicture", "blindRightPicture",
        "blindChoseLeft", "blindChoseRight", "blindChoseNone", "blindChosen", "blindFigures", "blindStill", "blindAnother", "blindPictureSaid" };

    internal static void BlindChoiceChecks(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("blindChoice: " + what); };
        var a = BlindFixture(root,"20261209-120000","quality",38.2,27.4,"0.3.1-test.32",false);
        var b = BlindFixture(root,"20261210-120000","performance",41.6,29.9,"0.3.1-test.33",true);
        List<BenchCaptures.Shot> shotsA = BenchCaptures.Read(a.Folder), shotsB = BenchCaptures.Read(b.Folder);
        need(shotsA.Count == 5 && shotsB.Count == 5,"the fixtures' captures (" + shotsA.Count + ", " + shotsB.Count + ")");
        var places = BlindChoice.Places(a,shotsA,b,shotsB);
        need(BlindChoice.Comparable(a,b) && places.Count == 2 && places[0].Zone == 1 && places[0].Point == 1 && places[1].Zone == 2 && places[1].Point == 3,
            "the places both runs captured alike: " + String.Join(", ",places.Select(p => p.Zone + "/" + p.Point)));
        need(places.All(p => BlindFrom(p.A,a) && BlindFrom(p.B,b)),"each place's A from the first run, B from the second");
        need(BlindChoice.Places(a,shotsA,b,new List<BenchCaptures.Shot>()).Count == 0 && BlindChoice.Places(a,shotsA,b,null).Count == 0,"no captures on a side: none");
        Func<Action<BenchRecord>,BenchRecord> butB = change => { var copy = BlindCopy(b); change(copy); return copy; };
        var wider = butB(r => r.Settings["resolution"] = "3840x2160");
        need(!BlindChoice.Comparable(a,wider) && BlindChoice.Places(a,shotsA,wider,shotsB).Count == 0,"another output size: refused");
        var unknownA = BlindCopy(a); unknownA.Settings.Remove("resolution");
        need(!BlindChoice.Comparable(unknownA,butB(r => r.Settings.Remove("resolution"))),"the output size unknown: refused");
        need(!BlindChoice.Comparable(a,butB(r => r.Route = "virage-camera-1")),"another route: refused");
        need(BlindChoice.Comparable(a,butB(r => r.Route = Benchmark.BuiltinRoute)),"the built-in route named or not: the same");
        need(!BlindChoice.Comparable(a,butB(r => { r.Status = "failed"; r.Fps = null; })),"an incomplete run: refused");
        need(!BlindChoice.Comparable(a,a) && !BlindChoice.Comparable(a,BlindCopy(a)) && !BlindChoice.Comparable(a,null),"the same run twice: refused");

        foreach (int forced in new[]{ 0, 1 })
            foreach (var place in places) {
                var round = BlindChoice.Draw(a,b,place,new BlindDrawStandIn(forced));
                BenchRecord left = forced == 0 ? a : b, right = forced == 0 ? b : a;
                string where = "draw " + forced + " at " + place.Zone + "/" + place.Point;
                need(round.AOnLeft == (forced == 0) && round.LeftRun == left && round.RightRun == right && round.Place == place,where + ": the sides");
                need(BlindFrom(round.LeftShot,left) && BlindFrom(round.RightShot,right),where + ": each picture its side's run");
                need(round.Chosen(BlindChoice.Vote.Left) == left && round.Chosen(BlindChoice.Vote.Right) == right && round.Chosen(BlindChoice.Vote.None) == null,
                    where + ": the vote gives back the run on its side, no preference none");
            }
        var drawn = new HashSet<bool>();
        for (int seed = 0; seed < 64; seed++) {
            var one = BlindChoice.Draw(a,b,places[1],new Random(seed));
            need(one.AOnLeft == BlindChoice.Draw(a,b,places[1],new Random(seed)).AOnLeft,"seed " + seed + ": drawn again alike");
            need(BlindFrom(one.LeftShot,one.Chosen(BlindChoice.Vote.Left)) && BlindFrom(one.RightShot,one.Chosen(BlindChoice.Vote.Right)),"seed " + seed + ": each picture its side's run");
            drawn.Add(one.AOnLeft);
        }
        need(drawn.Count == 2,"64 seeds: both orders drawn");
        ArgumentNullException without = null;
        try { BlindChoice.Draw(a,b,places[0],null); } catch (ArgumentNullException e) { without = e; }
        need(without != null,"no draw without a Random");
        need(BlindKey(Key.Left,ModifierKeys.None) == BlindChoice.Vote.Left && BlindKey(Key.Right,ModifierKeys.None) == BlindChoice.Vote.Right
            && BlindKey(Key.Down,ModifierKeys.None) == BlindChoice.Vote.None && BlindKey(Key.Up,ModifierKeys.None) == null && BlindKey(Key.Enter,ModifierKeys.None) == null
            && BlindKey(Key.Left,ModifierKeys.Alt) == null && BlindKey(Key.Right,ModifierKeys.Control) == null,"the keys: ← → ↓, none with a modifier");
        Console.WriteLine("blindChoice: places of one route and one output size, both captured alike; both orders drawn, each vote gives back the run on its side; no preference; the keys");
    }

    internal static void BlindChoiceWindowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("blindChoice (window): " + what); };
        var a = BlindFixture(root,"20261209-120000","quality",38.2,27.4,"0.3.1-test.32",false);
        var b = BlindFixture(root,"20261210-120000","performance",41.6,29.9,"0.3.1-test.33",true);
        var places = BlindChoice.Places(a,BenchCaptures.Read(a.Folder),b,BenchCaptures.Read(b.Folder));
        need(places.Count == 2,"two places (" + places.Count + ")");
        var click = new RoutedEventArgs(ButtonBase.ClickEvent);
        var source = new BlindKeySource();
        Action<BlindView,Key> press = (blind,key) => blind.Shade.RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice,source,0,key) { RoutedEvent = Keyboard.PreviewKeyDownEvent });
        var english = new Locale("en","en");
        int votes = 0;
        foreach (string code in Locale.Codes) {
            var shell = ShellIn(home,new Preferences { onboarded = true, language = code });
            string title = shell.Title;
            var culture = shell.locale.Culture;
            Func<BenchRecord,List<string>> naming = r => {
                var words = new List<string> { shell.BenchSettingsLine(r), shell.BenchValue("upscaler_mode",r.Setting("upscaler_mode")), r.Version,
                    r.Fps.Value.ToString("0.0",culture), r.Low1.Value.ToString("0.0",culture), r.At.ToLocalTime().ToString("g",culture), r.Folder, ".jpg" };
                words.AddRange(BenchCaptures.Read(r.Folder).Select(s => s.Name));
                return words;
            };
            Action<BlindView,string> neutral = (blind,where) => {
                where = code + " " + where;
                need(blind != null && blind.Vote == null && blind.Said == null,where + ": the card, no vote yet");
                var said = BlindSaid(blind.Shade);
                foreach (var r in new[]{ a, b })
                    foreach (string word in naming(r)) need(!said.Any(s => s.Contains(word)),where + ": « " + word + " » before the vote");
                need(LogicalAll<FrameworkElement>(blind.Shade).All(e => e.ToolTip == null),where + ": a tooltip before the vote");
                need(AutomationProperties.GetName(blind.Pictures[0]) == shell.T("blindLeftPicture") && AutomationProperties.GetName(blind.Pictures[1]) == shell.T("blindRightPicture"),
                    where + ": the pictures' names (" + AutomationProperties.GetName(blind.Pictures[0]) + ", " + AutomationProperties.GetName(blind.Pictures[1]) + ")");
                need(blind.Ask.Focusable && blind.Ask.Visibility == Visibility.Visible && blind.Votes.Visibility == Visibility.Visible
                    && new[]{ blind.Left, blind.None, blind.Right }.All(x => x.IsEnabled && x.Focusable && x.IsTabStop),where + ": the question, the votes reachable by Tab");
                need(shell.Title == title,where + ": the window's title");
            };
            Action<BlindView,BlindChoice.Vote,string> revealed = (blind,vote,where) => {
                where = code + " " + where;
                var round = blind.Round;
                var chosen = round.Chosen(vote);
                need(blind.Vote == vote && blind.Said != null && blind.Said.Focusable && blind.Ask.Visibility == Visibility.Collapsed && blind.Votes.Visibility == Visibility.Collapsed,
                    where + ": the vote, what was chosen in place of the question");
                string summary = AutomationProperties.GetName(blind.Said);
                for (int i = 0; i < 2; i++) {
                    var r = i == 0 ? round.LeftRun : round.RightRun;
                    string name = AutomationProperties.GetName(blind.Pictures[i]), side = shell.T(i == 0 ? "blindLeftPicture" : "blindRightPicture");
                    foreach (string part in new[]{ side, shell.BenchSettingsLine(r), r.Fps.Value.ToString("0.0",culture), r.Low1.Value.ToString("0.0",culture) })
                        need(name.Contains(part) && summary.Contains(part),where + ": « " + part + " » in the names (" + name + " | " + summary + ")");
                    int badges = BlindSaid(blind.Heads[i]).Count(s => s == shell.T("blindChosen"));
                    need(badges == (r == chosen ? 1 : 0),where + ": « " + shell.T("blindChosen") + " » over the side chosen only (" + side + ": " + badges + ")");
                }
                string expected = vote == BlindChoice.Vote.None ? shell.T("blindChoseNone")
                    : shell.T(vote == BlindChoice.Vote.Left ? "blindChoseLeft" : "blindChoseRight",shell.BlindRunWords(chosen,chosen == a ? b : a));
                need(blind.Said.Text == expected && summary.StartsWith(expected,StringComparison.Ordinal) && summary.EndsWith(shell.T("blindStill"),StringComparison.Ordinal),
                    where + ": what was chosen (" + blind.Said.Text + ")");
                votes++;
            };
            int before = shell.overlay.Children.Count;
            shell.ShowBenchCompare(null,a,b);
            var sheet = (FrameworkElement)shell.overlay.Children[shell.overlay.Children.Count - 1];
            var open = LogicalAll<Button>(sheet).FirstOrDefault(x => AutomationProperties.GetName(x) == shell.T("blindOpen"));
            need(open != null,code + ": « " + shell.T("blindOpen") + " » in the comparison");
            open.RaiseEvent(click);
            var top = (FrameworkElement)shell.overlay.Children[shell.overlay.Children.Count - 1];
            need(shell.overlay.Children.Count == before + 2 && top.Tag is BlindView && sheet.Visibility == Visibility.Collapsed,code + ": the card over the comparison, which it collapses");
            neutral((BlindView)top.Tag,"opened");
            ((BlindView)top.Tag).Close.RaiseEvent(click);
            need(shell.overlay.Children.Count == before + 1 && sheet.Visibility == Visibility.Visible,code + ": Close gives the comparison back");
            foreach (int forced in new[]{ 0, 1 }) {
                string where = "draw " + forced;
                var blind = shell.ShowBlindCompare(a,b,Benchmark.Builtin,places,open,new BlindDrawStandIn(forced));
                neutral(blind,where);
                need(sheet.Visibility == Visibility.Collapsed,code + " " + where + ": the comparison collapsed");
                press(blind,Key.Right);
                need(blind.Round.RightRun == (forced == 0 ? b : a) && BlindFrom(blind.Round.RightShot,blind.Round.RightRun),code + " " + where + ": → is the run on the right");
                revealed(blind,BlindChoice.Vote.Right,where);
                press(blind,Key.Left);
                need(blind.Vote == BlindChoice.Vote.Right,code + " " + where + ": a key after the vote changes nothing");
                need(blind.Another.Visibility == Visibility.Visible,code + " " + where + ": « " + shell.T("blindAnother") + " » after the vote");
                blind.Another.RaiseEvent(click);
                need(blind.At == 1 && blind.Round.Place == places[1],code + " " + where + ": the next place");
                neutral(blind,where + ", another capture");
                press(blind,Key.Down);
                revealed(blind,BlindChoice.Vote.None,where + ", no preference");
                blind.Close.RaiseEvent(click);
                need(shell.overlay.Children.Count == before + 1 && sheet.Visibility == Visibility.Visible,code + " " + where + ": closed, the comparison back");
            }
            var mouse = shell.ShowBlindCompare(a,b,Benchmark.Builtin,places,open,new BlindDrawStandIn(1));
            mouse.Left.RaiseEvent(click);
            need(mouse.Round.LeftRun == b,code + ": the second run drawn on the left");
            revealed(mouse,BlindChoice.Vote.Left,"the left button");
            mouse.Close.RaiseEvent(click);
            foreach (string key in BlindWords) {
                string value;
                need(shell.locale.Strings.TryGetValue(key,out value) && value.Trim().Length > 0
                    && (code == "en" || key == "blindPictureSaid" || value != english.Strings[key]) && value.IndexOf('!') < 0 && !value.Any(ch => Char.IsControl(ch) && ch != '\n'),
                    code + ": " + key);
            }
            need(shell.T("blindFigures","38.2","27.4").Contains("38.2") && shell.T("blindFigures","38.2","27.4").Contains("27.4")
                && shell.T("blindChoseLeft","DLSS").Contains("DLSS") && shell.T("blindChoseRight","DLSS").Contains("DLSS")
                && new[]{ "x1", "y2", "z3" }.All(w => shell.T("blindPictureSaid","x1","y2","z3").Contains(w)),code + ": the words' values");
        }
        Console.WriteLine("blindChoice (window): in " + Locale.Codes.Length + " languages, nothing names a run before the vote; " + votes
            + " votes by the keyboard and the mouse, each revealing the run on its side; another capture neutral again; no preference");
    }
    static void CheckBlindWide(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("blindWide: " + what);
    }

    Rect[] BlindDrawings(BlindView blind,int width,int height) {
        root.Width = width; root.Height = height;
        UpdateLayout();
        bool revealed = blind.Vote.HasValue;
        var focus = revealed ? blind.Said : blind.Ask;
        Func<bool> focused = () => focus.IsKeyboardFocused || FocusManager.GetFocusedElement(this) == focus;
        Pump(focused,1500);
        UpdateLayout();
        string at = width + "x" + height + (revealed ? " reveal" : " ask");
        CheckBlindWide(focused(),at + ": focus");
        CheckBlindWide(Math.Abs(overlay.ActualWidth - width) <= 1 && Math.Abs(overlay.ActualHeight - height) <= 1,at + ": host size");
        var card = (Grid)blind.Shade.Children[0];
        var scroll = Below<ScrollViewer>(card).Single(s => s.Content == blind.Content);
        Func<FrameworkElement,Rect> bounds = e => e.TransformToAncestor(overlay).TransformBounds(new Rect(e.RenderSize));
        CheckBlindWide(new Rect(overlay.RenderSize).Contains(bounds(card)),at + ": panel outside the window");
        var viewport = bounds(scroll);
        viewport.Inflate(1,1);
        CheckBlindWide(scroll.ScrollableHeight <= 1 && viewport.Contains(bounds(focus)),at + ": content clipped");
        var buttons = revealed ? new[]{ blind.Another, blind.Close } : new[]{ blind.Left, blind.None, blind.Right, blind.Close };
        foreach (var button in buttons) {
            var box = bounds(button);
            CheckBlindWide(button.IsVisible && button.IsEnabled && button.IsTabStop && button.Focusable && box.Width > 0 && box.Height > 0
                && bounds(card).Contains(box) && (button.Parent != blind.Votes || viewport.Contains(box)),at + ": button out of reach");
        }
        var drawn = new Rect[2];
        for (int i = 0; i < drawn.Length; i++) {
            var picture = blind.Pictures[i];
            var bitmap = picture.Source as BitmapSource;
            var drawing = VisualTreeHelper.GetDrawing(picture);
            CheckBlindWide(bitmap != null && bitmap.PixelWidth == 1280 && bitmap.PixelHeight == 720 && bitmap.IsFrozen
                && picture.Stretch == Stretch.Uniform && drawing != null,at + ": decoded demo " + i);
            var rect = picture.TransformToAncestor(overlay).TransformBounds(drawing.Bounds);
            var frame = bounds(blind.Frames[i]);
            frame.Inflate(1,1);
            CheckBlindWide(rect.Width > 0 && rect.Height > 0 && picture.IsVisible && frame.Contains(rect) && viewport.Contains(rect)
                && Math.Abs(rect.Height - rect.Width * bitmap.PixelHeight / bitmap.PixelWidth) <= 1.1,at + ": crop or ratio " + i);
            drawn[i] = rect;
            string side = T(i == 0 ? "blindLeftPicture" : "blindRightPicture");
            string name = AutomationProperties.GetName(picture);
            var run = i == 0 ? blind.Round.LeftRun : blind.Round.RightRun;
            CheckBlindWide(revealed ? name.Contains(side) && name.Contains(BenchSettingsLine(run)) : name == side,at + ": picture name " + i);
        }
        CheckBlindWide(Math.Abs(drawn[0].Width - drawn[1].Width) <= 1 && Math.Abs(drawn[0].Height - drawn[1].Height) <= 1
            && drawn[0].Right < drawn[1].Left,at + ": equal sides");
        if (!revealed) {
            var said = BlindSaid(blind.Shade);
            CheckBlindWide(LogicalAll<FrameworkElement>(blind.Shade).All(e => e.ToolTip == null)
                && new[]{ blind.A, blind.B }.All(r => !said.Any(s => s.Contains(BenchSettingsLine(r)) || s.Contains(r.Folder) || s.Contains(".jpg"))),
                at + ": session named before voting");
        }
        if (!blindWide) {
            double expected = Math.Min(1600,width - 80);
            CheckBlindWide(Math.Abs(card.ActualWidth - expected) <= 1 && blind.Pictures.All(p => p.MaxHeight == height - 380)
                && drawn.All(r => Math.Abs(r.Width - ((expected - 56) / 2 - 6)) <= 1),at + ": original limits");
        }
        Console.WriteLine(String.Format(CultureInfo.InvariantCulture,
            "blindWide mode={0} {1} card={2:0.##}x{3:0.##} left={4:0.##}x{5:0.##} right={6:0.##}x{7:0.##} limit={8:0.##} source=1280x720",
            blindWide ? 1 : 0,at,card.ActualWidth,card.ActualHeight,drawn[0].Width,drawn[0].Height,drawn[1].Width,drawn[1].Height,blind.Pictures[0].MaxHeight));
        return drawn;
    }

    BlindView OpenBlindDemo(int width,int height) {
        root.Width = width; root.Height = height;
        UpdateLayout();
        BlindShot("bench-blind");
        var top = overlay.Children.OfType<Grid>().Last();
        CheckBlindWide(top.Tag is BlindView,"demo pair missing");
        return (BlindView)top.Tag;
    }

    internal static void BlindWideChecks(string home) {
        const string key = "KELVAROQ_BLIND_WIDE";
        string saved = Environment.GetEnvironmentVariable(key);
        var render = RenderOptions.ProcessRenderMode;
        bool still = Motion.Still;
        try {
            RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
            UiContext();
            Motion.Still = true;
            Rect[] original = null;
            foreach (string mode in new[]{ "0", null, "1" }) {
                Environment.SetEnvironmentVariable(key,mode);
                var shell = new Shell(home,new Preferences { onboarded = true, language = "fr" },true);
                try {
                    CheckBlindWide(shell.blindWide == (mode != "0"),"switch " + (mode ?? "default"));
                    shell.current = shell.prefs.library[0];
                    shell.Content = null;
                    var host = new Canvas();
                    host.Children.Add(shell.root);
                    shell.Content = host;
                    shell.PrepareOpening(true,true,null);
                    shell.root.Width = 1280; shell.root.Height = 720;
                    shell.Show();
                    if (mode == "0") {
                        foreach (int w in new[]{ 1280, 1920 }) {
                            int h = w * 9 / 16;
                            shell.BlindDrawings(shell.OpenBlindDemo(w,h),w,h);
                            shell.overlay.Children.Clear();
                        }
                    }
                    var blind = shell.OpenBlindDemo(2560,1440);
                    var covered = shell.overlay.Children[shell.overlay.Children.Count - 2];
                    var round = blind.Round;
                    var sources = blind.Pictures.Select(p => p.Source).ToArray();
                    Func<int,int,Rect[]> measure = (w,h) => {
                        var pair = shell.BlindDrawings(blind,w,h);
                        CheckBlindWide(covered.Visibility == Visibility.Collapsed && blind.Round == round && blind.At == 0
                            && blind.Pictures.Select(p => p.Source).SequenceEqual(sources),"resize changed the draw or reloaded a picture");
                        return pair;
                    };
                    var large = measure(2560,1440);
                    if (mode == "0") original = large;
                    else {
                        CheckBlindWide(large.Zip(original,(a,b) => a.Width > b.Width && a.Height > b.Height).All(grew => grew),
                            "2560x1440: both drawings must grow");
                        CheckBlindWide(large.All(r => Math.Abs(r.Width - 1230) <= 1),"2560x1440: unused space");
                        var small = measure(1280,720);
                        var medium = measure(1920,1080);
                        CheckBlindWide(small.All(r => r.Width >= 589 && r.Width <= 591) && medium.All(r => r.Width >= 909 && r.Width <= 911),
                            "resize before the vote");
                        var shortPair = measure(1920,620);
                        CheckBlindWide(shortPair.All(r => r.Height < medium[0].Height),"short window: fit the height");
                        measure(960,620);
                        measure(2560,1440);
                    }
                    CheckBlindWide(blind.Vote == null && blind.Said == null,"unexpected vote");
                    var source = PresentationSource.FromVisual(blind.Ask);
                    var right = new KeyEventArgs(Keyboard.PrimaryDevice,source,0,Key.Right) { RoutedEvent = Keyboard.PreviewKeyDownEvent };
                    blind.Ask.RaiseEvent(right);
                    CheckBlindWide(right.Handled && blind.Vote == BlindChoice.Vote.Right && blind.Said != null,"keyboard vote");
                    var reveal = measure(2560,1440);
                    if (mode != "0") {
                        CheckBlindWide(reveal.All(r => r.Width >= 1200),"large reveal");
                        measure(1280,720);
                        measure(1920,1080);
                        measure(2560,1440);
                    }
                    CheckBlindWide(blind.Vote == BlindChoice.Vote.Right && blind.Said.Text.Contains(shell.BlindRunWords(round.RightRun,round.LeftRun))
                        && BlindSaid(blind.Heads[1]).Contains(shell.T("blindChosen")),"right side revealed after resize");
                    var escape = new KeyEventArgs(Keyboard.PrimaryDevice,source,0,Key.Escape) { RoutedEvent = Keyboard.KeyDownEvent };
                    blind.Said.RaiseEvent(escape);
                    CheckBlindWide(escape.Handled && !shell.overlay.Children.Contains(blind.Shade) && covered.Visibility == Visibility.Visible,
                        "Escape restores the comparison");
                } finally { shell.Close(); }
            }
        } finally {
            Environment.SetEnvironmentVariable(key,saved);
            Motion.Still = still;
            RenderOptions.ProcessRenderMode = render;
        }
    }

    static bool BlindFrom(BenchCaptures.Shot shot,BenchRecord run) {
        if (shot == null || run == null) return false;
        string folder = Path.GetFullPath(Path.Combine(run.Folder,BenchCaptures.FolderName)) + Path.DirectorySeparatorChar;
        return Path.GetFullPath(shot.FilePath).StartsWith(folder,StringComparison.OrdinalIgnoreCase);
    }

    static BenchRecord BlindFixture(string root,string name,string mode,double fps,double low,string version,bool second) {
        string run = Path.Combine(root,"blind-runs",name), shots = Path.Combine(run,BenchCaptures.FolderName);
        Directory.CreateDirectory(shots);
        var files = second ? new[]{ "zone1-12h-q1.jpg", "zone2-22h-q3.jpg", "zone4-12h-q1.jpg", "zone5-13h-q1.jpg", "zone6-12h-q2.jpg" }
            : new[]{ "zone1-12h-q1.jpg", "zone2-22h-q3.jpg", "zone3-12h-q1.jpg", "zone4-12h-q1.jpg", "zone5-12h-q1.jpg" };
        var entries = new List<string>();
        for (int i = 0; i < files.Length; i++) {
            File.WriteAllBytes(Path.Combine(shots,files[i]),BenchCapturesChecks.Jpeg(640,360,i + (second ? 10 : 1)));
            bool larger = second && files[i].StartsWith("zone4-",StringComparison.Ordinal);
            entries.Add("{\"file\":\"" + files[i] + "\",\"width\":" + (larger ? "1920" : "1280") + ",\"height\":" + (larger ? "1080" : "720") + "}");
        }
        File.WriteAllText(Path.Combine(shots,BenchCaptures.ManifestFile),"{\"format\":\"" + BenchCaptures.Format + "\",\"version\":"
            + BenchCaptures.Version.ToString(CultureInfo.InvariantCulture) + ",\"shots\":[" + String.Join(",",entries) + "]}");
        var at = DateTime.ParseExact(name,"yyyyMMdd-HHmmss",CultureInfo.InvariantCulture,DateTimeStyles.AssumeUniversal | DateTimeStyles.AdjustToUniversal);
        return new BenchRecord { Folder = run, Status = "complete", Fps = fps, Low1 = low, Launcher = version, At = at, Warm = true,
            Settings = new Dictionary<string,object> { {"launcher",version}, {"console","series-x"}, {"resolution","2560x1440"}, {"upscaler","dlss"}, {"upscaler_mode",mode},
                {"frame_generation","off"}, {"ray_tracing","console"}, {"gpu","NVIDIA GeForce RTX 4070"} } };
    }
    static BenchRecord BlindCopy(BenchRecord r) {
        return new BenchRecord { Folder = r.Folder, Status = r.Status, Fps = r.Fps, Low1 = r.Low1, Launcher = r.Launcher, At = r.At, Warm = r.Warm, Route = r.Route,
            Settings = new Dictionary<string,object>(r.Settings) };
    }
    static List<string> BlindSaid(DependencyObject node) {
        var said = new List<string>();
        foreach (var e in LogicalAll<FrameworkElement>(node)) {
            var text = e as TextBlock;
            if (text != null) said.Add(text.Text);
            var content = e as ContentControl;
            if (content != null && content.Content is string) said.Add((string)content.Content);
            if (e.ToolTip != null) said.Add(Convert.ToString(e.ToolTip,CultureInfo.InvariantCulture));
            said.Add(AutomationProperties.GetName(e)); said.Add(AutomationProperties.GetHelpText(e)); said.Add(AutomationProperties.GetItemStatus(e));
        }
        return said.Where(s => !String.IsNullOrEmpty(s)).ToList();
    }
    sealed class BlindDrawStandIn : Random {
        readonly int value;
        internal BlindDrawStandIn(int value) { this.value = value; }
        public override int Next(int maxValue) { return Math.Min(value,maxValue - 1); }
        protected override double Sample() { return value == 0 ? 0.25 : 0.75; }
    }
    sealed class BlindKeySource : PresentationSource {
        Visual root;
        public override Visual RootVisual { get { return root; } set { root = value; } }
        public override bool IsDisposed { get { return false; } }
        protected override CompositionTarget GetCompositionTargetCore() { return null; }
    }
}
}
