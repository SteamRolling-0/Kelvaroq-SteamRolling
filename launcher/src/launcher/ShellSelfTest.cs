// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Globalization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static Action<ProcessStartInfo> LaunchProbe;
    internal static Func<HardwareCheck> CommitRowProbe;
    internal static Func<bool> EngineRunningProbe;
    internal static Action<string> CopyProbe, OpenProbe;

    static HashSet<Task> checkWrites;
    internal static void JoinCheckWrites(Action check) {
        var tasks = new HashSet<Task>();
        checkWrites = tasks;
        try { check(); }
        finally {
            try {
                while (true) {
                    Task[] batch;
                    lock (tasks) {
                        if (tasks.Count == 0) break;
                        batch = tasks.ToArray(); tasks.Clear();
                    }
                    Task.WhenAll(batch).GetAwaiter().GetResult();
                }
            } finally { checkWrites = null; }
        }
    }

    static void UiContext() {
        if (!(System.Threading.SynchronizationContext.Current is System.Windows.Threading.DispatcherSynchronizationContext))
            System.Threading.SynchronizationContext.SetSynchronizationContext(
                new System.Windows.Threading.DispatcherSynchronizationContext(System.Windows.Threading.Dispatcher.CurrentDispatcher));
    }
    static void Require(bool ok,string detail) { if (!ok) throw new InvalidOperationException(detail); }
    static void PumpUntil(Func<bool> done,int ms,string what) {
        var until = DateTime.UtcNow.AddMilliseconds(ms);
        while (!done()) {
            if (DateTime.UtcNow > until) throw new TimeoutException(what);
            var frame = new System.Windows.Threading.DispatcherFrame();
            System.Windows.Threading.Dispatcher.CurrentDispatcher.BeginInvoke(System.Windows.Threading.DispatcherPriority.Background,new Action(delegate { frame.Continue = false; }));
            System.Windows.Threading.Dispatcher.PushFrame(frame);
            if (!done()) System.Threading.Thread.Sleep(15);
        }
    }
    static Shell ShellIn(string home,Preferences p) {
        try { File.Delete(GraphicsSettings.PathIn(home)); } catch (IOException) {} catch (UnauthorizedAccessException) {}
        var shell = new Shell(home,p,false);
        if (shell.locale.Code != p.language) throw new InvalidOperationException("the window check runs in " + shell.locale.Code + ", not " + p.language);
        return shell;
    }
    internal static void WarmWideChecks(string home) {
        UiContext();
        Motion.Still = true;
        var problems = new List<string>();
        var sizes = new[]{ new Size(1280,800), new Size(1440,900), new Size(1600,1000), WideSize, new Size(2560,1392) };
        int lines = 0;
        foreach (string lang in Locale.Codes)
            foreach (var size in sizes) {
                var p = new Preferences { onboarded = true, language = lang };
                var shell = new Shell(home,p,true);
                Demo.Fill(p);
                shell.current = p.library[0];
                shell.WarmWideDemo();
                shell.page = "warmup"; shell.view = size; shell.Draw();
                for (int pass = 0; pass < 2; pass++) { shell.root.Measure(size); shell.root.Arrange(new Rect(size)); shell.root.UpdateLayout(); }
                string where = lang + " " + size.Width + "x" + size.Height;
                int found = 0;
                foreach (var columns in Below<Columns>(shell.root))
                    foreach (var line in columns.Children.OfType<Border>()) { found++; problems.AddRange(Overflows(line).Select(x => where + ": " + x)); }
                if (found == 0) problems.Add(where + ": no game line laid out");
                lines += found;
            }
        if (problems.Count > 0) throw new InvalidOperationException("warmWide: " + problems.Count + " problem(s): " + String.Join(" | ",problems.Take(12)));
        Console.WriteLine("warmWide: " + lines + " game lines whole at " + sizes.Length + " window sizes (1920 x 1032 maximized among them) in " + Locale.Codes.Length + " languages");
    }
    internal static void DialogFitChecks(string home) {
        UiContext();
        Motion.Still = true;
        var problems = new List<string>();
        var sizes = new[]{ new Size(1280,600), new Size(1366,720), new Size(1536,826), WideSize };
        int seen = 0;
        foreach (string lang in new[]{"en","fr","de","ru"})
            foreach (var size in sizes)
                foreach (bool crashed in new[]{true,false}) {
                    var p = new Preferences { onboarded = true, language = lang };
                    var shell = new Shell(home,p,true);
                    Demo.Fill(p);
                    shell.current = p.library[0]; shell.view = size; shell.Draw();
                    Action lay = delegate { for (int pass = 0; pass < 2; pass++) { shell.root.Measure(size); shell.root.Arrange(new Rect(size)); shell.root.UpdateLayout(); } };
                    lay();
                    if (crashed) shell.ShowReport(new Crash { Game = p.library[0], Code = 1, EngineCode = 4, Cause = "device-removed",
                        Summary = "device removed: the graphics card stopped answering (DXGI_ERROR_DEVICE_HUNG)", Engine = "kelvaroq 0.1.0 f962b38e",
                        ReportPath = @"%APPDATA%\Kelvaroq\crash-20261128-101500.txt", Duration = TimeSpan.FromMinutes(42), Detail = Demo.LogTail.Last() });
                    else shell.ShowReport(null,true);
                    lay();
                    string where = lang + " " + size.Width + "x" + size.Height + (crashed ? " crash report" : " report an issue");
                    var shade = shell.overlay.Children.OfType<Grid>().LastOrDefault();
                    if (shade == null) { problems.Add(where + ": not shown"); continue; }
                    foreach (string key in new[]{"saveReport","close"}) {
                        var label = Below<TextBlock>(shade).FirstOrDefault(t => t.Text == shell.T(key) && t.ActualWidth > 0);
                        if (label == null) { problems.Add(where + ": no " + key); continue; }
                        var at = label.TransformToAncestor(shell.root).TransformBounds(new Rect(label.RenderSize));
                        if (at.Top < -0.5 || at.Bottom > size.Height + 0.5) problems.Add(where + ": " + key + " at " + Math.Round(at.Top) + ".." + Math.Round(at.Bottom) + " of " + size.Height);
                        seen++;
                    }
                }
        {
            var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },true);
            var card = new Grid(); var face = new Chamfer(); var content = new StackPanel(); var text = new StackPanel(); var actions = new WrapPanel();
            text.Children.Add(actions); content.Children.Add(text); face.Child = content; card.Children.Add(face);
            try {
                shell.FitDialog(card,face,content,actions);
                var dock = face.Child as DockPanel;
                if (dock == null || actions.Parent != dock || text.Children.Contains(actions) || DockPanel.GetDock(actions) != Dock.Bottom) problems.Add("actions in a panel of the content: not at the card's foot");
            } catch (InvalidOperationException e) { problems.Add("actions in a panel of the content: " + e.Message); }
        }
        if (problems.Count > 0) throw new InvalidOperationException("dialogFit: " + problems.Count + " problem(s): " + String.Join(" | ",problems.Take(10)));
        Console.WriteLine("dialogFit: Save and Close in sight in " + seen / 2 + " reports, " + sizes.Length + " window sizes, 4 languages");
    }
    internal static void DialogScrollChecks(string home) {
        UiContext();
        Motion.Still = true;
        var problems = new List<string>();
        int cards = 0, controls = 0;
        foreach (string lang in new[]{"en","fr","de","ru"})
            foreach (var size in new[]{ new Size(1280,600), new Size(1366,720), new Size(1280,520) }) {
                var p = new Preferences { onboarded = true, language = lang };
                var shell = new Shell(home,p,true);
                Demo.Fill(p);
                shell.current = p.library[0]; shell.view = size; shell.Draw();
                Action lay = delegate { for (int pass = 0; pass < 2; pass++) { shell.root.Measure(size); shell.root.Arrange(new Rect(size)); shell.root.UpdateLayout(); } };
                lay();
                shell.ShowBenchStart(p.library[0]);
                lay();
                string where = lang + " " + size.Width + "x" + size.Height;
                var shade = shell.overlay.Children.OfType<Grid>().LastOrDefault();
                var scroll = shade == null ? null : Below<ScrollViewer>(shade).FirstOrDefault(s => s.ScrollableHeight > 0);
                if (scroll == null) { problems.Add(where + ": the card does not scroll"); continue; }
                var bar = scroll.Template.FindName("PART_VerticalScrollBar",scroll) as System.Windows.Controls.Primitives.ScrollBar;
                if (bar == null || !VisibleInLayout(bar) || bar.ActualWidth <= 0) { problems.Add(where + ": no bar shown"); continue; }
                var barAt = bar.TransformToAncestor(shell.root).TransformBounds(new Rect(bar.RenderSize));
                var viewAt = scroll.TransformToAncestor(shell.root).TransformBounds(new Rect(scroll.RenderSize));
                var content = scroll.Content as DependencyObject;
                if (content == null) { problems.Add(where + ": no content"); continue; }
                cards++;
                int inSight = 0;
                foreach (var c in Below<Control>(content).Where(c => VisibleInLayout(c) && c.ActualWidth > 0 && c.ActualHeight > 0)) {
                    var at = c.TransformToAncestor(shell.root).TransformBounds(new Rect(c.RenderSize));
                    if (at.Bottom <= viewAt.Top || at.Top >= viewAt.Bottom) continue;
                    controls++; inSight++;
                    if (at.Right > barAt.Left + 0.5 && at.Left < barAt.Right - 0.5)
                        problems.Add(where + ": " + c.GetType().Name + " " + (System.Windows.Automation.AutomationProperties.GetName(c) ?? "") + " at " + Math.Round(at.Left) + ".." + Math.Round(at.Right)
                            + " under the bar at " + Math.Round(barAt.Left) + ".." + Math.Round(barAt.Right));
                }
                if (inSight == 0) problems.Add(where + ": no control in sight");
            }
        if (problems.Count > 0) throw new InvalidOperationException("dialogScroll: " + problems.Count + " problem(s): " + String.Join(" | ",problems.Take(10)));
        Console.WriteLine("dialogScroll: the benchmark card scrolls in " + cards + " windows, its bar beside " + controls + " controls in sight, none under it");
    }
    internal static List<string> BenchNoteTexts(string home,List<BenchRecord> runs,BenchRecord a,BenchRecord b,BenchEnv env,string noteFolder) {
        UiContext();
        Motion.Still = true;
        var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },true);
        var texts = new List<string>();
        texts.AddRange(LogicalTexts(shell.BenchRuns(null,runs,new List<BenchRecord>(),new Button(),delegate {})));
        int before = shell.overlay.Children.Count;
        shell.ShowBenchCompare(null,a,b);
        if (shell.overlay.Children.Count > before) texts.AddRange(LogicalTexts(shell.overlay.Children[shell.overlay.Children.Count - 1]));
        var box = shell.BenchEnvBox(env);
        if (box != null) texts.AddRange(LogicalTexts(box));
        texts.AddRange(LogicalTexts(shell.RunNoteEditor(noteFolder)));
        return texts;
    }
    internal static void BenchShotsWindow(string home,string run,string bare,BenchRecord a,BenchRecord b) {
        UiContext();
        Motion.Still = true;
        var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },true);
        var en = shell.locale;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("benchShots (window): " + what); };
        Func<object,List<string>> texts = node => LogicalTexts(node).ToList();
        var click = new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent);
        var box = shell.BenchShotsBox(run,Benchmark.Builtin);
        need(box != null && shell.BenchShotsBox(bare,Benchmark.Builtin) == null && shell.BenchShotsBox(null,Benchmark.Builtin) == null,"the captures' box only with captures");
        var shown = texts(box);
        need(shown.Contains(en.T("benchShots")) && shown.Contains(shell.ZoneName(Benchmark.Builtin,1)) && shown.Contains(shell.ZoneName(Benchmark.Builtin,2))
            && shown.Count(t => t == shell.ShotHour(12)) == 2 && shown.Count(t => t == shell.ShotHour(22)) == 1,"a row a zone, the hour under each: " + String.Join(" | ",shown));
        var tiles = LogicalAll<Button>(box).ToList();
        need(tiles.Count == 3 && LogicalAll<Image>(box).Count() == 3,"three tiles (" + tiles.Count + ")");
        int before = shell.overlay.Children.Count;
        tiles[0].RaiseEvent(click);
        need(shell.overlay.Children.Count == before + 1,"a tile opens");
        var large = shell.overlay.Children[shell.overlay.Children.Count - 1];
        var said = texts(large);
        need(said.Contains(shell.ZoneName(Benchmark.Builtin,1) + " · " + shell.ShotHour(12)) && said.Contains(en.T("benchShotOpen")),"one large: " + String.Join(" | ",said));
        string opened = null; var probe = OpenProbe;
        OpenProbe = url => opened = url;
        try { LogicalAll<Button>(large).First(x => System.Windows.Automation.AutomationProperties.GetName(x) == en.T("benchShotOpen")).RaiseEvent(click); } finally { OpenProbe = probe; }
        need(opened != null && Path.GetFileName(opened) == "zone1-12h-q1.jpg" && File.Exists(opened),"« Open in the viewer »: " + opened);
        LogicalAll<Button>(large).First(x => System.Windows.Automation.AutomationProperties.GetName(x) == en.T("close")).RaiseEvent(click);
        need(shell.overlay.Children.Count == before,"Close");
        shell.ShowBenchCompare(null,a,b);
        var compared = texts(shell.overlay.Children[shell.overlay.Children.Count - 1]);
        need(compared.Contains(en.T("benchShots")) && compared.Count(t => t == en.T("benchShotNone")) == 3 && compared.Contains(en.T("benchShotAt_1")) && compared.Contains(en.T("benchShotAt_3"))
            && compared.Any(t => t.Contains(a.Version) && t.Contains("\n")) && compared.Any(t => t.Contains(b.Version) && t.Contains("\n")),"two runs compared: " + String.Join(" | ",compared));
        Console.WriteLine("benchShots (window): a row a zone, one large, two compared (" + compared.Count(t => t == en.T("benchShotNone")) + " sides without)");
    }
    static IEnumerable<T> LogicalAll<T>(object node) where T : class {
        var mine = node as T;
        if (mine != null) yield return mine;
        var d = node as DependencyObject;
        if (d == null) yield break;
        foreach (var child in LogicalTreeHelper.GetChildren(d))
            foreach (var found in LogicalAll<T>(child)) yield return found;
    }
    static void Pump(Func<bool> done,int ms) {
        var until = DateTime.UtcNow.AddMilliseconds(ms);
        while (!done() && DateTime.UtcNow < until) {
            var frame = new System.Windows.Threading.DispatcherFrame();
            System.Windows.Threading.Dispatcher.CurrentDispatcher.BeginInvoke(System.Windows.Threading.DispatcherPriority.Background,
                new System.Windows.Threading.DispatcherOperationCallback(f => { ((System.Windows.Threading.DispatcherFrame)f).Continue = false; return null; }),frame);
            System.Windows.Threading.Dispatcher.PushFrame(frame);
            System.Threading.Thread.Sleep(20);
        }
    }
    static IEnumerable<string> LogicalTexts(object node) {
        var text = node as TextBlock;
        if (text != null) yield return text.Text;
        var field = node as TextBox;
        if (field != null) yield return field.Text;
        var d = node as DependencyObject;
        if (d == null) yield break;
        foreach (var child in LogicalTreeHelper.GetChildren(d))
            foreach (var said in LogicalTexts(child)) yield return said;
    }
    static bool VisibleInLayout(DependencyObject node) {
        for (var at = node; at != null; at = VisualTreeHelper.GetParent(at)) {
            var e = at as UIElement;
            if (e != null && e.Visibility != Visibility.Visible) return false;
        }
        return true;
    }
    static IEnumerable<T> Below<T>(DependencyObject node) where T : DependencyObject {
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(node); i++) {
            var child = VisualTreeHelper.GetChild(node,i);
            var hit = child as T;
            if (hit != null) yield return hit;
            foreach (var deeper in Below<T>(child)) yield return deeper;
        }
    }
    static List<string> Overflows(FrameworkElement line) {
        var items = new List<FrameworkElement>();
        Gather(line,items);
        var said = new List<string>();
        var rects = items.Select(x => x.TransformToAncestor(line).TransformBounds(new Rect(x.RenderSize))).ToList();
        for (int i = 0; i < items.Count; i++) {
            var at = rects[i];
            for (var up = VisualTreeHelper.GetParent(items[i]) as FrameworkElement; up != null; up = VisualTreeHelper.GetParent(up) as FrameworkElement) {
                var box = up.TransformToAncestor(line).TransformBounds(new Rect(up.RenderSize));
                if (at.Left < box.Left - 0.5 || at.Right > box.Right + 0.5) {
                    said.Add(Named(items[i]) + " past its " + up.GetType().Name + " by " + Math.Round(Math.Max(box.Left - at.Left,at.Right - box.Right)) + " px");
                    break;
                }
                if (up == line) break;
            }
            var text = items[i] as TextBlock;
            if (text != null && text.TextWrapping == TextWrapping.NoWrap && text.TextTrimming != TextTrimming.None) {
                var face = new Typeface(text.FontFamily,text.FontStyle,text.FontWeight,text.FontStretch);
                double whole = new FormattedText(text.Text,CultureInfo.InvariantCulture,FlowDirection.LeftToRight,face,text.FontSize,Brushes.Black,1.0).WidthIncludingTrailingWhitespace;
                if (whole > text.ActualWidth + 0.5) said.Add(Named(text) + " trimmed (" + Math.Round(whole) + " px in " + Math.Round(text.ActualWidth) + ")");
            }
            for (int j = i + 1; j < items.Count; j++) {
                var both = Rect.Intersect(at,rects[j]);
                if (!both.IsEmpty && both.Width > 1 && both.Height > 1) said.Add(Named(items[i]) + " over " + Named(items[j]));
            }
        }
        return said;
    }
    static void Gather(DependencyObject node,List<FrameworkElement> items) {
        var ui = node as FrameworkElement;
        if (ui != null && (ui.Visibility != Visibility.Visible || ui.ActualWidth <= 0)) return;
        if (ui is Button) { items.Add(ui); return; }
        var text = ui as TextBlock;
        if (text != null) { if (!String.IsNullOrWhiteSpace(text.Text)) items.Add(text); return; }
        if (ui != null && ui.ClipToBounds) return;
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(node); i++) Gather(VisualTreeHelper.GetChild(node,i),items);
    }
    static string Named(FrameworkElement e) {
        var text = e as TextBlock;
        string what = text != null ? text.Text : System.Windows.Automation.AutomationProperties.GetName(e);
        if (String.IsNullOrEmpty(what) && e is Button) what = Convert.ToString(((Button)e).Content);
        return (e is Button ? "button " : "") + "«" + (what ?? "").Replace("\n"," ") + "»";
    }

    internal static void StaleBenchChecks(string root,string home) {
        RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
        UiContext();
        string title = Path.Combine(root,"title"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        string[] hooks = { Path.Combine(root,"hooks","scripthook.dll"), Path.Combine(root,"hooks","trainer.dll") };
        var results = new List<string>();
        int failed = 0;
        ProcessStartInfo got = null;
        LaunchProbe = s => got = s;
        Func<ProcessStartInfo,Preferences,string> normal = (s,p) => {
            if (s == null) return "no play command";
            var env = s.EnvironmentVariables;
            var wrong = new List<string>();
            var keys = env.Keys.Cast<string>().Where(k => k.StartsWith("benchmark_",StringComparison.OrdinalIgnoreCase)).Select(k => k.ToUpperInvariant()).ToList();
            if (keys.Count > 0) wrong.Add(keys.Count + " BENCHMARK_* variable(s)" + (keys.Contains("BENCHMARK_SHVI_ROOT") ? ", BENCHMARK_SHVI_ROOT among them" : ""));
            if (!String.Equals(env["KELVAROQ_DATA_DIR"],p.ActiveData,StringComparison.OrdinalIgnoreCase))
                wrong.Add("KELVAROQ_DATA_DIR " + (env["KELVAROQ_DATA_DIR"] != null && env["KELVAROQ_DATA_DIR"].IndexOf(Path.DirectorySeparatorChar + "benchmarks" + Path.DirectorySeparatorChar,StringComparison.OrdinalIgnoreCase) >= 0
                    ? "is the benchmark's save copy" : "= " + env["KELVAROQ_DATA_DIR"]));
            if (env["KELVAROQ_LOAD_DLLS"] != String.Join(";",hooks)) wrong.Add("KELVAROQ_LOAD_DLLS " + (env["KELVAROQ_LOAD_DLLS"] != null && env["KELVAROQ_LOAD_DLLS"].IndexOf("shvi_core.dll",StringComparison.OrdinalIgnoreCase) >= 0
                ? "has the benchmark's hook after the player's" : "= " + (env["KELVAROQ_LOAD_DLLS"] ?? "(unset)")));
            if (env["KELVAROQ_MODS"] != "loose.dll") wrong.Add("KELVAROQ_MODS = " + (env["KELVAROQ_MODS"] ?? "(unset)"));
            foreach (var k in new[]{"KELVAROQ_KEYS_FILE","KELVAROQ_FRAME_FILE"}) if (env.ContainsKey(k)) wrong.Add(k + " set (the benchmark's)");
            if (env["KELVAROQ_KEYS"] == "10:Enter") wrong.Add("KELVAROQ_KEYS = 10:Enter (the benchmark's)");
            if (s.Arguments.IndexOf("benchmark",StringComparison.OrdinalIgnoreCase) >= 0) wrong.Add("the command line names a benchmark");
            if (env[SessionEnd.RelaunchEnv] != "1") wrong.Add(SessionEnd.RelaunchEnv + " = " + (env[SessionEnd.RelaunchEnv] ?? "(unset)"));
            return wrong.Count == 0 ? null : String.Join("; ",wrong);
        };
        Action<string,Action<Shell,GameEntry>,Action<Shell>,Func<Shell,Preferences,ProcessStartInfo,string>> scenario = (name,setup,after,check) => {
            string why;
            try {
                var p = new Preferences { onboarded = true, language = "en" };
                p.scriptHooks.AddRange(hooks); p.mods.Add("loose.dll");
                var shell = new Shell(home,p,false);
                var g = shell.AddGame(Path.Combine(title,"title.exe")); g.preload = false; g.shaders = "ready";
                g.outputOffered = true;
                CommitRowProbe = null; EngineRunningProbe = () => false; shell.commitAccepted = true;
                got = null;
                setup(shell,g);
                if (got != null && after != null) why = "the cancelled benchmark started a play command";
                else {
                    if (after != null) { after(shell); got = null; shell.overlay.Children.Clear(); shell.Launch(g); }
                    why = check(shell,p,got);
                }

            } catch (Exception e) { why = "threw " + e.GetType().Name + ": " + e.Message; }
            if (why != null) failed++;
            results.Add("staleBench " + name + ": " + (why == null ? "PASS" : "FAIL: " + why));
        };
        Func<Shell,Preferences,ProcessStartInfo,string> play = (shell,p,s) => normal(s,p);
        scenario("commit-question",(shell,g) => {
            shell.commitAccepted = false;
            CommitRowProbe = () => new HardwareCheck { Key = "commit", State = CheckState.Warn, Value = "Windows can commit 12 GB", Advice = "Let Windows manage the paging file." };
            shell.RunBenchmark(g);
        },shell => { shell.overlay.Children.Clear(); shell.commitAccepted = true; },play);
        scenario("shader-preparation",(shell,g) => {
            shell.warmGame = new GameEntry { path = g.path };
            shell.RunBenchmark(g);
        },shell => { shell.warmGame = null; },play);
        scenario("engine-running",(shell,g) => {
            EngineRunningProbe = () => true;
            shell.RunBenchmark(g);
        },shell => { EngineRunningProbe = () => false; },play);
        scenario("benchmark-launch",(shell,g) => shell.RunBenchmark(g),null,(shell,p,s) => {
            if (s == null) return "no play command";
            var env = s.EnvironmentVariables;
            string run = env["BENCHMARK_SHVI_ROOT"];
            if (String.IsNullOrEmpty(run)) return "no BENCHMARK_SHVI_ROOT";
            string hook = Path.Combine(run,"shvi","shvi_core.dll");
            var wrong = new List<string>();
            string dlls = env["KELVAROQ_LOAD_DLLS"] ?? "";
            if (dlls != hook) wrong.Add(hooks.All(h => dlls.IndexOf(h,StringComparison.OrdinalIgnoreCase) >= 0)
                ? "KELVAROQ_LOAD_DLLS has the player's " + hooks.Length + " hooks before the benchmark's (the tester's case)" : "KELVAROQ_LOAD_DLLS = " + dlls);
            if (env.ContainsKey("KELVAROQ_MODS")) wrong.Add("KELVAROQ_MODS = " + env["KELVAROQ_MODS"] + " (the player's mods in the measure)");
            if (!String.Equals(env["KELVAROQ_DATA_DIR"],Path.Combine(run,"data"),StringComparison.OrdinalIgnoreCase)) wrong.Add("KELVAROQ_DATA_DIR = " + env["KELVAROQ_DATA_DIR"]);
            if (env[SessionEnd.RelaunchEnv] != "1") wrong.Add(SessionEnd.RelaunchEnv + " = " + (env[SessionEnd.RelaunchEnv] ?? "(unset)"));
            return wrong.Count == 0 ? null : String.Join("; ",wrong);
        });
        string log = Path.Combine(home,"launcher.log");
        scenario("left-over-state",(shell,g) => {
            shell.bench = new BenchRun { Folder = Path.Combine(home,"benchmarks","left-over") };
            try { File.Delete(log); } catch (IOException) {}
        },shell => {},(shell,p,s) => {
            string why = normal(s,p);
            if (why != null) return why;
            if (!File.Exists(log) || File.ReadAllText(log).IndexOf("stale benchmark state cleared",StringComparison.Ordinal) < 0) return "launcher.log has no \"stale benchmark state cleared\" line";
            return null;
        });
        LaunchProbe = null; CommitRowProbe = null; EngineRunningProbe = null;
        foreach (var line in results) Console.WriteLine(line);
        Console.WriteLine("staleBench: " + (results.Count - failed) + " of " + results.Count + " passed");
        if (failed > 0) throw new InvalidOperationException("staleBench: " + failed + " of " + results.Count + " failed");
    }
    internal static void BenchConfigsChecks(string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("benchConfigs: " + what); };
        foreach (var code in Locale.Codes) {
            var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
            var g = shell.prefs.library.FirstOrDefault();
            if (AdapterSettings.Enabled) {
                shell.hardware = null;
                need(!shell.NvidiaCard(),code + ": no NVIDIA preview without an adapter");
                shell.hardware = new Hardware { gpus = new[]{ new Gpu { vendor = 0x1002 } } };
                need(!shell.NvidiaCard(),code + ": no NVIDIA preview on AMD");
            }
            shell.hardware = Hardware.Sample();
            need(g != null && shell.NvidiaCard(),code + ": a preview game on an NVIDIA card");
            int before = shell.overlay.Children.Count;
            shell.configsDraft = null;
            try { shell.ShowBenchConfigsStart(g); }
            catch (Exception e) { throw new InvalidOperationException("benchConfigs: " + code + ": the start card threw " + e.GetType().Name + ": " + e.Message); }
            need(shell.overlay.Children.Count > before,code + ": the start card is shown");
            need(shell.configsDraft != null && shell.configsDraft.Count >= BenchConfigs.Least,code + ": its configurations drafted");
            Func<int[],ConfigOption> dlaa = output => shell.UpscalerOptions(shell.NvidiaCard(),false,output).Single(o => o.Label == "DLSS DLAA");
            int[] most = GraphicsSettings.RenderSize(7680,4320,100);
            var held = dlaa(new[]{7680,4320});
            need(!GraphicsSettings.DlaaOffered(7680,4320) && held.Lock != null && held.Lock.Contains(most[0] + " × " + most[1]),
                code + ": DLAA greyed at 7680 x 4320 with the size it is held at (" + (held.Lock ?? "none") + ")");
            need(dlaa(new[]{3840,2160}).Lock == null && dlaa(new[]{5120,2880}).Lock == null,code + ": DLAA offered at 3840 x 2160 and 5120 x 2880");
            need(shell.UpscalerOptions(false,false,new[]{2560,1440}).Single(o => o.Label == "DLSS DLAA").Lock == shell.T("upscalerMenuNoDlss"),
                code + ": without DLSS, DLAA greyed with DLSS's own reason");
        }
        Console.WriteLine("benchConfigs: the start card in " + Locale.Codes.Length + " languages with DLSS, DLAA greyed above the engine's most only");
    }
    internal static void AutoPrepareChecks(string root,string home) {
        UiContext();
        string title = Path.Combine(root,"title-prep"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        string other = Path.Combine(root,"title-other"); Directory.CreateDirectory(other);
        File.WriteAllText(Path.Combine(other,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='other.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(other,"other.exe"),"a stand-in, not a title");
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("autoPrepare: " + what); };
        var started = new List<GameEntry>();
        BackgroundProbe = x => started.Add(x);
        EngineRunningProbe = () => false;
        try {
            var p = new Preferences { onboarded = true, language = "en", prepLevel = "essential" };
            need(p.preload,"preload on by default");
            var shell = new Shell(home,p,false);
            var g = shell.AddGame(Path.Combine(title,"title.exe"));
            var h = shell.AddGame(Path.Combine(other,"other.exe"));
            string key = Product.Build().cache_digest;
            foreach (var x in new[]{ g, h }) { x.shaders = "ready"; x.shaderBuild = "engine-a"; x.shaderCache = "cache-key-1"; x.pipelines = 102000; x.prepared = 102000; }
            h.preload = false;
            shell.outdatedPrepare = null;
            var games = shell.Outdated(null);
            need(games.Count == 2 && key != "cache-key-1","a new engine: both games outdated");
            shell.PrepareOutdated(games,false);
            need(g.autoPrepare && !h.autoPrepare,"the game prepared again by itself; the one with preload off is not");
            need(started.Count == 1 && started[0] == g && shell.bgWarm == g && shell.warmGame == g,"its preparation started in the background");
            need(shell.outdatedPrepare != null,"the game with preload off: the notice and its button, as before");
            need(shell.WarmGivesWay,"the background preparation gives way to the player");
            var pill = shell.PrepPill() as System.Windows.Controls.Border;
            need(pill != null && pill.Visibility == System.Windows.Visibility.Visible && shell.prepPercent != null,"the rail shows it");
            shell.Launch(g);
            need(shell.warmThenPlay == g && shell.page == "warmup" && !shell.warmSkip,"Play on its game joins it");
            string reason;
            need(shell.PlayStateOf(g,out reason) == PlayState.Preparing,"joined: its Play says it prepares");
            shell.CancelThenPlay(g);
            need(shell.warmThenPlay == null && !shell.warmSkip && shell.warmGame == g,"Cancel: back to the background");
            need(shell.PlayStateOf(h,out reason) != PlayState.Preparing && reason != shell.T("playWaitsWarm",g.Title),"another game is not held by it");
            shell.Launch(h);
            need(shell.launchAfterWarm == h && shell.warmSkip,"Play on another game: the preparation pauses for it");
            shell.warmGame = null; shell.bgWarm = null; shell.launchAfterWarm = null; shell.warmSkip = false;
            g.shaders = "needed"; g.prepared = 42870;
            started.Clear();
            need(shell.ResumeBackground() && started.Count == 1 && started[0] == g,"taken up again after the game");
            shell.warmGame = null; shell.bgWarm = null; shell.bgHeld.Add(g); started.Clear();
            need(!shell.ResumeBackground() && started.Count == 0,"paused by the player: not taken up again in this run");
            shell.SettingsSaved.GetAwaiter().GetResult();
            var saved = Preferences.Load(home);
            var again = saved.library.FirstOrDefault(x => x.path == g.path);
            var other2 = saved.library.FirstOrDefault(x => x.path == h.path);
            need(again != null && other2 != null && again.autoPrepare && again.shaders != "ready" && !other2.autoPrepare,"the pending preparation saved");
            var next = new Shell(home,saved,false);
            started.Clear();
            need(next.ResumeBackground() && started.Count == 1 && started[0] == again && next.bgWarm == again,"the next start takes it up");
            again.shaders = "ready"; again.autoPrepare = false;
            next.warmGame = null; next.bgWarm = null; started.Clear();
            need(!next.ResumeBackground() && started.Count == 0,"done: nothing left to take up");
            need(NextBackground(saved.library,new List<GameEntry>(),path => true) == null,"nothing pending");
        } finally { BackgroundProbe = null; EngineRunningProbe = null; }
        Console.WriteLine("autoPrepare: background after a new engine, joined by Play, paused for another game, taken up again, next start");
    }
    internal static void DriverNoticeChecks(string root,string home) {
        UiContext();
        var titles = new[]{ Path.Combine(root,"title-driver-a"), Path.Combine(root,"title-driver-b") };
        foreach (string t in titles) {
            Directory.CreateDirectory(t);
            File.WriteAllText(Path.Combine(t,"MicrosoftGame.config"),
                "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            File.WriteAllText(Path.Combine(t,"title.exe"),"a stand-in, not a title");
        }
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("driverNotice: " + what); };
        var started = new List<GameEntry>();
        BackgroundProbe = x => started.Add(x);
        EngineRunningProbe = () => false;
        try {
            var p = new Preferences { onboarded = true, language = "en" };
            var shell = new Shell(home,p,false);
            var g = shell.AddGame(Path.Combine(titles[0],"title.exe"));
            var h = shell.AddGame(Path.Combine(titles[1],"title.exe"));
            string key = Product.Build().cache_digest;
            foreach (var x in new[]{ g, h }) { x.shaders = "ready"; x.shaderBuild = "engine-b"; x.shaderCache = key; x.shaderDriver = "566.36"; x.pipelines = 1000; x.prepared = 1000; }
            h.preload = false;
            Func<string,Hardware> machine = driver => new Hardware { gpus = new[]{ new Gpu { name = "NVIDIA Quadro RTX 4000", vendor = 0x10DE, fl12 = true, driver = driver } } };
            need(shell.Outdated(machine("566.36")).Count == 0 && g.shaders == "ready" && h.shaders == "ready","the same driver: nothing to prepare again");
            var games = shell.Outdated(machine("572.16"));
            need(games.Count == 2 && g.shaders == "needed" && h.shaders == "needed","a new driver: both games to prepare again");
            shell.PrepareOutdated(games,true);
            need(g.autoPrepare && !h.autoPrepare && started.Count == 1 && started[0] == g,"preload on: prepared again by itself, in the background");
            need(shell.outdatedTitle == shell.T("driverUpdatedTitle"),"the driver named in the title (" + shell.outdatedTitle + ")");
            string line = shell.T("shadersStaleDriver") + " " + shell.T("shadersAgainAuto",1) + " " + shell.T("shadersAgainYou",1);
            need(shell.outdatedLine == line,"one line: the driver, what runs, what waits (" + shell.outdatedLine + ")");
            need(shell.outdatedPrepare != null && shell.outdatedFollow != null,"its two buttons");
            shell.outdatedFollow.RaiseEvent(new System.Windows.RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            need(shell.page == "warmup","See progress opens the Warm-up page (" + shell.page + ")");
            foreach (var x in new[]{ g, h }) { x.shaders = "ready"; x.autoPrepare = false; x.preload = true; }
            shell.ReportOutdated(new List<GameEntry>(),false,new List<GameEntry>{ g, h });
            need(shell.outdatedTitle == shell.T("engineUpdatedTitle") && shell.outdatedLine == shell.T("shadersStaleEngine") + " " + shell.T("shadersAgainAuto",2),"a new engine: said too");
            need(shell.outdatedPrepare == null && shell.outdatedFollow != null,"nothing left to the player: See progress alone");
            foreach (string code in Locale.Codes) {
                var l = new Locale(code,code);
                need(l.T("shadersAgainAuto","7").Contains("7") && l.T("shadersAgainYou","7").Contains("7") && l.T("shadersStaleDriver") != l.T("shadersStaleEngine")
                    && l.T("prepFollow").Length > 0,"the words in " + code);
            }
        } finally { BackgroundProbe = null; EngineRunningProbe = null; }
        Console.WriteLine("driverNotice: a new driver said in one line, the games prepared again by themselves and the others, See progress");
    }
    internal static void ReadyOnceChecks(string root,string home) {
        UiContext();
        string title = Path.Combine(root,"title-ready"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("readyOnce: " + what); };
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,false);
        var g = shell.AddGame(Path.Combine(title,"title.exe"));
        g.shaders = "ready"; g.pipelines = 1000; g.prepared = 1000;
        System.Windows.FrameworkElement page = null;
        Func<string,bool,int> said = (words,onPlay) => {
            int n = 0;
            var todo = new Stack<Tuple<object,bool>>(); todo.Push(Tuple.Create((object)page,false));
            while (todo.Count > 0) {
                var at = todo.Pop(); object o = at.Item1; bool play = at.Item2;
                var b = o as System.Windows.Controls.Button;
                if (b != null && b.Style == shell.S("PlayStyle")) play = true;
                var t = o as System.Windows.Controls.TextBlock;
                if (t != null && t.Text.Contains(words) && (!onPlay || play)) n++;
                var d = o as System.Windows.DependencyObject;
                if (d != null) foreach (object c in System.Windows.LogicalTreeHelper.GetChildren(d)) todo.Push(Tuple.Create(c,play));
            }
            return n;
        };
        string console = shell.ConsoleName(g.console ?? p.console);
        Action<string,string,int> state = (shaders,words,where) => {
            g.shaders = shaders; page = shell.LibraryPage();
            need(said(words,false) == where,(shaders ?? "never") + ": «" + words + "» said " + said(words,false) + " times on the page, not " + where);
            need(said(words,true) == 0,(shaders ?? "never") + ": «" + words + "» on Play's line");
            string reason;
            if (shell.PlayStateOf(g,out reason) == PlayState.Ready) need(said(console,true) >= 1,(shaders ?? "never") + ": Play's line does not say the console");
        };
        state("ready",shell.T("shadersReady"),1);
        g.prepared = 0;
        state("needed",shell.T("warmupNeeded"),2);
        state(null,shell.T("neverWarmed"),2);
        System.Windows.Controls.Button label = null;
        var look = new Stack<object>(); look.Push(page);
        while (look.Count > 0 && label == null) {
            object o = look.Pop();
            var b = o as System.Windows.Controls.Button;
            if (b != null && (System.Windows.Automation.AutomationProperties.GetName(b) ?? "").StartsWith(shell.T("neverWarmed") + ",",StringComparison.Ordinal)) { label = b; break; }
            var d = o as System.Windows.DependencyObject;
            if (d != null) foreach (object c in System.Windows.LogicalTreeHelper.GetChildren(d)) look.Push(c);
        }
        need(label != null,"the banner's label is not a button");
        shell.page = "library";
        label.RaiseEvent(new System.Windows.RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        need(shell.page == "warmup","the banner's label does not open Warm-up (" + shell.page + ")");
        Console.WriteLine("readyOnce: the shaders' state said once on the banner (Play's line: the console), the card's line for what is left to do, the label opens Warm-up");
    }
    internal static void NewsChannelChecks(string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("newsChannel: " + what); };
        string before = Changelog.ChannelForTests; Changelog.ChannelForTests = null;
        string fixedName = Changelog.Fixed;
        try {
            foreach (var pair in new[]{ new[]{ "stable", "stable" }, new[]{ "preview", "beta" } }) {
                var p = new Preferences { onboarded = true, language = "en", channel = pair[0] };
                p.Validate(home);
                need(p.channel == pair[0],pair[0] + ": kept by the settings");
                var shell = new Shell(home,p,false);
                need(shell.Preview == (pair[0] == "preview"),pair[0] + ": the shell's channel (" + shell.Preview + ")");
                string name = Changelog.Channel(shell.Preview), wanted = fixedName ?? pair[1];
                need(name == wanted,pair[0] + ": the news read " + name + ", not " + wanted);
            }
            need(!Preferences.PreviewChannel("beta") && !Preferences.PreviewChannel(null) && Preferences.PreviewChannel("preview"),"only \"preview\" is the preview channel");
        } finally { Changelog.ChannelForTests = before; }
        Console.WriteLine("newsChannel: stable reads stable, preview reads beta" + (fixedName != null ? " (testers' build: " + fixedName + ")" : ""));
    }
    internal static void PrepLevelsChecks(string root,string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("prepLevels: " + what); };
        var s = Precompile.ParseScope("precompile-check 5792\nprecompile-manifest 102394 101900 494\nprecompile scope essential 5792 5792\n");
        need(s != null && s.Left == 5792 && s.Total == 5792,"the engine's level line");
        need(Precompile.ParseScope("precompile-check 102394\n") == null && Precompile.ParseScope("precompile scope essential 9 8") == null,"no level line: an engine without levels");
        Func<double,int> min = x => (int)Math.Round(x / 60);
        var six = FirstPrep.EssentialSeconds(5792,0,6);
        need(min(six[0]) == 14 && min(six[1]) == 20,"Essential on 6 cores: " + min(six[0]) + " to " + min(six[1]) + " min");
        var eight = FirstPrep.EssentialSeconds(5792,0,8);
        need(min(eight[0]) == 10 && min(eight[1]) == 14,"Essential on 8 cores: " + min(eight[0]) + " to " + min(eight[1]) + " min");
        var sixteen = FirstPrep.EssentialSeconds(5792,0,16);
        need(min(sixteen[0]) == 6 && min(sixteen[1]) == 9,"Essential on 16 cores: " + min(sixteen[0]) + " to " + min(sixteen[1]) + " min");
        need(FirstPrep.EssentialSeconds(5792,0,16,3)[0] > sixteen[1],"fewer threads: longer");
        need(FirstPrep.EssentialPerThread(5) == 1.6 && FirstPrep.EssentialPerThread(12) == 1.2 && FirstPrep.EssentialPerThread(10) > 1.2,"the measured curve");
        need(FirstPrep.EssentialSeconds(0,0,6)[1] == FirstPrep.EssentialSeconds(FirstPrep.TypicalEssential,0,6)[1],"Essential not counted yet: a typical one");
        var measured = FirstPrep.EssentialSeconds(5792,4,6);
        need(measured[0] == measured[1] && min(measured[0]) == 24,"Essential at a measured pace");
        var rest = FirstPrep.Seconds(96602,0,6);
        need(min(rest[0]) == 50 && min(rest[1]) == 90,"the rest on 6 cores: " + min(rest[0]) + " to " + min(rest[1]) + " min");
        string title = Path.Combine(root,"title-levels"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        string other = Path.Combine(root,"title-levels-2"); Directory.CreateDirectory(other);
        File.WriteAllText(Path.Combine(other,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='other.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(other,"other.exe"),"a stand-in, not a title");
        var started = new List<GameEntry>();
        BackgroundProbe = x => started.Add(x); EngineRunningProbe = () => false;
        try {
            var p = new Preferences { onboarded = true, language = "en" };
            var shell = new Shell(home,p,false);
            var g = shell.AddGame(Path.Combine(title,"title.exe"));
            var h = shell.AddGame(Path.Combine(other,"other.exe"));
            need(shell.CompleteChosen && g.fullWanted && h.fullWanted,"Complete the level by default: a game added asks its rest");
            g.shaders = "ready"; g.essentialTotal = 5792; g.pipelines = 5792; g.prepared = 5792; g.fullLeft = 96602; g.fullChecked = true; g.preload = true;
            h.shaders = "ready"; h.fullChecked = true; h.preload = true;
            string line = shell.CompleteLine(g);
            need(line != null && line.Contains(shell.Grouped(96602)),"Complete's line: " + line);
            need(shell.CompleteLine(h) == null,"nothing left: no Complete line");
            need(!shell.T("warmupIntro","x").Contains("15 to 25") && shell.T("warmupIntro","x").Contains("x") && shell.T("warmupScope","y").Contains("y"),"the page's lines take the estimates");
            h.autoPrepare = true; h.shaders = "needed";
            need(shell.ResumeBackground() && started.Count == 1 && started[0] == h && !shell.warmFull,"Essential still to do goes first (" + started.Count + ")");
            shell.Launch(h);
            need(shell.warmThenPlay == h && shell.page == "warmup","Play waits for a background Essential");
            shell.CancelThenPlay(h);
            shell.warmGame = null; shell.bgWarm = null; h.autoPrepare = false; h.shaders = "ready"; started.Clear();
            need(shell.ResumeBackground() && started.Count == 1 && started[0] == g && shell.warmFull,"Complete goes in the background");
            shell.page = "details";
            shell.Launch(g);
            string reason;
            need(shell.warmThenPlay == g && shell.page == "warmup" && !shell.warmSkip && shell.launchAfterWarm == null,"Play waits for a background Complete");
            need(shell.PlayStateOf(g,out reason) == PlayState.Preparing,"joined: its Play says it prepares");
            shell.CancelThenPlay(g);
            need(shell.warmThenPlay == null && !shell.warmSkip && shell.warmGame == g && shell.bgWarm == g,"Cancel: the Complete back to the background");
            shell.SetPrepLevel(false);
            need(!shell.CompleteChosen && !g.fullWanted && shell.warmSkip,"Essential chosen: the Complete under way pauses");
            shell.warmGame = null; shell.bgWarm = null; shell.warmFull = false; shell.warmSkip = false; started.Clear();
            shell.StartComplete(g);
            need(g.fullWanted && started.Count == 1 && started[0] == g && shell.warmFull,"Prepare the rest: Complete in the background");
            shell.Launch(g);
            need(shell.warmThenPlay == null && shell.launchAfterWarm == g && shell.warmSkip,"Essential chosen: Play does not wait for Complete");
            need(shell.PlayStateOf(g,out reason) != PlayState.Preparing,"Essential chosen: Play never shows Complete as a preparation to wait for");
            shell.warmGame = null; shell.bgWarm = null; shell.launchAfterWarm = null; shell.warmSkip = false; started.Clear();
            shell.bgHeld.Add(g);
            need(!shell.ResumeBackground() && started.Count == 0,"Complete paused by the player waits for the next start");
            bool full;
            need(NextBackground(new[]{ g, h },new List<GameEntry>(),x => true,out full) == g && full,"Complete when no Essential is left");
            g.fullLeft = 0; g.fullChecked = true;
            need(NextBackground(new[]{ g, h },new List<GameEntry>(),x => true,out full) == null,"Complete done: nothing left");
            g.fullChecked = false;
            need(NextBackground(new[]{ g, h },new List<GameEntry>(),x => true,out full) == g && full,"a rest never counted: taken");
            g.fullChecked = true;
        } finally { BackgroundProbe = null; EngineRunningProbe = null; }
        Console.WriteLine("prepLevels: Essential first, Complete next in the background, both waited for by Play, Complete given way when Essential is chosen, estimates on this PC");
    }
    internal static void CompleteRunsChecks(string root,string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("completeRuns: " + what); };
        Func<string,string,string> title = (folder,exe) => {
            string dir = Path.Combine(root,folder); Directory.CreateDirectory(dir);
            File.WriteAllText(Path.Combine(dir,"MicrosoftGame.config"),"<Game><ExecutableList><Executable Name='" + exe + "' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            File.WriteAllText(Path.Combine(dir,exe),"a stand-in, not a title");
            return Path.Combine(dir,exe);
        };
        string one = title("title-complete","title.exe"), two = title("title-complete-2","other.exe");
        var started = new List<GameEntry>();
        BackgroundProbe = x => started.Add(x); EngineRunningProbe = () => false;
        Action reset = null;
        try {
            var p = new Preferences { onboarded = true, language = "en", prepLevel = "essential" };
            var shell = new Shell(home,p,false);
            reset = () => { shell.warmGame = null; shell.bgWarm = null; shell.warmFull = false; started.Clear(); };
            var g = shell.AddGame(one);
            g.shaders = "ready"; g.essentialTotal = 5792; g.pipelines = 5792; g.prepared = 5792; g.fullLeft = 0; g.fullChecked = false; g.preload = true;
            need(!g.fullWanted && !shell.ResumeBackground() && started.Count == 0,"Essential chosen: nothing more");
            shell.SetPrepLevel(true);
            need(g.fullWanted && started.Count == 1 && started[0] == g && shell.warmFull,"Complete chosen: the complete preparation starts (" + started.Count + ")");
            reset();
            g.fullChecked = true; g.fullLeft = 0;
            need(!shell.ResumeBackground() && started.Count == 0,"Complete done: nothing starts");
            g.fullLeft = 1000; p.preload = false;
            need(shell.ResumeBackground() && started.Count == 1 && started[0] == g && shell.warmFull,"preload off: Complete still runs");
            reset();
            shell.bgHeld.Add(g);
            need(!shell.ResumeBackground() && started.Count == 0,"paused: held");
            shell.SetPrepLevel(true);
            need(started.Count == 1 && started[0] == g && !shell.bgHeld.Contains(g),"Complete clicked again: the paused one taken up");
            reset();
            var h = shell.AddGame(two);
            need(h.fullWanted,"a game added with Complete chosen asks its rest");
            h.autoPrepare = true; h.shaders = "needed"; h.preload = true; g.fullLeft = 0;
            need(!shell.ResumeBackground() && started.Count == 0,"preload off: no Essential by itself");
            p.preload = true;
            need(shell.ResumeBackground() && started.Count == 1 && started[0] == h && !shell.warmFull,"preload on: the Essential first");
            need(shell.LevelWord(h) == shell.T("levelEssentialThen") && shell.LevelWord(null) == shell.T("levelEssential"),"the row: Essential, then Complete");
            reset();
            h.shaders = "ready"; h.autoPrepare = false; h.fullWanted = false; h.fullChecked = false; h.fullLeft = 0;
            shell.WarmAll(false);
            need(h.fullWanted && started.Count == 1 && started[0] == h && shell.warmFull,"Warm up all: the rest of every game (" + started.Count + ")");
            foreach (string code in Locale.Codes) need(new Locale(code).T("levelEssentialThen").Length > 0,"the words in " + code);
        } finally { BackgroundProbe = null; EngineRunningProbe = null; }
        Console.WriteLine("completeRuns: Complete starts the complete preparation, a game prepared earlier counted first, the preload off or a pause no obstacle, Warm up all asks every game's rest");
    }
    internal static void PrepEngineGuardChecks(string root,string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("prepEngineGuard: " + what); };
        string title = Path.Combine(root,"title-guard"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        var started = new List<GameEntry>();
        BackgroundProbe = x => started.Add(x);
        bool engineLive = true;
        EngineRunningProbe = () => engineLive;
        try {
            var p = new Preferences { onboarded = true, language = "en" };
            var shell = new Shell(home,p,false);
            var g = shell.AddGame(Path.Combine(title,"title.exe"));
            g.autoPrepare = true; g.shaders = "needed"; g.preload = true;
            need(!shell.ResumeBackground() && started.Count == 0,"an engine runs: the preparation does not start");
            engineLive = false;
            need(shell.ResumeBackground() && started.Count == 1,"no engine: it starts");
            Precompile.Register(7001);
            EnginePidsProbe = () => new[]{ 7001 };
            shell.PrepGuardTick();
            need(!shell.warmSkip && !shell.warmEngine,"its own engine: it goes on");
            EnginePidsProbe = () => new[]{ 7001, 9002 };
            shell.PrepGuardTick();
            need(shell.warmSkip && shell.warmEngine,"another engine: paused at once");
            need(!HoldAfter(false,true,false,true,false),"paused for another engine: not held until the next start");
            need(HoldAfter(false,true,false,false,false) && HoldAfter(true,false,false,false,false) && !HoldAfter(false,true,true,false,false),
                "the player's pause and a failure hold it; a game does not");
            need(Precompile.Foreign(new[]{ 9002 }) && !Precompile.Foreign(new[]{ 7001 }) && !Precompile.Foreign(new int[0]),"foreign engines");
            Precompile.Forget(7001);
            need(Precompile.Foreign(new[]{ 7001 }),"an engine it no longer runs is another's");
        } finally { BackgroundProbe = null; EngineRunningProbe = null; EnginePidsProbe = null; }
        Console.WriteLine("prepEngineGuard: no start beside another engine, paused at once when one starts, taken up again after");
    }
    internal static void NextBadgeChecks(string root,string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("nextBadge: " + what); };
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,false);
        string next = shell.T("whenNext");
        Func<FrameworkElement,Panel> headOf = line => (Panel)((OptRow)line).Head;
        Func<FrameworkElement,System.Windows.Controls.Border> badgeOf = line => headOf(line).Children.OfType<System.Windows.Controls.Border>()
            .FirstOrDefault(b => b.Child is System.Windows.Controls.TextBlock && ((System.Windows.Controls.TextBlock)b.Child).Text == next.ToUpper(shell.locale.Culture));
        Func<FrameworkElement,bool> clockOf = line => headOf(line).Children.OfType<System.Windows.Controls.TextBlock>().Any(x => (x.ToolTip as string) == next);
        var card = new System.Windows.Controls.StackPanel();
        var toggle = new System.Windows.Controls.Primitives.ToggleButton();
        var row = shell.Opt(card,"Shader preload","next",null,toggle);
        var badge = badgeOf(row);
        need(badge != null && badge.Visibility == System.Windows.Visibility.Collapsed && clockOf(row),"no game: the clock, no Next launch tag");
        toggle.IsChecked = true;
        need(badge.Visibility == System.Windows.Visibility.Collapsed && shell.pendingNext.Count == 0,"changed with no game: still none");
        var live = shell.Opt(card,"Frame rate","live",null,new System.Windows.Controls.Primitives.ToggleButton());
        need(badgeOf(live) == null && !clockOf(live) && headOf(live).Children.OfType<System.Windows.Controls.Border>().Count() == 0,"Live: nothing said");
        shell.playing = true;
        toggle.IsChecked = false;
        need(badge.Visibility == System.Windows.Visibility.Visible && shell.pendingNext.Contains("Shader preload"),"changed during a game: Next launch");
        var again = shell.Opt(new System.Windows.Controls.StackPanel(),"Shader preload","next",null,new System.Windows.Controls.Primitives.ToggleButton());
        var other = shell.Opt(new System.Windows.Controls.StackPanel(),"Preparation","next",null,new System.Windows.Controls.Primitives.ToggleButton());
        need(badgeOf(again).Visibility == System.Windows.Visibility.Visible && badgeOf(other).Visibility == System.Windows.Visibility.Collapsed,"only the changed row");
        shell.playing = false; shell.ClearPendingNext();
        var after = shell.Opt(new System.Windows.Controls.StackPanel(),"Shader preload","next",null,new System.Windows.Controls.Primitives.ToggleButton());
        need(badgeOf(after).Visibility == System.Windows.Visibility.Collapsed,"the game ended: no tag");
        Console.WriteLine("nextBadge: a clock on what applies at the next start, its tag only for a change made during a game, until it ends; nothing on what is live");
    }
    static IEnumerable<DependencyObject> Logical(DependencyObject node) {
        foreach (object child in LogicalTreeHelper.GetChildren(node)) {
            var d = child as DependencyObject;
            if (d == null) continue;
            yield return d;
            foreach (var deeper in Logical(d)) yield return deeper;
        }
    }
    static string NameOf(DependencyObject d) { return System.Windows.Automation.AutomationProperties.GetName(d) ?? ""; }
    internal static void NarrowRowsChecks(string home) {
        UiContext();
        Motion.Still = true;
        var problems = new List<string>();
        int choices = 0;
        foreach (string code in new[]{"en","fr","de","ru"})
            foreach (var size in new[]{ new Size(853,900), new Size(960,900), new Size(1100,900), new Size(1280,900), WideSize }) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                shell.hardware = Hardware.Sample();
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings";
                shell.demoGraphics = GraphicsSettings.Defaults();
                shell.view = size; shell.Draw();
                for (int tab = 0; tab < GameMenu.Tabs.Length; tab++) {
                    shell.gamePage = tab; shell.advancedOpen.Add(tab);
                    shell.RenderPage(false);
                    for (int pass = 0; pass < 2; pass++) { shell.root.Measure(size); shell.root.Arrange(new Rect(size)); shell.root.UpdateLayout(); }
                    string where = code + " " + size.Width + "x" + size.Height + " category " + tab;
                    if (shell.lastPageFailure != null) { problems.Add(where + ": " + shell.lastPageFailure.Message); continue; }
                    foreach (var choice in Below<RadioButton>(shell.sectionHost).Where(r => VisibleInLayout(r) && r.ActualWidth > 0)) {
                        DependencyObject up = choice;
                        while (up != null && !(up is OptRow)) up = VisualTreeHelper.GetParent(up);
                        var row = up as OptRow;
                        if (row == null) continue;
                        var at = choice.TransformToAncestor(shell.root).TransformBounds(new Rect(choice.RenderSize));
                        var rowAt = row.TransformToAncestor(shell.root).TransformBounds(new Rect(row.RenderSize));
                        choices++;
                        if (at.Left < rowAt.Left - 0.5 || at.Right > rowAt.Right + 0.5)
                            problems.Add(where + ": " + NameOf(row) + " › " + (choice.Content as string ?? NameOf(choice)) + " at " + Math.Round(at.Left) + ".." + Math.Round(at.Right)
                                + " out of its row " + Math.Round(rowAt.Left) + ".." + Math.Round(rowAt.Right));
                    }
                }
            }
        if (choices == 0) problems.Add("no choice measured");
        if (problems.Count > 0) throw new InvalidOperationException("narrowRows: " + problems.Count + " problem(s): " + String.Join(" | ",problems.Take(10)));
        Console.WriteLine("narrowRows: " + choices + " choices whole inside their rows, every category, 5 window widths, 4 languages");
    }
    internal static void SettingsLayoutChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("settingsLayout: " + what); };
        var quality = GameMenu.Settings.Where(s => s.Page == 3 && s.Key != "scaling_mode").Select(s => s.Key).ToList();
        var placed = QualityEssentials.Concat(QualityGroups.SelectMany(gr => gr.Skip(1)).Where(k => k != "dlc")).ToList();
        need(placed.Count == placed.Distinct().Count() && quality.All(placed.Contains) && placed.All(quality.Contains),
            "Game quality: every setting once (" + String.Join(",",quality.Except(placed).Concat(placed.Except(quality))) + ")");
        need(QualityGroups.Select(gr => gr.Length - 1).SequenceEqual(new[]{3,1,14,8,21,10,12,6}),"Game quality's intertitles: 3, DLC, 14, 8, 21, 10, 12, 6");
        need(TabIcons.Length == GameMenu.Tabs.Length && TabIcons.All(i => Icons.NameOf(Icons.Of(i)) == i),"an icon for each category");
        var gone = new[]{"gameSettingsHint","presets","recoAllSet","recoSummary","recoSummaryOne","recoFirst","whenLive","outputKicker","renderKicker","launcherExtras","recoNow",
            "aspectWide","aspectPillarbox","aspectStretch","displayAspectHint","overlayImage","imageFaithful","imageChanged","imageConsole","imageDifferent"};
        var menuGone = new[]{"panel.reset","panel.help.reset","panel.help.recommended"};
        var shared = new[]{"menu.advanced","search.results","search.results_one","menu.reco.differ","menu.reco.differ_one","menu.reco.restore","menu.presets","menu.presets.save",
            "menu.group.display","menu.group.quality","menu.group.memory","menu.group.blur","menu.group.lighting","menu.group.water","menu.group.textures","menu.group.detail",
            "menu.group.effects","menu.group.engine","menu.group.sections","menu.mouse.vehicle_camera","menu.mouse.vehicle_camera.help"};
        need(typeof(Preferences).GetProperty("recoMenuOrder") == null,"prefs.recoMenuOrder gone");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            var gave = gone.Where(k => l.Strings.ContainsKey(k)).ToList();
            need(gave.Count == 0 && l.T("recoRestoreHint").Length > 0 && l.T("presetsHint").Length > 0,code + ": the launcher's texts (" + String.Join(",",gave) + ")");
            var menu = GameMenu.Texts(code);
            var lacks = shared.Where(k => !menu.ContainsKey(k) || menu[k].Length == 0).Concat(menuGone.Where(menu.ContainsKey)).ToList();
            need(lacks.Count == 0,code + ": the menu's texts (" + String.Join(",",lacks) + ")");
            need(menu.ContainsKey("panel.help.title.0") && menu["panel.help.title.0"].Length == 0,code + ": the picture size's help, empty");
            need(GameMenu.Format(menu["search.results"],"13").Contains("13") && GameMenu.Format(menu["menu.reco.differ"],"3").Contains("3"),code + ": the counts");
            need(VehicleCameras.All(c => menu.ContainsKey("menu.mouse.vehicle_camera." + c)),code + ": the vehicle camera's choices");
        }
        foreach (string code in new[]{"en","fr","ru"}) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            shell.hardware = Hardware.Sample();
            var game = p.library[0];
            shell.current = game; shell.page = "details"; shell.detailsTab = "settings";
            var tuned = shell.Tuned;
            need(tuned != null,code + ": the sample PC's recommendation");
            var settings = GraphicsSettings.Defaults();
            Optimizer.Apply(Optimizer.Diff(tuned,settings,game,p,shell.WideDisplay),tuned,settings,game,p,shell.WideDisplay);
            shell.demoGraphics = settings;
            Func<Grid> body = () => {
                need(shell.lastPageFailure == null,code + ": the page built (" + (shell.lastPageFailure == null ? "" : shell.lastPageFailure.Message) + ")");
                var columns = shell.sectionHost.Child as Panel;
                return columns == null ? null : columns as Grid ?? columns.Children.OfType<Grid>().FirstOrDefault();
            };
            Func<string,Button> button = name => Logical(shell.stage).OfType<Button>().FirstOrDefault(b => NameOf(b).StartsWith(name,StringComparison.Ordinal));
            Func<string,Border> pill = name => shell.gameHeadHost == null ? null : Logical(shell.gameHeadHost).OfType<Border>().FirstOrDefault(b => NameOf(b) == name);
            for (int n = 0; n < GameMenu.Tabs.Length; n++) {
                shell.gamePage = n; shell.advancedOpen.Clear(); shell.unavailableOpen.Clear();
                shell.RenderPage(false);
                var grid = body();
                need(grid != null && grid.Children.Count == 2,code + " " + n + ": the categories beside the page");
                var cats = ((Panel)grid.Children[0]).Children.OfType<RadioButton>().ToList();
                var names = cats.Select(r => ((Panel)r.Content).Children.OfType<TextBlock>().Last().Text).ToList();
                need(names.SequenceEqual(GameMenu.Tabs.Select(k => GameMenu.Tr(code,k))),code + ": the nine categories in F10's order");
                need(cats.Count(r => r.IsChecked == true) == 1 && cats[n].IsChecked == true,code + " " + n + ": its category chosen");
                int cards = Logical(grid.Children[1]).OfType<FrameworkElement>().Count(e => (e.Tag as string) == Columns.Card);
                need(cards == 1,code + " " + n + ": one card (" + cards + ")");
                var fold = button(GameMenu.Tr(code,"menu.advanced") + ", ");
                need((fold == null) == (n == 1 || n == 6 || n == 8),code + " " + n + ": Advanced " + (fold == null ? "missing" : "where none is"));
                if (fold == null) continue;
                need(NameOf(fold).EndsWith(", " + shell.T("collapsed"),StringComparison.Ordinal),code + " " + n + ": Advanced closed at first");
                int said = Int32.Parse(NameOf(fold).Split(',')[1].Trim(),CultureInfo.InvariantCulture);
                fold.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                grid = body();
                need(shell.advancedOpen.Contains(n),code + " " + n + ": Advanced opens");
                var adv = Logical(grid.Children[1]).OfType<StackPanel>().FirstOrDefault(s => s.Parent is Border && ((Border)s.Parent).Margin.Left < 0);
                need(adv != null && AdvancedRows(adv) == said,code + " " + n + ": Advanced says " + said + ", holds " + (adv == null ? 0 : AdvancedRows(adv)));
                if (n == 2) need(said == 3,code + ": Ray tracing's Advanced: 3 (" + said + ")");
                if (n == 3) need(said == 76,code + ": Game quality's Advanced: 76 (" + said + ")");
                if (n == 7) need(said == 2,code + ": Sound's Advanced: 2 (" + said + ")");
                var missing = MissingOf(n);
                if (missing.Length > 0) need(button(GameMenu.Tr(code,"menu.unavailable_group") + ", " + missing.Length) != null,code + " " + n + ": the rows not available at the end");
            }
            shell.gamePage = 0; shell.advancedOpen.Clear(); shell.RenderPage(false); body();
            need(pill(shell.T("recoMatches")) != null && button(GameMenu.Tr(code,"menu.reco.restore")) == null,code + ": the pill matches");
            settings.DlssMode = tuned.DlssMode == "dlaa" ? "quality" : "dlaa";
            settings.FrameGeneration = (tuned.FrameGeneration ?? "off") == "off" ? "2x" : "off";
            settings.TitleFrameRate = tuned.FrameRate == "40" ? "60" : "40";
            var off = Optimizer.Diff(tuned,settings,game,p,shell.WideDisplay);
            need(off.Count == 3,code + ": three settings off (" + String.Join(",",off.Select(c => c.Key)) + ")");
            shell.gamePage = 1; shell.RenderPage(false);
            var grid1 = body();
            need(pill(shell.RecoDifferWords(3)) != null && button(GameMenu.Tr(code,"menu.reco.restore")) != null,code + ": the pill says 3, with Restore");
            var cats1 = ((Panel)grid1.Children[0]).Children.OfType<RadioButton>().ToList();
            need(NameOf(cats1[0]).Contains(shell.RecoDifferWords(1)) && NameOf(cats1[1]).Contains(shell.RecoDifferWords(2)) && !NameOf(cats1[3]).Contains(","),
                code + ": each category counts its own (" + NameOf(cats1[0]) + " | " + NameOf(cats1[1]) + ")");
            need(Logical(grid1.Children[1]).OfType<Button>().Count(b => NameOf(b).StartsWith(shell.T("recoApply") + ": ",StringComparison.Ordinal)) == 2,code + ": Apply on the two rows that differ");
            string query = code == "fr" ? "ombre" : "shadow";
            shell.settingsSearch.Text = query;
            var gridS = body();
            var sun = GameMenu.Label(GameMenu.Settings.First(s => s.Key == "directional_shadow_quality"),code,false);
            var found = shell.SearchFound();
            need(found.Contains(sun),code + ": an Advanced row of Image found (" + String.Join(" | ",found) + ")");
            var row = shell.gameRows.First(r => r.Caption == sun);
            need(row.Advanced && row.Category == 0 && Logical(row.Row).OfType<TextBlock>().Any(x => x.Text == GameMenu.Tr(code,"menu.advanced").ToUpper(shell.locale.Culture)),code + ": its Advanced tag");
            need(shell.gameRows.Any(r => r.Category == 2 && r.Row.Parent != null && !r.Advanced),code + ": an essential row of Ray tracing found");
            need(shell.gameResultsTitle.Text == GameMenu.Format(GameMenu.Tr(code,"search.results"),found.Count.ToString(shell.locale.Culture)),code + ": the title counts them");
            var kickers = shell.gameResults.Children.OfType<TextBlock>().Where(x => (x.Tag as string) == KickerTag).Select(x => x.Text).ToList();
            need(kickers.Count >= 3 && kickers[0] == GameMenu.Tr(code,GameMenu.Tabs[0]).ToUpper(shell.locale.Culture),code + ": grouped by category (" + String.Join(",",kickers) + ")");
            var catsS = ((Panel)gridS.Children[0]).Children.OfType<RadioButton>().ToList();
            need(catsS.All(r => r.IsChecked != true) && catsS[8].Opacity < 1 && catsS[0].Opacity == 1,code + ": the categories counted, those without a row dimmed");
            if (code != "ru") need(row.Name.Inlines.OfType<System.Windows.Documents.Run>().Any(r => Fold(r.Text) == query && r.Foreground != null),code + ": the word found marked");
            need(FoundLetters("Sun shadow quality","shadow") != null && FoundLetters("Shadows","adow") == null,"the letters found from a word's start");
            shell.settingsSearch.Text = "";
            shell.gamePage = 0; shell.RenderPage(false); body();
            var open = Logical(shell.gameHeadHost).OfType<Button>().First(b => NameOf(b).StartsWith(GameMenu.Tr(code,"menu.presets"),StringComparison.Ordinal));
            open.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            need(shell.presetsOpen && shell.presetsMenu != null,code + ": Presets opens");
            var lines = Logical(shell.presetsMenu).OfType<Button>().Select(NameOf).Where(x => x.Length > 0).ToList();
            var wanted = new[]{GameMenu.Tr(code,"panel.recommended"),shell.T("consoleImage"),shell.T("presetLoad") + ": 4K RT",shell.T("presetLoad") + ": 1440p FG",
                GameMenu.Tr(code,"menu.presets.save"),shell.T("presetImport")};
            int at = 0;
            foreach (string x in lines) if (at < wanted.Length && x.StartsWith(wanted[at],StringComparison.Ordinal)) at++;
            need(at == wanted.Length && lines.Any(x => x == shell.T("presetExport") + ": 4K RT") && lines.Any(x => x == shell.T("presetDelete") + ": 1440p FG"),
                code + ": the menu's lines (" + String.Join(" | ",lines) + ")");
            need(Logical(shell.presetsMenu).OfType<TextBlock>().Any(x => x.Text == shell.T("presetsHint")),code + ": what a preset holds");
            need(shell.ClosePresets() && !shell.presetsOpen && shell.presetsMenu == null,code + ": Escape closes it");
        }
        Console.WriteLine("settingsLayout: nine categories in F10's order, one card each, Advanced closed with its count, the pill and Restore, the search through Advanced, the Presets menu, the texts in 7 languages");
    }
    internal static void PadMenuOpenWindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("padMenuOpen: " + what); };
        string nl = ((char)10).ToString();
        string file = "[pad]" + nl + "A = \"B\"" + nl + "B = \"A\"" + nl + String.Join(nl,GameMenu.MenuOpenComment) + nl + "menu_open = \"view_menu\"" + nl;
        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            need(shell.locale.Code == code,code + ": the window in its language (" + shell.locale.Code + ")");
            shell.hardware = Hardware.Sample();
            shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings";
            shell.demoGraphics = GraphicsSettings.Defaults();
            shell.demoMouse = file;
            shell.gamePage = 5; shell.advancedOpen.Clear();
            string name = GameMenu.Tr(code,"menu.pad.open");
            Func<List<RadioButton>> build = () => {
                shell.RenderPage(false);
                need(shell.lastPageFailure == null,code + ": the controls page built (" + (shell.lastPageFailure == null ? "" : shell.lastPageFailure.Message) + ")");
                var track = Logical(shell.sectionHost).OfType<Border>().FirstOrDefault(b => NameOf(b) == name);
                need(track != null,code + ": the row");
                return Logical(track).OfType<RadioButton>().ToList();
            };
            var options = build();
            var wanted = new[]{"menu.pad.open.auto","menu.pad.open.guide","menu.pad.open.view_menu","off"}.Select(k => GameMenu.Tr(code,k)).ToList();
            need(wanted.All(w => w.Length > 0 && !w.StartsWith("menu.",StringComparison.Ordinal)) && options.Select(o => o.Content as string).SequenceEqual(wanted),
                code + ": the four choices in F10's order (" + String.Join(" | ",options.Select(o => o.Content as string)) + ")");
            need(options.Count(o => o.IsChecked == true) == 1 && options[2].IsChecked == true,code + ": the file's way picked");
            var rows = Logical(shell.sectionHost).OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag).Select(NameOf).ToList();
            int at = rows.IndexOf(name);
            need(at > 0 && at + 1 < rows.Count && rows[at - 1] == GameMenu.Tr(code,"menu.mouse.invert") && rows[at + 1] == GameMenu.Tr(code,"menu.prompts"),
                code + ": after the mouse, before the buttons' prompts (" + String.Join(" | ",rows.Take(8)) + ")");
            need(Logical(shell.sectionHost).OfType<TextBlock>().Any(t => t.Text == GameMenu.Tr(code,"menu.pad.open.help")),code + ": its help");
            options[1].IsChecked = true;
            need(GameMenu.ReadPadMenuOpen(shell.demoMouse) == 1 && GameMenu.ReadPad(shell.demoMouse).SequenceEqual(GameMenu.ReadPad(file))
                && shell.demoMouse.Contains("B = \"A\"" + nl + String.Join(nl,GameMenu.MenuOpenComment) + nl + "menu_open = \"guide\""),code + ": the choice written, the buttons kept");
            shell.demoMouse = GameMenu.WithPadMenuOpen(file,3);
            options = build();
            need(options.Count == 4 && options[3].IsChecked == true && options.Count(o => o.IsChecked == true) == 1,code + ": F10's choice shown");
            need(SearchMatches("shortcut",shell.SearchTexts(name,null,null)),code + ": found by its keywords");
            if (code == "fr") need(SearchMatches("raccourci",shell.SearchTexts(name,null,null)),"fr: found by its French keywords");
            if (code == "ru") need(SearchMatches("сочетание",shell.SearchTexts(name,null,null)) && SearchMatches("геймпад",shell.SearchTexts(name,null,null)),
                "ru: found by its Russian keywords");
        }
        Console.WriteLine("padMenuOpen: the row on the controls page in " + Locale.Codes.Length + " languages, before the buttons' prompts, its four choices, the file's way, a choice written with the buttons kept, F10's shown, its keywords");
    }
    internal static void SettingsSearchChecks(string root,string home) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("settingsSearch: " + what); };
        need(SearchMatches("prechargement",new[]{ "Préchargement des shaders" }) && SearchMatches("PRÉCH",new[]{ "Préchargement des shaders" }),"no case, no accents");
        need(!SearchMatches("chargement",new[]{ "Préchargement des shaders" }) && SearchMatches("shad",new[]{ "Préchargement des shaders" }),"from a word's start");
        need(SearchMatches("shader preload",new[]{ "Shader preload" }) && !SearchMatches("shader zzz",new[]{ "Shader preload" }),"every word");
        need(SearchMatches("",new[]{ "x" }) && !SearchMatches("x",new string[0]),"empty query, no text");
        need(OpensSearch(true,System.Windows.Input.Key.F,null,false) && OpensSearch(false,System.Windows.Input.Key.None,"/",false),"Ctrl+F and / open it");
        need(!OpensSearch(false,System.Windows.Input.Key.A,"a",false) && !OpensSearch(false,System.Windows.Input.Key.None,"/",true) && !OpensSearch(true,System.Windows.Input.Key.K,null,false),
            "never a letter, nor / in a text field, nor another shortcut");
        var p = new Preferences { onboarded = true, language = "fr" };
        var shell = new Shell(home,p,false);
        need(shell.SearchHintFor(false,true) == shell.T("search.escHint") && shell.SearchHintFor(true,true) == "Ⓑ" && shell.SearchHintFor(true,false) == "",
            "Esc on the keyboard, B on a pad, never both, nothing before typing");
        shell.page = "settings";
        shell.SettingsPage();
        need(shell.settingsSearch != null && shell.settingsTabs != null && shell.settingsTabs.Visibility == System.Windows.Visibility.Visible,"the field and the tabs");
        shell.settingsSearch.Text = "preload";
        string preload = shell.T("preload");
        need(shell.SearchFound().Contains(preload) && shell.settingsTabs.Visibility == System.Windows.Visibility.Collapsed,"English words, tabs hidden");
        need(shell.searchCount.Text == shell.SearchFound().Count.ToString(System.Globalization.CultureInfo.InvariantCulture),"the number alone");
        shell.settingsSearch.Text = "précompilation";
        need(shell.SearchFound().Contains(preload),"its keywords");
        shell.settingsSearch.Text = "zzzzqq";
        need(shell.SearchFound().Count == 0 && shell.searchNone.Visibility == System.Windows.Visibility.Visible && shell.searchCount.Text == "","nothing found: said");
        need(shell.SearchEscape() == "cleared" && shell.settingsSearch.Text == "" && shell.settingsTabs.Visibility == System.Windows.Visibility.Visible,"Esc clears");
        need(shell.SearchEscape() == "closed","a second Esc closes");
        var sync = GameMenu.Settings.First(x => x.Key == "sync_interval");
        need(SearchMatches("vsync",shell.SearchTexts(GameMenu.Label(sync,"fr",false),null,"sync_interval"))
            && SearchMatches("synchronisation verticale",shell.SearchTexts(GameMenu.Label(sync,"fr",false),null,"sync_interval")),"a setting's keywords, French and English");
        need(SearchMatches("curseur",shell.SearchTexts(GameMenu.Tr("fr","menu.mouse"),null,null)) && SearchMatches("wasd",shell.SearchTexts(GameMenu.Tr("fr","menu.keys.layout"),null,null)),
            "a row's keywords by its label's key");
        Console.WriteLine("settingsSearch: accents, case, word starts, English, keywords (the menu's too), nothing found, Ctrl+F and / only, Esc clears then closes");
    }
    internal static void PageNetChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("pageNet: " + what); };
        string title = Path.Combine(root,"title"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        File.WriteAllText(Path.Combine(home,"session.log"),"2026-12-08T22:31:02Z Session started | profile=Automatic\n2026-12-08T22:34:5");
        File.WriteAllText(Path.Combine(home,"launcher.log"),"2026-12-08T22:34:58Z Session exit code ");
        File.WriteAllText(Path.Combine(home,"hardware.json"),"{\"gpus\":[{\"name\":\"NVIDIA GeForce RTX 3070\",\"vram\":85899");
        File.WriteAllText(Path.Combine(home,"latest-release.json"),"{\"tag_name\":\"v0.3.1-te");
        File.WriteAllText(Path.Combine(home,"notices-shown.json"),"{\"vram\":");
        string measured = Path.Combine(home,MeasuredSession.Folder,"20261208-222000"); Directory.CreateDirectory(measured);
        File.WriteAllText(Path.Combine(measured,MeasuredSession.Lines),"{\"t\":0.0,\"fps\":61.2}\n{\"t\":1.0,\"fp");
        File.WriteAllText(Path.Combine(measured,MeasuredSession.Frames),"frame,ms\n1,16.6\n2,");
        string run = Path.Combine(Benchmark.Runs(home),"20261208-221000"); Directory.CreateDirectory(run);
        File.WriteAllText(Path.Combine(run,"results.json"),"{\"schema\":1,\"passes\":[{\"fps\":4");
        File.WriteAllText(Path.Combine(run,"scenario.jsonl"),"{\"t\":0");
        File.WriteAllText(Path.Combine(home,"crash-20261208-223000.txt"),"cause: device-removed\ncode: 0x887A");
        var p = new Preferences { onboarded = true, language = "en", console = "series-s",
            streamBudget = 4000, cardBudget = 8192, cardDiagnostics = true, sessionLog = true };
        var shell = new Shell(home,p,false);
        var g = shell.AddGame(Path.Combine(title,"title.exe"));
        g.shaders = "ready"; g.pipelines = 6977; g.prepared = 6977;
        string titleHome = shell.TitleHome(g);
        File.WriteAllText(Path.Combine(titleHome,GraphicsSettings.FileName),"{\"upscaler\":\"dlss\",\"dlss_mode\":\"bal");
        File.WriteAllText(Path.Combine(titleHome,OverlayKey.FileName),"[overlay]\nkey = \"Ins");
        var machine = Hardware.Sample();
        machine.gpus[0].name = "NVIDIA GeForce RTX 3070"; machine.gpus[0].vram = 8L << 30; machine.gpus[0].budget = 7L << 30; machine.gpus[0].cpu_visible = 256L << 20;
        shell.hardware = machine;
        need(machine.Preferred.Rebar == false,"the 8 GB card's Resizable BAR measured off");
        Func<System.Windows.DependencyObject,List<string>> words = top => {
            var found = new List<string>(); var todo = new Stack<object>(); todo.Push(top);
            while (todo.Count > 0) {
                object o = todo.Pop();
                var t = o as System.Windows.Controls.TextBlock; if (t != null) found.Add(t.Text);
                var box = o as System.Windows.Controls.TextBox; if (box != null) found.Add(box.Text);
                var d = o as System.Windows.DependencyObject;
                if (d != null) foreach (object c in System.Windows.LogicalTreeHelper.GetChildren(d)) todo.Push(c);
            }
            return found;
        };
        Action<System.Windows.FrameworkElement> layOut = e => {
            foreach (double width in new[]{ 760.0, 1280.4, 1900.0, 2600.0 }) {
                e.Measure(new System.Windows.Size(width,1000)); e.Arrange(new System.Windows.Rect(0,0,width,1000));
            }
        };
        Func<string> why = () => shell.lastPageFailure == null ? "" : ": " + shell.lastPageFailure.GetType().Name + ": " + shell.lastPageFailure.Message;
        foreach (string page in new[]{ "library", "warmup", "mods", "news", "settings", "details:overview", "details:settings" }) {
            shell.lastPageFailure = null;
            shell.page = page.Split(':')[0]; shell.current = g;
            if (page.StartsWith("details:")) shell.detailsTab = page.Substring(8);
            shell.RenderPage(false);
            layOut(shell.stage);
            need(shell.lastPageFailure == null,"the page " + page + " built and laid out" + why());
        }
        foreach (string which in new[]{ "general", "hardware", "storage", "updates", "diagnostics", "about" }) {
            shell.lastPageFailure = null;
            var panel = new Columns();
            shell.BuildSection(which,panel);
            layOut(panel);
            need(shell.lastPageFailure == null && panel.Children.Count > 0,"the section " + which + " built and laid out" + why());
        }
        shell.page = "settings"; shell.section = "general"; shell.current = null;
        shell.RenderPage(false);
        need(words(shell.stage).Contains(shell.T("appearance")),"General's « Appearance » shown");
        string log = Path.Combine(home,"launcher.log");
        FailProbe = name => name == "section:general";
        try {
            shell.lastPageFailure = null;
            shell.RenderPage(false);
            layOut(shell.stage);
            var said = words(shell.stage);
            need(shell.lastPageFailure != null && said.Contains(shell.T("appearance")) && said.Contains(shell.T("cardFailed")) && said.Contains(shell.T("failedLogged")),
                "the section's cards kept, its error said");
            need(File.ReadAllText(log).Contains("Page failed (settings section general): InvalidOperationException"),"the section's failure in launcher.log");
        } finally { FailProbe = null; }
        FailProbe = name => name == "page:warmup";
        try {
            shell.lastPageFailure = null; shell.page = "warmup";
            shell.RenderPage(false);
            layOut(shell.stage);
            need(shell.lastPageFailure != null && words(shell.stage).Contains(shell.T("pageFailed")) && File.ReadAllText(log).Contains("Page failed (page warmup)"),"the page's error in its place");
        } finally { FailProbe = null; }
        System.Windows.Controls.Button retry = null;
        var walk = new Stack<object>(); walk.Push(shell.stage);
        while (walk.Count > 0 && retry == null) {
            object o = walk.Pop();
            var b = o as System.Windows.Controls.Button;
            if (b != null && System.Windows.Automation.AutomationProperties.GetName(b) == shell.T("pageRetry")) retry = b;
            var d = o as System.Windows.DependencyObject;
            if (d != null) foreach (object c in System.Windows.LogicalTreeHelper.GetChildren(d)) walk.Push(c);
        }
        need(retry != null,"Try again offered");
        shell.lastPageFailure = null;
        retry.RaiseEvent(new System.Windows.RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
        need(shell.lastPageFailure == null && !words(shell.stage).Contains(shell.T("pageFailed")),"Try again builds the page");
        need(shell.ShowPageError(new InvalidOperationException("a layout")) && words(shell.stage).Contains(shell.T("pageFailed"))
            && File.ReadAllText(log).Contains("Page failed (window, page warmup): InvalidOperationException: a layout"),"a failure of the window in the page's place");
        Console.WriteLine("pageNet: every page and section with a player's profile over a cut session; a failing section keeps its cards, a failing page says it in its place and in launcher.log");
    }
    internal static void DlssFgRtx2030RowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("dlssFgRtx2030: " + what); };
        bool unlocked = MfgUnlocker.Forced(Environment.GetEnvironmentVariable(DlssFgRtx2030.Env)) == null;
        foreach (string code in new[]{"fr","en","ru"}) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            string caption = shell.M(DlssFgRtx2030.MenuKey), mfg = shell.T("mfgOption");
            string generatorName = GameMenu.Label(Setting("frame_generator"),code,false);
            Action<string,int,string,string> build = (gpu,vendor,tier,state) => {
                shell.hardware = Hardware.Sample();
                shell.hardware.gpus[0].name = gpu; shell.hardware.gpus[0].vendor = vendor; shell.hardware.gpus[0].vram = 8L << 30;
                shell.demoCapabilities = tier == null ? null : Files.Json.Deserialize<Dictionary<string,object>>(Demo.RouteCapabilities(tier,state,state == "failed" ? "sr_failed" : null));
                var g = GraphicsSettings.Defaults(); g.Upscaler = "dlss"; g.FrameGeneration = "2x"; DlssFgRtx2030.Set(g,true);
                shell.demoGraphics = g;
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                shell.advancedOpen.Clear(); shell.advancedOpen.Add(1); shell.unavailableOpen.Clear();
                shell.lastPageFailure = null;
                shell.RenderPage(false);
                need(shell.lastPageFailure == null,code + " " + gpu + " " + (tier ?? "") + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
            };
            Func<bool> shown = () => shell.dlssFgRow != null && Logical(shell.stage).Contains(shell.dlssFgRow);
            Func<string,bool> switchNamed = name => Logical(shell.stage).OfType<CheckBox>().Any(c => NameOf(c) == name);
            Func<List<RadioButton>> choices = () => Logical(shell.stage).OfType<RadioButton>().ToList();
            Func<bool> noDlssLine = () => Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text.StartsWith(shell.T("fgNoDlssStreamline"),StringComparison.Ordinal));
            foreach (var gpu in new[]{"NVIDIA GeForce RTX 3070","NVIDIA GeForce RTX 2070 SUPER","NVIDIA RTX A4000"}) {
                build(gpu,0x10de,null,null);
                need(shown() && !switchNamed(mfg),code + ": the row on an " + gpu + ", the RTX 40's not");
            }
            foreach (var other in new Dictionary<string,int> { {"NVIDIA GeForce RTX 4070",0x10de}, {"NVIDIA GeForce RTX 5080",0x10de}, {"AMD Radeon RX 7900 XTX",0x1002},
                    {"Intel Arc A770",0x8086}, {"NVIDIA GeForce GTX 1660",0x10de} }) {
                build(other.Key,other.Value,null,null);
                need(!shown() && !switchNamed(caption),code + ": no row on an " + other.Key);
            }
            build("NVIDIA GeForce RTX 4070",0x10de,null,null);
            need(switchNamed(mfg),code + ": the RTX 40's own row on an RTX 4070");
            build("NVIDIA GeForce RTX 4070",0x10de,"rtx30","off");
            need(shown() == !AdapterSettings.Enabled,code + ": RTX 4070 with an older RTX 30 report");
            foreach (var tier in new[]{"rtx40","rtx50","amd"}) {
                build("NVIDIA GeForce RTX 3070",0x10de,tier,"off");
                need(shown() == AdapterSettings.Enabled,code + ": RTX 3070 with an older " + tier + " report");
            }

            build("NVIDIA GeForce RTX 3070",0x10de,"rtx30","on");
            need(shown() && !switchNamed(mfg),code + ": the row after a game that took it, the RTX 40's not");
            var row = shell.dlssFgRow;
            var holder = row.Parent as Panel;
            var fold = holder == null ? null : holder.Parent as Border;
            need(holder != null && !(fold != null && fold.Margin.Left < 0),code + ": in the card, not in Advanced");
            var rows = holder.Children.OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag).ToList();
            int at = rows.IndexOf(row);
            need(at > 0 && NameOf(rows[at - 1]).StartsWith(generatorName,StringComparison.Ordinal),code + ": under the frame generator (" + (at > 0 ? NameOf(rows[at - 1]) : "first") + ")");
            var texts = Logical(row).OfType<TextBlock>().ToList();
            need(texts.Any(t => t.Text == caption) && texts.Any(t => t.Text == shell.M(DlssFgRtx2030.MenuKey + ".help")),code + ": F10's name and line");
            need(!texts.Any(t => t.Text == shell.T("fgExperimental").ToUpper(shell.locale.Culture)),code + ": no experimental badge beside F10's line");
            need(texts.Any(t => (t.ToolTip as string) == shell.T("whenNext")),code + ": the next launch's clock");
            string failedLine = shell.T("dlssFg2030Failed",shell.T("dlssFg2030WhySr"));
            need(!texts.Any(t => t.Text == failedLine),code + ": no failure said");
            var toggle = Logical(row).OfType<CheckBox>().FirstOrDefault(c => NameOf(c) == caption);
            need(toggle != null && toggle.IsChecked == true && toggle.IsEnabled == unlocked,code + ": its switch, on");
            string x2 = "×2 (" + shell.T("fgExperimental") + ")";
            need(choices().Any(r => (r.Content as string) == x2 && r.IsChecked == true),code + ": ×2 said experimental, chosen");
            need(choices().Any(r => (r.Content as string ?? "").EndsWith(" · DLSS",StringComparison.Ordinal)),code + ": Automatique takes DLSS");
            need(choices().Any(r => (r.Content as string) == "FSR" && !r.IsEnabled && (r.ToolTip as string) == shell.T("fgFsrRoute")),code + ": FSR refused for its reason");
            need(!noDlssLine(),code + ": no line of DLSS frame generation missing");
            if (unlocked) {
                toggle.IsChecked = false;
                toggle.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                need(!DlssFgRtx2030.On(shell.demoGraphics) && shell.demoGraphics.Field(DlssFgRtx2030.Field) is bool,code + ": off written as false");
                need(!choices().Any(r => (r.Content as string) == x2) && choices().Any(r => (r.Content as string) == "×2" && r.IsChecked == true),code + ": off, ×2 as on these cards");
                need(noDlssLine(),code + ": off, these cards' line again");
                need(shell.dlssFgRow != null && Logical(shell.dlssFgRow).OfType<CheckBox>().Any(c => NameOf(c) == caption && c.IsChecked == false),code + ": the switch off");
            }

            build("NVIDIA GeForce RTX 3070",0x10de,"rtx30","failed");
            need(shown() && Logical(shell.dlssFgRow).OfType<TextBlock>().Any(t => t.Text == failedLine),code + ": the line after a game that let it go");
            need(Logical(shell.dlssFgRow).OfType<CheckBox>().Any(c => NameOf(c) == caption && c.IsChecked == true) && DlssFgRtx2030.On(shell.demoGraphics),code + ": the switch still on");
            need(noDlssLine() && !switchNamed(mfg),code + ": DLSS frame generation not there, the RTX 40's row not either");
            need(choices().Any(r => (r.Content as string) == "×2" && r.IsChecked == true) && !choices().Any(r => (r.Content as string) == x2),code + ": ×2 without the badge");
            need(choices().Any(r => (r.Content as string ?? "").EndsWith(" · FSR",StringComparison.Ordinal)) && !choices().Any(r => (r.ToolTip as string) == shell.T("fgFsrRoute")),
                code + ": Automatique takes FSR, offered");

            build("NVIDIA GeForce RTX 3070",0x10de,null,null);
            foreach (string query in new[]{"streamline","rtx 30","unofficial dlss",code == "fr" ? "officielle" : code == "ru" ? "неофициально" : "frame generation"}) {
                shell.settingsSearch.Text = query;
                var found = shell.SearchFound();
                need(found.Contains(caption),code + ": found by \"" + query + "\" (" + String.Join(" | ",found) + ")");
                var hit = shell.gameRows.First(r => r.Caption == caption);
                need(!hit.Advanced && hit.Category == 1,code + ": found in Upscaling's card");
                shell.settingsSearch.Text = "";
            }
            build("NVIDIA GeForce RTX 4070",0x10de,null,null);
            shell.settingsSearch.Text = "streamline";
            need(!shell.SearchFound().Contains(caption),code + ": not found on an RTX 40");
            shell.settingsSearch.Text = "";
        }

        var prefs = new Preferences { onboarded = true, language = "en" };
        var window = new Shell(home,prefs,true);
        var entry = prefs.library[0];
        string title = Path.Combine(root,"fg2030-title");
        var file = GraphicsSettings.Ensure(title,"en"); DlssFgRtx2030.Set(file,true); file.Save(title,"launcher");
        var journal = new JournalSession();
        journal.Push("mfg unlocker   loading MFG Unlocker 1.7.3 (unofficial) on this rtx30: mfg-unlocker\\MFGUnlocker.dll, its menu on F24, no log file of its own");
        need(journal.MfgAsked && journal.SceneAt == null,"the engine's line read");
        foreach (var gpu in new[]{"NVIDIA GeForce RTX 3070","NVIDIA GeForce RTX 2060"}) {
            window.hardware = Hardware.Sample(); window.hardware.gpus[0].name = gpu;
            var stop = new Crash { Game = entry, Code = 1, EngineCode = 3, Duration = TimeSpan.FromSeconds(20) };
            window.MfgFallBack(stop,title,true,false,journal,DateTime.UtcNow.AddSeconds(-20));
            var after = GraphicsSettings.Load(title);
            need(stop.MfgFallback == null && entry.mfgFallback == null && MfgUnlocker.ByDefault(after) && DlssFgRtx2030.On(after),"nothing turned off after a stop on an " + gpu);
        }
        window.hardware = Hardware.Sample(); window.hardware.gpus[0].name = "NVIDIA GeForce RTX 4070";
        var stopped = new Crash { Game = entry, Code = 1, EngineCode = 3, Duration = TimeSpan.FromSeconds(20) };
        window.MfgFallBack(stopped,title,true,false,journal,DateTime.UtcNow.AddSeconds(-20));
        need(stopped.MfgFallback == "before_world" && !MfgUnlocker.On(GraphicsSettings.Load(title)) && DlssFgRtx2030.On(GraphicsSettings.Load(title)),
            "the RTX 40's fallback still there, this option untouched");
        entry.mfgFallback = null;
    }
    internal static void OutdatedChecks(string root,string home) {
        UiContext();
        string title = Path.Combine(root,"title"); Directory.CreateDirectory(title);
        File.WriteAllText(Path.Combine(title,"MicrosoftGame.config"),
            "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
        File.WriteAllText(Path.Combine(title,"title.exe"),"a stand-in, not a title");
        Func<bool,string,string> say = (ok,what) => { if (!ok) throw new InvalidOperationException("outdatedNotice: " + what); return what; };
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,false);
        var g = shell.AddGame(Path.Combine(title,"title.exe"));
        string key = Product.Build().cache_digest;
        say(key == "cache-key-2","the stand-in package's key: " + (key ?? "none"));
        g.shaders = "ready"; g.shaderBuild = "engine-a"; g.shaderCache = key;
        say(shell.Outdated(null).Count == 0 && g.shaders == "ready","same key, another engine build: no notice");
        g.shaderCache = null;
        say(shell.Outdated(null).Count == 0 && g.shaders == "ready" && g.shaderCache == key,"prepared before the key: takes it, no notice");
        g.shaderCache = "cache-key-1";
        var games = shell.Outdated(null);
        say(games.Count == 1 && games[0] == g && g.shaders == "needed","another key: the game to prepare again");
        var asked = new List<GameEntry>();
        WarmProbe = x => asked.Add(x);
        try {
            shell.ReportOutdated(games,false);
            say(shell.outdatedPrepare != null,"the notice has its button");
            shell.outdatedPrepare.RaiseEvent(new System.Windows.RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            say(asked.Count == 1 && asked[0] == g,"the button starts that game's preparation (" + asked.Count + ")");
            say(shell.page == "warmup","the button opens the Warm-up page (" + shell.page + ")");
        } finally { WarmProbe = null; }
        Console.WriteLine("outdatedNotice: same key no notice, adopted key no notice, new key notice and preparation");
    }
    internal static void AliasShareWarnChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("aliasShareWarn: " + what); };
        Func<long,Gpu> card = bytes => new Gpu { name = "NVIDIA GeForce RTX 5080", vendor = 0x10de, vram = bytes };
        need(AliasShareWarned(card(16L << 30),"on") && AliasShareWarned(card(15995L << 20),"on") && AliasShareWarned(card(10L << 30),"on"),"on, 10 GB or more: the line");
        need(!AliasShareWarned(card(16L << 30),"auto") && !AliasShareWarned(card(16L << 30),"off") && !AliasShareWarned(card(16L << 30),null),"Auto or off on 16 GB: no line");
        need(!AliasShareWarned(card(8L << 30),"on") && !AliasShareWarned(card(6L << 30),"on") && !AliasShareWarned(card(0),"on") && !AliasShareWarned(null,"on"),
            "on under 10 GB or on a card unknown: no line");
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            string help;
            need(menu.TryGetValue("panel.help.alias_share",out help) && help.Contains("10") && (code == "en" || help != GameMenu.Texts("en")["panel.help.alias_share"]),
                code + ": the row's help, with 10");
            need(code != "fr" || help.Contains(" ;") && help.Contains(" :") && !help.Contains(" ;") && !help.Contains(" :"),code + ": the help's spaces before ; and :");
            var l = new Locale(code,code);
            string warn;
            need(l.Strings.TryGetValue("aliasShareWarn",out warn) && warn.Contains("10") && warn.Contains("{0}") && warn.Contains("{1}")
                && (code == "en" || warn != new Locale("en","en").Strings["aliasShareWarn"]),code + ": the line's text");
        }
        int pages = 0;
        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            need(shell.locale.Code == code,code + ": the page runs in " + shell.locale.Code);
            string caption = shell.M("panel.alias_share");
            string line = shell.T("aliasShareWarn",shell.M("panel.alias_shares.1"),shell.M("panel.alias_shares.0"));
            need(line.Contains(shell.M("panel.alias_shares.1")) && line.Contains(shell.M("panel.alias_shares.0")) && !line.Contains("{"),code + ": the line names On and Auto");
            Action<long,string> build = (bytes,chosen) => {
                shell.hardware = Hardware.Sample(); shell.hardware.gpus[0].vram = bytes;
                var g = GraphicsSettings.Defaults(); g.SetField("alias_share",chosen);
                shell.demoGraphics = g;
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 0;
                shell.advancedOpen.Clear(); shell.advancedOpen.Add(0); shell.unavailableOpen.Clear();
                shell.lastPageFailure = null;
                shell.RenderPage(false);
                pages++;
            };
            Func<string,OptRow> row = where => {
                need(shell.lastPageFailure == null,code + " " + where + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                var found = Logical(shell.stage).OfType<OptRow>().FirstOrDefault(r => NameOf(r) == caption);
                need(found != null,code + " " + where + ": the row " + caption);
                return found;
            };
            Action<string,bool> lineSaid = (where,wanted) => {
                var r = row(where);
                int shown = Logical(shell.stage).OfType<TextBlock>().Count(t => t.Text == line);
                bool under = Logical(r).OfType<TextBlock>().Any(t => t.Text == line);
                need(wanted ? shown == 1 && under : shown == 0,code + " " + where + ": " + (wanted ? "the line under the row" : "no line") + " (" + shown + " shown)");
            };
            Action<int> pick = i => {
                var options = Logical(row("pick " + i)).OfType<RadioButton>().ToList();
                need(options.Count == 3 && options[i].Content as string == shell.M("panel.alias_shares." + i),code + ": the row's three choices");
                options[i].IsChecked = true;
                pages++;
            };
            build(16L << 30,"on");
            need(Logical(row("16 GB on")).OfType<RadioButton>().ElementAt(1).IsChecked == true,code + ": On chosen");
            lineSaid("16 GB on",true);
            pick(0);
            need(shell.demoGraphics.Field("alias_share") == null,code + ": Auto written");
            lineSaid("16 GB, Auto taken",false);
            pick(2);
            need(Convert.ToString(shell.demoGraphics.Field("alias_share"),CultureInfo.InvariantCulture) == "off",code + ": Off written");
            lineSaid("16 GB, Off taken",false);
            pick(1);
            need(Convert.ToString(shell.demoGraphics.Field("alias_share"),CultureInfo.InvariantCulture) == "on",code + ": On written");
            lineSaid("16 GB, On taken again",true);
            build(16L << 30,null);
            lineSaid("16 GB Auto",false);
            build(16L << 30,"off");
            lineSaid("16 GB off",false);
            build(8L << 30,"on");
            lineSaid("8 GB on",false);
            pick(0); pick(1);
            lineSaid("8 GB, On taken again",false);
            build(10L << 30,"on");
            lineSaid("10 GB on",true);
        }
        Console.WriteLine("aliasShareWarn: the line under \"Shared surface memory\" for On on a card of 10 GB or more only, gone with Auto or Off taken on the row and back with On;"
            + " none on 8 GB; the help (with 10) and the line in " + Locale.Codes.Length + " languages, each page in its own; " + pages + " pages drawn");
    }
    internal static void UpscalerPageChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("upscalerPage: " + what); };

        string game = Path.Combine(root,"upscaler-page"); Directory.CreateDirectory(game);
        string path = GraphicsSettings.PathIn(game);
        Action<Dictionary<string,object>> write = d => File.WriteAllText(path,Files.Json.Serialize(d));
        Func<Dictionary<string,object>> read = () => Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
        Func<object,Dictionary<string,object>> custom = scale => new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",1},
            {"upscaler","dlss"}, {"dlss_mode","custom"}, {"render_scale",scale} };
        need(GraphicsSettings.RenderScaleLeast == 33,"the custom part from 33 %");
        foreach (int taken in new[]{ 33, 40, 100 }) {
            write(custom(taken));
            need(GraphicsSettings.Load(game).RenderScale == taken,"render_scale " + taken + " taken");
        }
        foreach (object left in new object[]{ 32, 101, 40.5 }) {
            write(custom(left));
            need(GraphicsSettings.Load(game).RenderScale == null,"render_scale " + Convert.ToString(left,CultureInfo.InvariantCulture) + " set aside");
        }
        Func<string,object,bool> shared = (key,value) => Presets.Refused(new Dictionary<string,object> { {key,value} }) == null;
        need(shared("render_scale",33) && shared("render_scale",40) && !shared("render_scale",32),"a shared preset's render_scale: 33 and 40 taken, 32 refused");
        need(GraphicsSettings.SharpenUpscalers.Select(u => GraphicsSettings.SharpenKey(u)).SequenceEqual(new[]{"sharpen_dlss","sharpen_fsr","sharpen_xess"})
            && GraphicsSettings.SharpenKey("off") == null && GraphicsSettings.SharpenKey("auto") == null,"a key kept for DLSS, FSR and XeSS, none for off or auto");
        foreach (string up in GraphicsSettings.SharpenUpscalers) {
            string key = GraphicsSettings.SharpenKey(up);
            need(shared(key,0) && shared(key,0.4) && shared(key,1) && !shared(key,1.5) && !shared(key,-0.1) && !shared(key,"0.4"),key + ": sharpen's bounds");
        }
        var forty = new Dictionary<string,object> { {"upscaler","fsr"}, {"dlss_mode","custom"}, {"render_scale",40}, {"sharpen",0.5},
            {"sharpen_dlss",0.2}, {"sharpen_fsr",0.5}, {"sharpen_xess",0.8} };
        var back = Presets.Import(Presets.Export(new Presets.Preset { Name = "Forty", Settings = forty }));
        need(Convert.ToInt32(back.Settings["render_scale"]) == 40 && new[]{"sharpen_dlss","sharpen_fsr","sharpen_xess"}.All(back.Settings.ContainsKey),
            "a preset at 40 % with the kept strengths, shared and read back");

        need(GraphicsSettings.Sharpens.Length == 11 && GraphicsSettings.Sharpens[0] == 0 && GraphicsSettings.Sharpens[10] == 1,"eleven steps, 0 to 1 in the file");
        for (int i = 0; i < GraphicsSettings.Sharpens.Length; i++)
            need(GraphicsSettings.SharpenWords(GraphicsSettings.Sharpens[i]) == i.ToString(CultureInfo.InvariantCulture),"the step of " + GraphicsSettings.Sharpens[i] + " read " + i);
        need(!GraphicsSettings.SharpenShown("off") && GraphicsSettings.SharpenShown("dlss") && GraphicsSettings.SharpenShown("fsr") && GraphicsSettings.SharpenShown("auto"),
            "the sharpening hidden with the title's own upscaler only");
        File.Delete(path);
        var g = GraphicsSettings.Defaults();
        need(g.Upscaler == "dlss","DLSS by default");
        g.Sharpen = GraphicsSettings.Sharpens[3]; g.Save(game,"self-test");
        var json = read();
        need(Convert.ToDouble(json["sharpen"]) == 0.3 && Convert.ToDouble(json["sharpen_dlss"]) == 0.3 && !json.ContainsKey("sharpen_fsr"),"3 written 0.3, in force and kept for DLSS");
        g = GraphicsSettings.Load(game); g.ChooseUpscaler("fsr");
        need(g.Upscaler == "fsr" && Math.Abs(g.Sharpen - 0.3) < 1e-9,"FSR, none kept for it: the strength stays");
        g.Sharpen = GraphicsSettings.Sharpens[7]; g.Save(game,"self-test");
        json = read();
        need(Convert.ToDouble(json["sharpen"]) == 0.7 && Convert.ToDouble(json["sharpen_fsr"]) == 0.7 && Convert.ToDouble(json["sharpen_dlss"]) == 0.3,"FSR's 0.7, DLSS's 0.3 kept");
        g = GraphicsSettings.Load(game); g.ChooseUpscaler("dlss"); g.Save(game,"self-test");
        json = read();
        need((string)json["upscaler"] == "dlss" && Convert.ToDouble(json["sharpen"]) == 0.3,"back to DLSS: its 0.3 again");
        g = GraphicsSettings.Load(game); g.ChooseUpscaler("fsr");
        need(Math.Abs(g.Sharpen - 0.7) < 1e-9,"back to FSR: its 0.7 again");
        g.ChooseUpscaler("off");
        need(g.Upscaler == "off" && Math.Abs(g.Sharpen - 0.7) < 1e-9,"off: none kept for it, the strength stays");
        json = read(); json["sharpen_fsr"] = null; json["sharpen_xess"] = 0.5; json["sharpen_dlss"] = "x"; write(json);
        g = GraphicsSettings.Load(game); g.ChooseUpscaler("fsr"); g.Save(game,"self-test");
        json = read();
        need(g.Sharpen == 0 && json.ContainsKey("sharpen") && json["sharpen"] == null && json.ContainsKey("sharpen_fsr") && json["sharpen_fsr"] == null,"FSR's none kept: the default");
        need(Convert.ToDouble(json["sharpen_xess"]) == 0.5 && (string)json["sharpen_dlss"] == "x","XeSS's and the word kept as written");
        g.ChooseUpscaler("dlss");
        need(g.Upscaler == "dlss" && g.Sharpen == 0,"a word kept for DLSS: left alone");
        json = read(); json["sharpen_fsr"] = 0.35; json["sharpen"] = 0.6; write(json);
        g = GraphicsSettings.Load(game); g.ChooseUpscaler("fsr"); g.Save(game,"self-test");
        json = read();
        need(g.Sharpen == 0 && json["sharpen"] == null && json["sharpen_fsr"] == null,"a strength kept off F10's steps: the default, as F10 gives it");

        need(GraphicsSettings.PartWords(75,new[]{1920,1080},new[]{2560,1440}) == "75% · 1920×1080 → 2560×1440","the custom part's words, F10's");
        var at75 = GraphicsSettings.RenderSize(2560,1440,75);
        need(at75[0] == 1920 && at75[1] == 1080,"75 % of 2560 x 1440: 1920 x 1080");
        need(GraphicsSettings.FullSizeKey("dlss") == "choice.dlaa" && GraphicsSettings.FullSizeKey("auto") == "choice.dlaa" && GraphicsSettings.FullSizeKey("fsr") == "choice.native_aa"
            && GraphicsSettings.FullSizeKey("xess") == "choice.native_aa" && GraphicsSettings.FullSizeKey("off") == "choice.native_aa","DLAA under DLSS and the default, native AA otherwise");
        var natives = new Dictionary<string,string> { {"zh-CN","原生抗锯齿"}, {"pl","Natywne AA"}, {"en","Native AA"}, {"fr","AA natif"}, {"de","Natives AA"}, {"es","AA nativo"}, {"it","AA nativo"}, {"pt-BR","AA nativo"},
            {"ru","Нативное AA"} };
        need(Locale.Codes.All(natives.ContainsKey),"native AA in every language");
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            string said;
            need(menu.TryGetValue("choice.native_aa",out said) && said == natives[code],code + ": choice.native_aa, the engine's text (" + said + ")");
            need(menu.ContainsKey("choice.dlaa") && menu["choice.dlaa"].Length > 0 && menu["choice.dlaa"] != said,code + ": DLAA's own name beside it");
        }

        int pages = 0;
        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            need(shell.locale.Code == code,code + ": the page runs in " + shell.locale.Code);
            Func<string,string> label = key => GameMenu.Label(Setting(key),code,false);
            string upscaler = label("upscaler"), mode = label("upscaler_mode"), part = label("render_scale"), sharpen = label("upscaler_sharpening"),
                own = label("scaling_mode"), model = shell.M("panel.dlss_preset"), generation = label("frame_generation"), generator = label("frame_generator"),
                reflex = label("reflex"), kicker = "#" + shell.M("panel.frame_generation").ToUpper(shell.locale.Culture);
            string dlaaName = GameMenu.Choice("dlaa",code), nativeName = GameMenu.Tr(code,"choice.native_aa");
            Action<string,GraphicsSettings> build = (what,settings) => {
                shell.hardware = Hardware.Sample(); shell.demoCapabilities = null;
                shell.demoGraphics = settings;
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                shell.advancedOpen.Clear(); shell.unavailableOpen.Clear();
                shell.lastPageFailure = null;
                shell.RenderPage(false);
                pages++;
                need(shell.lastPageFailure == null,code + " " + what + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
            };
            Func<string,List<string>> order = what => {
                var rows = Logical(shell.stage).OfType<StackPanel>().FirstOrDefault(sp => sp.Children.OfType<FrameworkElement>().Any(e => (e.Tag as string) == RowTag && NameOf(e) == upscaler));
                need(rows != null,code + " " + what + ": the upscaler's row in the card");
                return rows.Children.OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag || (e.Tag as string) == KickerTag)
                    .Select(e => (e.Tag as string) == KickerTag ? "#" + ((TextBlock)e).Text : NameOf(e)).ToList();
            };
            Func<string,OptRow> row = name => Logical(shell.stage).OfType<OptRow>().FirstOrDefault(r => NameOf(r) == name);
            Func<string,List<RadioButton>> choices = name => { var r = row(name); return r == null ? new List<RadioButton>() : Logical(r).OfType<RadioButton>().ToList(); };
            Func<int> sharpenShown = () => {
                var r = row(sharpen);
                if (r == null) return -1;
                var slider = Logical(r).OfType<Slider>().Single();
                need(slider.Minimum == 0 && slider.Maximum == 10,code + ": the sharpening from 0 to 10");
                int step = (int)Math.Round(slider.Value);
                need(Logical(r).OfType<TextBlock>().Any(t => t.Text == step.ToString(CultureInfo.InvariantCulture)),code + ": the sharpening's value, " + step);
                return step;
            };
            Action<string,List<string>,string[]> inOrder = (what,list,names) => {
                var at = names.Select(n => list.IndexOf(n)).ToList();
                bool ok = at.All(i => i >= 0) && Enumerable.Range(1,at.Count - 1).All(i => at[i] > at[i - 1]);
                need(ok,code + " " + what + ": " + String.Join(" < ",names) + " (" + String.Join(" | ",list) + ")");
            };

            string rr = shell.M("menu.dlss_rr");
            bool reconstruction = Environment.GetEnvironmentVariable("KELVAROQ_DLSS_RR_UI") != "0";
            Action<string,List<string>> checkModel = (what,rows) => {
                int at = rows.IndexOf(model);
                need(at >= 0 && rows.Count(name => name == model) == 1 && rows.Count(name => name == rr) == (reconstruction ? 1 : 0)
                    && (!reconstruction || rows.IndexOf(rr) == at + 1) && rows.IndexOf(kicker) == at + (reconstruction ? 2 : 1),
                    code + " " + what + ": reconstruction position (" + String.Join(" | ",rows) + ")");
            };
            var dlss = GraphicsSettings.Defaults(); dlss.Upscaler = "dlss"; dlss.DlssMode = "quality"; dlss.FrameGeneration = "2x";
            dlss.Sharpen = GraphicsSettings.Sharpens[3];
            build("DLSS",dlss);
            var o = order("DLSS");
            inOrder("DLSS",o,new[]{upscaler,mode,sharpen,model,kicker,generation,generator,reflex});
            checkModel("DLSS",o);
            need(o.IndexOf(upscaler) == 0 && o.IndexOf(generation) == o.IndexOf(kicker) + 1 && o.IndexOf(reflex) == o.Count - 4 && o.Skip(o.Count - 3).SequenceEqual(FrameWarpKeys.Select(k => shell.M(FrameWarpLabels[k]))),
                code + " DLSS: nothing between the blocks, Reflex then Frame Warp last (" + String.Join(" | ",o) + ")");
            need(o.IndexOf(part) < 0 && o.IndexOf(own) < 0,code + " DLSS: neither the custom part nor the title's scale");
            need(choices(mode).Any(c => c.Content as string == dlaaName) && !choices(mode).Any(c => c.Content as string == nativeName),code + " DLSS: the full size named " + dlaaName);
            need(sharpenShown() == 3,code + " DLSS: 0.3 shown 3");

            var ups = choices(upscaler);
            need(ups.Count == 4 && (string)ups[3].Content == "XeSS",code + ": the upscaler's four choices, XeSS last");
            ups[2].IsChecked = true; pages++;
            need(shell.demoGraphics.Upscaler == "fsr" && Math.Abs(shell.demoGraphics.Sharpen - 0.3) < 1e-9,code + ": FSR picked, the strength kept");
            o = order("FSR");
            inOrder("FSR",o,new[]{upscaler,mode,sharpen,kicker,generation,generator,reflex});
            need(!o.Contains(model) && !o.Contains(rr),code + " FSR: no DLSS model or reconstruction");
            need(choices(mode).Any(c => c.Content as string == nativeName) && !choices(mode).Any(c => c.Content as string == dlaaName),code + " FSR: the full size named " + nativeName);
            shell.demoGraphics.Sharpen = GraphicsSettings.Sharpens[7];
            build("FSR at 7",shell.demoGraphics);
            need(sharpenShown() == 7,code + " FSR: 0.7 shown 7");
            choices(upscaler)[1].IsChecked = true; pages++;
            need(shell.demoGraphics.Upscaler == "dlss" && Math.Abs(shell.demoGraphics.Sharpen - 0.3) < 1e-9 && sharpenShown() == 3,code + ": DLSS picked again, its 3 again");
            checkModel("DLSS again",order("DLSS again"));
            choices(upscaler)[2].IsChecked = true; pages++;
            need(shell.demoGraphics.Upscaler == "fsr" && Math.Abs(shell.demoGraphics.Sharpen - 0.7) < 1e-9 && sharpenShown() == 7,code + ": FSR picked again, its 7 again");

            choices(upscaler)[0].IsChecked = true; pages++;
            need(shell.demoGraphics.Upscaler == "off" && sharpenShown() == -1,code + " off: the sharpening hidden");
            o = order("off");
            inOrder("off",o,new[]{upscaler,mode,own,kicker,generation,generator,reflex});
            need(!o.Contains(sharpen) && !o.Contains(model) && !o.Contains(rr),code + " off: no sharpening or DLSS controls (" + String.Join(" | ",o) + ")");

            var mine = GraphicsSettings.Defaults(); mine.Upscaler = "dlss"; mine.DlssMode = "custom"; mine.RenderScale = 75; mine.Resolution = "2560x1440";
            build("custom",mine);
            o = order("custom");
            inOrder("custom",o,new[]{upscaler,mode,part,sharpen,model,kicker,generation,reflex});
            checkModel("custom",o);
            need(o.IndexOf(part) == o.IndexOf(mode) + 1,code + " custom: the part right under the mode");
            var partRow = row(part);
            string words = "75% · 1920×1080 → 2560×1440";
            need(partRow != null && Logical(partRow).OfType<TextBlock>().Any(t => t.Text == words),code + " custom: \"" + words + "\"");
            var partSlider = Logical(partRow).OfType<Slider>().Single();
            need(partSlider.Minimum == 33 && partSlider.Maximum == 100 && partSlider.Value == 75,code + " custom: the slider from 33 to 100, at 75");
            need(choices(mode).Any(c => c.Content as string == GameMenu.Choice("custom",code) && c.IsChecked == true),code + " custom: Custom chosen");
        }
        Console.WriteLine("upscalerPage: render_scale from 33 (32 set aside, 40 taken, in graphics.json and shared presets), sharpen_dlss/fsr/xess within sharpen's bounds;"
            + " the sharpening 0 to 10 on the row, 0 to 1 in the file, kept by upscaler and given back on the row; the custom part \"75% · 1920×1080 → 2560×1440\";"
            + " DLAA under DLSS, native AA under FSR; the upscaler's rows then frame generation under its intertitle, in " + Locale.Codes.Length + " languages; " + pages + " pages drawn");
    }
}
}
