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

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static bool PrepIncomplete(GameEntry g,GameEntry warming = null,bool essentialOnly = false) {
        return g != null && (PrepHoldsBench(g) || g.PartlyPrepared || (!essentialOnly && (g == warming || CompleteDue(g))));
    }
    internal const string AllowEssentialVariable = "KELVAROQ_BENCH_ALLOW_ESSENTIAL";
    internal static bool AllowEssential { get { return Environment.GetEnvironmentVariable(AllowEssentialVariable) == "1"; } }
    string PrepLeftTime(GameEntry g) {
        double seconds = 0;
        bool running = g == warmGame && warmValue.Total > 0 && !warmChecking && !warmReading;
        if (PrepHoldsBench(g) || g.PartlyPrepared) {
            int left = running && !warmFull ? warmValue.Total - warmValue.Done : Math.Max(0,g.pipelines - g.prepared);
            if (left <= 0 || prefs.essentialRate <= 0) return null;
            seconds += PrepSeconds(left,true)[0];
        }
        if (CompleteDue(g)) {
            int left = running && warmFull ? warmValue.Total - warmValue.Done : g.fullLeft;
            if (left <= 0 || prefs.prepRate <= 0) return null;
            seconds += PrepSeconds(left,false)[0];
        }
        return seconds > 0 ? T("aboutTime",Duration(seconds)) : null;
    }
    string PrepLeft(GameEntry g) {
        string left = Outstanding(g);
        if (left != null) return left;
        if (g.PartlyPrepared) return T("shadersPartial");
        if (CompleteDue(g) && CompleteLine(g) != null) return CompleteLine(g);
        return T(warmGame == g ? "prepPill" : "warmupNeeded");
    }
    internal Grid benchGate;
    void ShowBenchPrepGate(GameEntry g) {
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { Width = 500, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var face = DialogFace(card,new Thickness(28,26,28,24));
        var stack = new StackPanel();
        var badge = new Border { Width = 44, Height = 44, Background = P("AmberSoft"), HorizontalAlignment = HorizontalAlignment.Left,
            Child = Glyph("",18,P("Amber")) };
        ((TextBlock)badge.Child).HorizontalAlignment = HorizontalAlignment.Center;
        stack.Children.Add(badge);
        var title = Heading(T("benchPrepIncomplete"),21,P("Ink")); title.Margin = new Thickness(0,16,0,8); stack.Children.Add(title);
        var what = Text(PrepLeft(g),13.5,P("AccentLine"),600); what.Margin = new Thickness(0,0,0,8); stack.Children.Add(what);
        string time = PrepLeftTime(g);
        stack.Children.Add(Text(time != null ? T("benchPrepFirst",time) : T("benchPrepFirstPlain"),14,P("Muted")));
        var actions = new WrapPanel { Margin = new Thickness(0,22,0,0) };
        Action close = delegate { overlay.Children.Remove(shade); if (benchGate == shade) benchGate = null; };
        var finish = Btn(T("benchPrepFinish"),delegate { close(); FinishPrepFirst(g); },"Primary","");
        var anyway = Btn(T("benchPrepAnyway"),delegate { close(); ShowBenchStart(g); },"Button",GlyphOf(0xEC4A));
        var cancel = Btn(T("cancel"),delegate { close(); },"Ghost");
        foreach (var b in new[]{finish,anyway,cancel}) { b.Margin = new Thickness(0,0,10,0); b.MinHeight = 40; actions.Children.Add(b); }
        stack.Children.Add(actions);
        card.Children.Add(face); FitDialog(card,face,stack,actions);
        shade.Children.Add(card);
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) close(); };
        overlay.Children.Add(shade);
        benchGate = shade;
        Motion.Enter(card,14);
        FocusManager.SetFocusedElement(shade,finish);
        finish.Focus();
    }
    void FinishPrepFirst(GameEntry g) {
        if (warmGame == g) Precompile.Hurry(WorkersFor(warmFull,true));
        else if (PrepHoldsBench(g) || g.PartlyPrepared) {
            if (warmGame != null) { warmQueue.Remove(g); warmQueue.Insert(0,g); RefreshWarm(); } else StartWarmup(g);
        }
        else {
            if (CompleteDue(g) && WarmRetry.Blocked(g,true,Product.Version)) StartComplete(g);
            else {
                bgHeld.Remove(g);
                if (!ResumeBackground()) RefreshWarm();
            }
        }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark: the preparation of " + g.Title + " finished first (" + (warmGame == g ? "under way" : g.shaders ?? "never") + ")");
        Go("warmup");
    }
    void KeepPrepMark(GameEntry g,string run) {
        if (!PrepIncomplete(g,warmGame)) return;
        try { BenchPrepMark.Write(RunNote.Home(run),g); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; Diagnostics.LauncherLog(home,"Benchmark: the incomplete preparation not noted beside the run: " + e.Message); }
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Benchmark: started with the preparation incomplete (" + PrepLeft(g) + "), the run marked");
    }
    void BenchPrepLine(StackPanel stack,bool incomplete) {
        if (!incomplete) return;
        var line = Text(T("benchPrepIncomplete"),13,P("Amber"),600); line.Margin = new Thickness(0,-8,0,14);
        stack.Children.Add(line);
    }

    static IEnumerable<Button> GateButtons(DependencyObject node) {
        foreach (var child in LogicalTreeHelper.GetChildren(node)) {
            var d = child as DependencyObject;
            if (d == null) continue;
            var b = d as Button;
            if (b != null) { yield return b; continue; }
            foreach (var deeper in GateButtons(d)) yield return deeper;
        }
    }
    internal static void BenchPrepGateChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("benchPrepGate: " + what); };
        UiContext();
        Func<GameEntry> ready = () => new GameEntry { title = "Stand-in", shaders = "ready", essentialTotal = 5792, pipelines = 5792, prepared = 5792 };
        var other = ready();
        var cases = new List<Tuple<string,GameEntry,GameEntry,bool>>();
        Action<string,Action<GameEntry>,bool,bool> row = (name,set,warming,expected) => {
            var x = ready(); set(x); cases.Add(Tuple.Create(name,x,warming ? x : other,expected));
        };
        row("never prepared",x => { x.shaders = "never"; x.prepared = 0; },false,true);
        row("to prepare (a new cache key)",x => { x.shaders = "needed"; x.prepared = 0; },false,true);
        row("waiting for world entry",x => { x.prepMissing = 3244; x.prepared = 2548; },false,!WarmRetry.Enabled);
        row("its preparation under way",x => {},true,true);
        row("Complete asked, its rest left",x => { x.fullWanted = true; x.fullLeft = 96602; x.fullChecked = true; },false,true);
        row("Complete asked, its rest not counted yet",x => { x.fullWanted = true; x.fullLeft = 0; x.fullChecked = false; },false,true);
        row("Complete asked and done",x => { x.fullWanted = true; x.fullLeft = 0; x.fullChecked = true; },false,false);
        row("Essential ready, Complete never asked",x => { x.fullLeft = 96602; x.fullChecked = true; },false,false);
        row("another game's preparation under way",x => {},false,false);
        foreach (var c in cases) need(PrepIncomplete(c.Item2,c.Item3) == c.Item4,c.Item1 + ": " + !c.Item4);
        var completeOnly = new[]{ "its preparation under way", "Complete asked, its rest left", "Complete asked, its rest not counted yet" };
        foreach (var c in cases) need(PrepIncomplete(c.Item2,c.Item3,true) == (c.Item4 && !completeOnly.Contains(c.Item1)),c.Item1 + ", Essential only: " + !c.Item4);
        need(!PrepIncomplete(null) && PrepIncomplete(new GameEntry()),"no game; a game never prepared");

        var started = new List<GameEntry>();
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,true);
        Demo.Fill(p);
        Func<int,GameEntry> demoGame = i => {
            var x = p.library[i];
            x.shaders = "ready"; x.essentialTotal = 5792; x.pipelines = 5792; x.prepared = 5792; x.prepMissing = 0; x.prepFailed = 0; x.prepPartial = false;
            x.fullWanted = false; x.fullLeft = 0; x.fullChecked = true;
            return x;
        };
        WarmProbe = x => started.Add(x);
        shell.warmGame = null; shell.warmQueue.Clear();
        try {
            shell.BenchPrepDetailChecks(root,demoGame(1),need);
            need(started.Count == 0,"preparation details never start a pass");
            Func<string,Button> named = name => shell.overlay.Children.Cast<UIElement>().SelectMany(e => GateButtons(e)).FirstOrDefault(b => AutomationProperties.GetName(b) == name);
            Action<Button> click = b => b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            var g = demoGame(0); g.fullWanted = true; g.fullLeft = 96602;
            shell.overlay.Children.Clear();
            shell.StartBenchmark(g);
            need(shell.benchGate != null && shell.overlay.Children.Contains(shell.benchGate),"incomplete: the window");
            need(named(shell.T("benchStart")) == null && shell.bench == null && started.Count == 0 && shell.warmThenPlay == null,"incomplete: nothing started, no start card");
            var buttons = GateButtons(shell.benchGate).ToList();
            need(buttons.Count == 3 && AutomationProperties.GetName(buttons[0]) == shell.T("benchPrepFinish") && AutomationProperties.GetName(buttons[1]) == shell.T("benchPrepAnyway")
                && AutomationProperties.GetName(buttons[2]) == shell.T("cancel"),"its buttons: " + String.Join(", ",buttons.Select(b => AutomationProperties.GetName(b))));
            need(buttons[0].Style == shell.S("Primary") && buttons[1].Style != shell.S("Primary") && buttons[2].Style == shell.S("Ghost"),"the first Primary, Cancel discreet");
            need(FocusManager.GetFocusedElement(shell.benchGate) == buttons[0],"the first focused");
            var said = LogicalTexts(shell.benchGate).ToList();
            need(p.prepRate <= 0 && said.Contains(shell.T("benchPrepFirstPlain")),"the preparation finishes first: " + String.Join(" | ",said));
            p.prepRate = 30;
            string time = shell.PrepLeftTime(g);
            shell.overlay.Children.Clear(); shell.ShowBenchPrepGate(g);
            said = LogicalTexts(shell.benchGate).ToList();
            need(time == shell.T("aboutTime",shell.Duration(shell.PrepSeconds(96602,false)[0])) && said.Contains(shell.T("benchPrepFirst",time)),
                "the time it still takes on this PC: " + String.Join(" | ",said));
            p.prepRate = 0;
            buttons = GateButtons(shell.benchGate).ToList();
            click(buttons[1]);
            need(shell.benchGate == null && named(shell.T("benchStart")) != null && started.Count == 0 && shell.bench == null,"Start anyway: the start card, nothing started yet");
            string run = Path.Combine(root,"bench-prep-gate","20261209-190000");
            Directory.CreateDirectory(run);
            shell.KeepPrepMark(g,run);
            need(BenchPrepMark.Read(run),"Start anyway: the run marked");
            var done = demoGame(1);
            shell.overlay.Children.Clear();
            shell.StartBenchmark(done);
            need(shell.benchGate == null && named(shell.T("benchStart")) != null,"complete: the start card, no window");
            string clean = Path.Combine(root,"bench-prep-gate","20261209-191500");
            Directory.CreateDirectory(clean);
            shell.KeepPrepMark(done,clean);
            need(!BenchPrepMark.Read(clean) && !File.Exists(Path.Combine(clean,BenchPrepMark.FileName)),"complete: no mark");
            string session = Path.Combine(root,"bench-prep-gate","20261209-193000");
            string round = Benchmark.RoundFolder(session,2);
            Directory.CreateDirectory(round);
            File.WriteAllText(Path.Combine(session,Benchmark.PlanFile),"{}");
            shell.KeepPrepMark(g,round);
            need(BenchPrepMark.Read(RunNote.Home(round)) && File.Exists(Path.Combine(session,BenchPrepMark.FileName)),"a run of a series: its session marked");
            Benchmark.Save(run,new Benchmark.Result { Status = "complete", Overall = new Benchmark.Stats { Samples = 100, Fps = 40, P50 = 25, P95 = 30, P99 = 35, Worst = 50 } });
            Benchmark.Save(clean,new Benchmark.Result { Status = "complete", Overall = new Benchmark.Stats { Samples = 100, Fps = 40, P50 = 25, P95 = 30, P99 = 35, Worst = 50 } });
            var marked = BenchHistory.Read(run); var unmarked = BenchHistory.Read(clean);
            need(marked != null && marked.PrepIncomplete && unmarked != null && !unmarked.PrepIncomplete,"read again: marked " + (marked != null && marked.PrepIncomplete) + ", clean " + (unmarked != null && unmarked.PrepIncomplete));
            string allow = Environment.GetEnvironmentVariable(AllowEssentialVariable);
            try {
                Environment.SetEnvironmentVariable(AllowEssentialVariable,"1");
                need(AllowEssential,"the variable read");
                shell.overlay.Children.Clear();
                shell.StartBenchmark(g);
                need(shell.benchGate == null && named(shell.T("benchStart")) != null && CompleteDue(g),"KELVAROQ_BENCH_ALLOW_ESSENTIAL=1: the start card, the Complete left");
                var unprepared = demoGame(3); unprepared.shaders = "needed"; unprepared.prepared = 0;
                shell.overlay.Children.Clear();
                shell.StartBenchmark(unprepared);
                need(shell.benchGate != null,"KELVAROQ_BENCH_ALLOW_ESSENTIAL=1: Essential to make still asks first");
            } finally { Environment.SetEnvironmentVariable(AllowEssentialVariable,allow); }
            need(!AllowEssential,"off by default");
            Action<GameEntry> finishFor = x => {
                shell.overlay.Children.Clear(); shell.page = "details";
                shell.ShowBenchPrepGate(x);
                var first = GateButtons(shell.benchGate).First();
                click(first);
            };
            var needed = demoGame(2); needed.shaders = "needed"; needed.prepared = 0;
            finishFor(needed);
            need(started.Count == 1 && started[0] == needed && shell.page == "warmup" && shell.warmThenPlay == null && shell.bench == null && shell.benchGate == null,
                "Finish first, to prepare: started, its page, nothing after it");
            started.Clear();
            shell.bgHeld.Add(g);
            finishFor(g);
            need(!shell.bgHeld.Contains(g) && started.Count == 0 && shell.page == "warmup" && shell.warmThenPlay == null,"Finish first, Complete: taken up again in the background");
            shell.warmGame = g; shell.warmBegan = shell.warmStart = Demo.Clock.AddSeconds(-30);
            finishFor(g);
            need(started.Count == 0 && shell.page == "warmup" && shell.warmThenPlay == null && shell.warmGame == g,"Finish first, under way: joined");
            shell.warmGame = null;
        } finally { WarmProbe = null; }
        var en = new Locale("en");
        foreach (string code in Locale.Codes) {
            var words = new Locale(code);
            foreach (var key in new[]{ "benchPrepIncomplete", "benchPrepFirstPlain", "benchPrepFinish", "benchPrepAnyway", "skipStutter" })
                need(words.Strings.ContainsKey(key) && words.T(key).Trim().Length > 0 && (code == "en" || words.T(key) != en.T(key)),code + ": " + key);
            need(words.Strings.ContainsKey("benchPrepFirst") && words.Strings["benchPrepFirst"].Contains("{0}") && words.T("benchPrepFirst","x").StartsWith(words.T("benchPrepFirstPlain").TrimEnd('.','。'),StringComparison.Ordinal)
                && (code == "en" || words.Strings["benchPrepFirst"] != en.Strings["benchPrepFirst"]) && !words.Strings.ContainsKey("benchPrepGateBody"),code + ": the preparation finishes first, its time");
            need(!words.Strings.ContainsKey("benchShadersFirst") && !words.Strings.ContainsKey("benchShadersFirstBody"),code + ": the refusal's words gone");
        }
        Console.WriteLine("benchPrepGate: " + cases.Count + " cases of an incomplete preparation, Essential only for our tools; the window, its time left, its buttons, Finish first (started, taken up, joined), Start anyway marked; KELVAROQ_BENCH_ALLOW_ESSENTIAL; the mark read again; the words in " + Locale.Codes.Length + " languages");
    }
}

internal static class BenchPrepMark {
    internal const string FileName = "bench-prep.json", Format = "kelvaroq-bench-prep";
    internal const string Key = "preparation_incomplete";
    internal static void Write(string folder,GameEntry g) {
        if (String.IsNullOrEmpty(folder) || g == null) return;
        Directory.CreateDirectory(folder);
        Files.WriteAtomic(Path.Combine(folder,FileName),Files.Json.Serialize(new Dictionary<string,object> { {"format",Format}, {"version",1}, {Key,true},
            {"shaders",g.shaders ?? "never"}, {"prepared",g.prepared}, {"pipelines",g.pipelines}, {"partial",g.PartlyPrepared},
            {"complete_wanted",g.fullWanted}, {"complete_left",g.fullChecked ? (object)g.fullLeft : null},
            {"written_utc",DateTime.UtcNow.ToString("o",CultureInfo.InvariantCulture)} }));
    }
    internal static bool Read(string folder) { return Read(folder,Benchmark.ReadJson); }
    internal static bool Read(string folder,Func<string,Dictionary<string,object>> json) {
        if (String.IsNullOrEmpty(folder)) return false;
        var doc = json(Path.Combine(folder,FileName));
        return doc != null && doc.Get("format") as string == Format && doc.Get(Key) is bool && (bool)doc[Key];
    }
}
}
