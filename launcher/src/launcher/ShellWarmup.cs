// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    GameEntry warmGame, warmThenPlay;
    WarmupProgress warmValue = new WarmupProgress();
    WarmClock warmClock = new WarmClock();
    DateTime warmStart;
    DateTime warmBegan;
    DateTime WarmBegan { get { return warmBegan == default(DateTime) || warmBegan > warmStart ? warmStart : warmBegan; } }
    bool warmHadRead;
    int warmBefore;
    bool warmDetails;
    internal const double ReadShare = 0.1;
    bool warmSkip, warmChecking, closeAfterWarmup;
    bool warmReading;
    int warmRead;
    const double FirstBatch = 60000;
    bool playAnyway;
    readonly List<GameEntry> warmQueue = new List<GameEntry>();
    sealed class WarmRow { internal ScaleTransform Fill; internal Run Step, Percent, Count, Threads; internal TextBlock Eta; internal Button Skip, Play; }
    WarmRow warmRow;
    string WarmLog { get { return demo ? null : Path.Combine(home,"precompile-engine.log"); } }

    string WarmThreads() {
        var v = warmValue;
        if (warmReading || v == null || !v.ThreadsAllowed.HasValue || !v.ThreadsStarted.HasValue || v.ThreadsStarted.Value <= 0) return "";
        var gpu = demo ? null : CurrentHardware() != null ? CurrentHardware().Preferred : null;
        string why = ThreadsWhy(v,gpu != null && gpu.vendor == 0x1002);
        int cardCap = v.ThreadsCardCap.HasValue && v.ThreadsCardCap.Value > 0 ? v.ThreadsCardCap.Value : AmdThreadCap;
        string card = v.CardCapReason == "KELVAROQ_COMPILER_WORKERS_AMD" ? T("warmThreadsTrial",cardCap) : T("warmThreadsCard",cardCap);
        return "  ·  " + T("warmThreads",v.ThreadsAllowed.Value,v.ThreadsStarted.Value)
            + (why == "card" ? " (" + card + ")" : why == "memory" ? " (" + T("warmThreadsMemory") + ")" : "");
    }
    internal const double EtaFrom = 0.30;
    internal static bool EtaShown(int done,int total) { return total > 0 && done >= EtaFrom * total; }
    internal const int AmdThreadCap = 8;
    internal static string ThreadsWhy(WarmupProgress v,bool amd) {
        if (v == null || !v.ThreadsStarted.HasValue) return null;
        if (v.ThreadsBound != null) return v.ThreadsBound == "card_cap" ? "card" : v.ThreadsBound == "memory" ? "memory" : null;
        if (amd && v.ThreadsStarted.Value == AmdThreadCap && (!v.ThreadsAllowed.HasValue || v.ThreadsAllowed.Value <= AmdThreadCap)) return "card";
        return v.MemoryBound ? "memory" : null;
    }
    string WarmPercent() {
        if (WarmSnapshot.Live && (warmReading || warmChecking || warmValue.Total == 0)) return "…";
        if (!warmReading && !warmHadRead && (warmChecking || warmValue.Total == 0)) return "…";
        return WarmFraction().ToString("P0",locale.Culture);
    }
    string Duration(double seconds) {
        if (seconds < 60) return T("etaSeconds",(int)Math.Max(1,Math.Ceiling(seconds)));
        return Played((long)Math.Ceiling(seconds / 60) * 60);
    }
    string WarmEta() {
        double seconds = Math.Max(0,(Now - WarmBegan).TotalSeconds);
        string spent = T("elapsed",WarmSnapshot.Live && seconds >= 60 ? WarmDuration(seconds) : Duration(seconds));
        if (warmSkip) return T("skipping") + "  ·  " + spent;
        if (WarmSnapshot.Live) {
            if (warmReading || warmChecking || WarmFinishing) return spent;
            if (warmValue.Total > 0 && warmValue.Done >= 0.99 * warmValue.Total) return T("warmUnknownTime") + "  ·  " + spent;
            string waited = WaitedLeft();
            return waited != null ? waited + "  ·  " + spent : spent;
        }
        if (warmReading || warmChecking) return T("estimating") + "  ·  " + spent;
        double elapsed = Math.Max(0,(Now - warmStart).TotalSeconds);
        if (WarmSnapshot.Enabled) {
            if (WarmFinishing) return spent;
            if (warmValue.Total > 0 && (warmValue.Done >= 0.99 * warmValue.Total || elapsed - warmClock.LastAdvance >= 15))
                return T("warmUnknownTime") + "  ·  " + spent;
        }
        bool essential = !warmFull && warmScoped;
        var seen = warmClock.Remaining(warmValue.Done,warmValue.Total,essential ? prefs.essentialRate : prefs.prepRate);
        bool capped;
        double? left = FirstPrep.LeftToShow(warmValue.Done,warmValue.Total,elapsed,seen,
            PaceMeasured(essential) ? PrepSeconds(Math.Max(0,warmValue.Total - warmValue.Done),essential) : null,out capped);
        if (warmValue.EtaMs.HasValue) { left = warmValue.EtaMs.Value / 1000.0; capped = false; }
        else if (!EtaShown(warmValue.Done,warmValue.Total)) left = null;
        return (left.HasValue ? T(capped ? "timeLeftOver" : "timeLeft",Duration(left.Value)) : T("estimating")) + "  ·  " + spent;
    }
    string WaitedLeft() {
        int left = warmValue.Total - warmValue.Done;
        if (!warmFull || warmGame == null || warmThenPlay != warmGame || left <= 0) return null;
        if (prefs.prepRate > 0) return T("timeLeft",Duration(PrepSeconds(left,false)[0]));
        if (warmValue.EtaMs.HasValue && warmValue.EtaMs.Value > 0 && EtaShown(warmValue.Done,warmValue.Total)) return T("timeLeft",Duration(warmValue.EtaMs.Value / 1000.0));
        return null;
    }
    string FirstPrepTime() {
        if (!PaceMeasured(false)) return null;
        int count = prefs.library.Select(g => g.fullLeft > 0 ? g.fullLeft : g.manifestTotal).DefaultIfEmpty(0).Max();
        return PrepTime(count > 0 ? count : FirstPrep.TypicalPipelines,false);
    }
    bool PaceMeasured(bool essential) {
        return (warmGame == null || !WarmSnapshot.Live) && (essential ? prefs.essentialRate : prefs.prepRate) > 0;
    }
    string EssentialTime() {
        if (!PaceMeasured(true)) return null;
        int count = prefs.library.Select(g => g.essentialTotal).DefaultIfEmpty(0).Max();
        return PrepTime(count > 0 ? count : FirstPrep.TypicalEssential,true);
    }
    bool warmScoped;
    string Discovered(GameEntry g) {
        if (g.manifestTotal <= 0) return null;
        string text = T("manifestFound",Grouped(g.manifestTotal));
        int? shared = demo ? (g.manifestShared > 0 ? (int?)g.manifestShared : null) : Precompile.SharedCount(Engine.Folder,g.console ?? prefs.console);
        if (shared.HasValue) text += "\n" + T("manifestShared",Grouped(shared.Value));
        return g.manifestWaiting > 0 ? text + "  ·  " + T("manifestWaiting",Grouped(g.manifestWaiting)) : text;
    }
    string Outstanding(GameEntry g) {
        int left = Math.Max(0,g.pipelines - g.prepared);
        if (g.shaders != "needed" || g.pipelines <= 0) return null;
        string text = g.prepared > 0 ? T("preparedOf",Grouped(g.prepared),Grouped(g.pipelines)) : T("pipelineCount",Grouped(g.pipelines));
        if (left > 0 && PaceMeasured(g.essentialTotal > 0)) text += "  ·  " + PrepTime(left,g.essentialTotal > 0);
        return text;
    }
    string CompleteLine(GameEntry g) {
        if (g.shaders != "ready" || g.fullLeft <= 0) return null;
        bool queued = g.fullWanted && !WarmRetry.Blocked(g,true,Product.Version);
        if (!PaceMeasured(false)) return T(queued ? "completeQueuedPlain" : "completeLeftPlain",Grouped(g.fullLeft));
        return T(queued ? "completeQueued" : "completeLeft",Grouped(g.fullLeft),PrepTime(g.fullLeft,false));
    }
    GameEntry autoWarm, launchAfterWarm;
    BenchRun launchAfterWarmRun;
    int autoMade;
    void StartAutoWarm(GameEntry g) {
        if (demo || g == null || (WarmRetry.Blocked(g,false,Product.Version) && !g.WorldSincePrep) || !g.preload || !prefs.preload || !Product.PreloadAllowed || !Precompile.Available) return;
        if (working || warmGame != null || warmQueue.Contains(g) || WindowsRefused(false) || EngineBusy(() => StartAutoWarm(g),true)) return;
        autoWarm = g;
        RunWarmup(g);
    }
    GameEntry bgWarm;
    readonly HashSet<GameEntry> bgHeld = new HashSet<GameEntry>();
    bool WarmGivesWay { get { return warmGame != null && (warmGame == autoWarm || warmGame == bgWarm); } }
    bool AutoPrepareAllowed { get { return !demo && CliRun == null && prefs.preload && (BackgroundProbe != null || (Product.PreloadAllowed && Precompile.Available)); } }
    bool CompleteAllowed { get { return !demo && CliRun == null && prefs.library.Any(x => x.fullWanted) && (BackgroundProbe != null || (Product.PreloadAllowed && Precompile.Available)); } }
    internal static Action<GameEntry> BackgroundProbe;
    internal static GameEntry NextBackground(IEnumerable<GameEntry> library,ICollection<GameEntry> held,Func<string,bool> exists) {
        bool full;
        return NextBackground(library,held,exists,out full);
    }
    internal static GameEntry NextBackground(IEnumerable<GameEntry> library,ICollection<GameEntry> held,Func<string,bool> exists,out bool full,bool essentials = true) {
        string release = Product.Version;
        var list = library.ToList();
        var g = essentials ? list.FirstOrDefault(x => x.autoPrepare && x.shaders != "ready" && x.preload && !held.Contains(x) && !WarmRetry.Blocked(x,false,release) && exists(x.path)) : null;
        full = g == null;
        if (g == null) g = list.FirstOrDefault(x => CompleteDue(x) && !held.Contains(x) && !WarmRetry.Blocked(x,true,release) && exists(x.path));
        return g;
    }
    internal static bool CompleteDue(GameEntry x) { return x.fullWanted && x.shaders == "ready" && (x.fullLeft > 0 || !x.fullChecked); }
    static bool LevelReady(GameEntry g,bool full) {
        return full ? g.fullChecked && g.fullLeft == 0 : g.shaders == "ready";
    }
    bool warmFull;
    System.Windows.Threading.DispatcherTimer prepGuard;
    bool warmEngine;
    DateTime? warmEngineAt;
    const int EngineGuardSeconds = 10;
    internal static Func<IEnumerable<int>> EnginePidsProbe;
    void StartPrepGuard() {
        warmEngine = false; warmEngineAt = null;
        if (demo) return;
        if (prepGuard == null) {
            prepGuard = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromSeconds(2) };
            prepGuard.Tick += delegate { Guard(PrepGuardTick); };
        }
        prepGuard.Start();
    }
    internal void PrepGuardTick() {
        if (warmGame == null) { if (prepGuard != null) prepGuard.Stop(); return; }
        if (WarmSnapshot.Enabled && warmRow != null) {
            warmRow.Eta.Text = WarmEta();
            if (WarmSnapshot.Live) warmRow.Count.Text = WarmCount();
        }
        if (!Precompile.ForeignNow(EnginePidsProbe ?? Product.EnginePids)) return;
        if (!warmEngine) {
            warmEngine = true; warmEngineAt = DateTime.UtcNow; warmSkip = true;
            Diagnostics.LauncherLog(home,"Preparation paused: another engine started" + Product.LiveEngines() + "; it goes on once no engine runs");
            UpdateWarm();
        } else if (warmEngineAt.HasValue && (DateTime.UtcNow - warmEngineAt.Value).TotalSeconds >= EngineGuardSeconds) {
            warmEngineAt = null;
            Precompile.Abort();
            Diagnostics.LauncherLog(home,"Preparation: its engine ended " + EngineGuardSeconds + " s after another engine started");
        }
    }
    internal static bool HoldAfter(bool failed,bool skipped,bool forPlay,bool forEngine,bool ready) {
        return failed || (skipped && !forPlay && !forEngine && !ready);
    }
    internal static int RunWorkers(string mode,bool full,bool waited,int processors) {
        if (waited) return mode == "gentle" ? Precompile.Workers("gentle",processors) : 0;
        if (full && !Precompile.CompleteCores) return mode == "fast" ? 0 : Precompile.Workers("gentle",processors);
        return Precompile.Workers(mode ?? "quiet",processors);
    }
    internal static int[] LiveWorkers(string mode,bool full,bool waited,int processors) {
        return new[]{ RunWorkers(mode,full,false,processors), RunWorkers(mode,full,waited,processors) };
    }
    int WorkersFor(bool full,bool waited) { return RunWorkers(Precompile.Intensity(prefs.warmMode),full,waited,Environment.ProcessorCount); }
    internal static bool TrayLabel { get { return Product.Enabled("KELVAROQ_TRAY_LABEL"); } }
    internal const string TrayGlyph = "\uE70D";
    UIElement WarmModeChoice() {
        return Segmented(T("warmMode"),new[]{T("warmModeGentle"),T("warmModeQuiet"),T("warmModeFast")},
            Math.Max(0,Array.IndexOf(Precompile.Intensities,Precompile.Intensity(prefs.warmMode))),
            i => { prefs.warmMode = Precompile.Intensities[i]; Persist(); Guard(IntensityChanged); },Precompile.QuietForced != "1");
    }
    internal FrameworkElement WarmModeLine() {
        var box = new StackPanel { HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,10,0,0) };
        var caption = Text(T("warmMode"),12.5,P("Muted")); caption.HorizontalAlignment = HorizontalAlignment.Right; caption.Margin = new Thickness(0,0,0,4); box.Children.Add(caption);
        var choice = (FrameworkElement)WarmModeChoice(); choice.HorizontalAlignment = HorizontalAlignment.Right; box.Children.Add(choice);
        if (Sections().Contains("storage")) {
            var link = LinkBtn(T("warmModeLink"),delegate { section = "storage"; Go("settings"); });
            link.HorizontalAlignment = HorizontalAlignment.Right; link.Margin = new Thickness(0,4,0,0); box.Children.Add(link);
        }
        return box;
    }
    void IntensityChanged() {
        if (warmGame == null) return;
        string mode = Precompile.Intensity(prefs.warmMode);
        var live = LiveWorkers(mode,warmFull,warmThenPlay == warmGame,Environment.ProcessorCount);
        Precompile.SetWorkers(live[0],live[1]);
        Precompile.SetQuiet(Precompile.Discreet(mode));
        Precompile.SetClock(Precompile.FullClock(mode));
    }
    internal bool CompleteChosen { get { return prefs.prepLevel != "essential"; } }
    internal bool CompleteWaited(GameEntry g) {
        return g != null && CompleteChosen && g.preload && g.shaders == "ready" && !LevelReady(g,true);
    }
    void WaitComplete(GameEntry g,bool open) {
        if (!demo && (WindowsRefused(false) || EngineBusy(() => WaitComplete(g,open)))) { if (warmThenPlay == g && warmGame == null) warmThenPlay = null; return; }
        warmThenPlay = g;
        RequestComplete(g);
        Guard(Persist);
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Play waits for the complete preparation of " + g.Title + " ("
            + (g.fullChecked ? g.fullLeft + " pipelines left" : "its rest to count first") + ")");
        RunWarmup(g,true);
        if (open) Go("warmup");
    }
    void LaunchAfterWarm(GameEntry next,BenchRun run) {
        Guard(delegate { Launch(next,run != null || !CompleteWaited(next),run); });
    }
    UIElement LevelChoice() {
        return Segmented(T("prepLevel"),new[]{T("levelEssential"),T("levelComplete")},CompleteChosen ? 1 : 0,i => SetPrepLevel(i == 1),true,null,LevelNotes());
    }
    internal string[] LevelNotes() {
        string essential = EssentialTime(), rest = FirstPrepTime();
        return new[]{essential,rest == null ? null : "+ " + rest};
    }
    internal void SetPrepLevel(bool complete) {
        if (CompleteChosen == complete) { if (complete) WarmAll(true); return; }
        prefs.prepLevel = complete ? "complete" : "essential";
        foreach (var g in prefs.library) { if (complete) RequestComplete(g); else g.fullWanted = false; }
        if (!complete && warmGame != null && warmFull && !warmSkip) {
            if (warmThenPlay == warmGame) playAnyway = true;
            warmSkip = true; UpdateWarm();
        }
        Guard(Persist);
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Preparation level: " + (complete ? "Complete, every game's rest asked" : "Essential, no game's rest asked"));
        if (!complete || !ResumeBackground()) RefreshWarm();
    }
    void CompleteByDefault() {
        if (!CompleteChosen) return;
        int asked = 0;
        foreach (var g in prefs.library.Where(x => !x.fullWanted)) { g.fullWanted = true; asked++; }
        if (asked == 0) return;
        Persist();
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Preparation level: Complete, the rest of " + asked + " game(s) asked");
    }
    internal static void PrepLevelChecks(string home) {
        UiContext();
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(home,p,true);
        Demo.Fill(p);
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("prepLevel: " + what); };
        need(p.prepLevel == null && shell.CompleteChosen && p.library.Count > 1,"Complete by default");
        shell.SetPrepLevel(false);
        need(p.prepLevel == "essential" && !shell.CompleteChosen && p.library.All(g => !g.fullWanted),"Essential asks none");
        shell.SetPrepLevel(true);
        need(p.prepLevel == "complete" && shell.CompleteChosen && p.library.All(g => g.fullWanted),"Complete asks every game's rest");
        foreach (string level in new[]{ null, "essential" }) {
            string folder = Path.Combine(home,"level-" + (level ?? "default")); Directory.CreateDirectory(folder);
            var q = new Preferences { onboarded = true, language = "en", prepLevel = level };
            q.library.Add(new GameEntry { path = Path.Combine(folder,"before.exe"), shaders = "ready", essentialTotal = 5792, fullLeft = 96602, fullChecked = true });
            var start = new Shell(folder,q,false);
            bool asked = q.library.All(g => g.fullWanted);
            need(q.prepLevel == level && start.CompleteChosen == (level == null) && asked == (level == null),"a library from before, " + (level ?? "no level chosen") + ": rest asked " + asked);
        }
        p.essentialRate = 0; p.prepRate = 0;
        need(shell.LevelNotes().All(n => n == null),"no length before this PC measured its pace");
        p.essentialRate = 4.6; p.prepRate = 30;
        var notes = shell.LevelNotes();
        need(notes[0] != null && notes[1] != null && notes[1].StartsWith("+ "),"both lengths once measured, Complete's after Essential's");
        foreach (string code in Locale.Codes) {
            var words = new Locale(code);
            need(words.T("prepLevel").Length > 0 && words.T("prepLevelHint").Length > 0 && (code == "en" || words.T("prepLevel") != new Locale("en").T("prepLevel")),"the words in " + code);
        }
        Console.WriteLine("prepLevel: Complete by default, a library from before asks every game's rest, Essential kept when chosen, lengths from this PC's pace only, the words in every language");
    }
    internal void WarmAll(bool onlyComplete) {
        if (!onlyComplete) foreach (var g in prefs.library.Where(x => x.shaders != "ready" && x != warmGame).ToList()) StartWarmup(g);
        if (!CompleteChosen) return;
        foreach (var g in prefs.library) RequestComplete(g);
        Guard(Persist);
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Complete asked for every game (" + prefs.library.Count(CompleteDue) + " with a rest to make or to count)");
        if (!ResumeBackground()) RefreshWarm();
    }
    internal string LevelWord(GameEntry g) {
        return T(warmFull ? "levelComplete" : g != null && g.fullWanted ? "levelEssentialThen" : "levelEssential");
    }
    void RequestComplete(GameEntry g) {
        g.fullWanted = true;
        bgHeld.Remove(g);
        if (warmGame != g && WarmRetry.Blocked(g,true,Product.Version)) WarmRetry.Finish(g,true);
    }

    void StartComplete(GameEntry g) {
        if (g == null || (g.fullWanted && !WarmRetry.Blocked(g,true,Product.Version))) return;
        RequestComplete(g);
        Guard(Persist);
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Complete preparation asked for " + g.Title + " (" + g.fullLeft + " pipelines left)");
        if (!ResumeBackground()) RefreshWarm();
    }
    int PhysicalCores() {
        var hw = demo ? hardware : CurrentHardware();
        return hw != null && hw.physical > 0 ? hw.physical : Math.Max(1,Environment.ProcessorCount / 2);
    }
    double[] PrepSeconds(int count,bool essential) {
        return essential ? FirstPrep.EssentialSeconds(count,prefs.essentialRate,PhysicalCores(),WorkersFor(false,false)) : FirstPrep.Seconds(count,prefs.prepRate,PhysicalCores());
    }
    string PrepTime(int count,bool essential) {
        var s = PrepSeconds(count,essential);
        return s[0] == s[1] ? T("aboutTime",Duration(s[0])) : T("timeRange",Duration(s[0]),Duration(s[1]));
    }
    void PrepareOutdated(List<GameEntry> games,bool driver) {
        if (games.Count == 0) return;
        var mine = AutoPrepareAllowed ? games.Where(g => g.preload).ToList() : new List<GameEntry>();
        foreach (var g in mine) g.autoPrepare = true;
        if (mine.Count > 0) {
            Guard(Persist);
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,(driver ? "New graphics driver" : "New engine (shader cache key " + (CacheKey ?? "none") + ")")
                + ": the shaders of " + mine.Count + " game(s) prepared again in the background");
        }
        var left = games.Where(g => !mine.Contains(g)).ToList();
        ReportOutdated(left,driver,mine);
        ResumeBackground();
    }
    bool ResumeBackground() {
        bool essentials = AutoPrepareAllowed;
        if (!(essentials || CompleteAllowed) || working || playing || closeAfterPlay || warmGame != null || warmQueue.Count > 0 || launchAfterWarm != null) return false;
        if (BackgroundProbe == null && Hardware.Enabled && (detecting == null || !detecting.IsCompleted)) return false;
        if (afterEngines != null || afterEnding != null) return false;
        bool full;
        var g = NextBackground(prefs.library,bgHeld,File.Exists,out full,essentials);
        if (g == null) return false;
        if (BackgroundProbe != null) {
            if (EngineRunningProbe != null && EngineRunningProbe()) return false;
            bgWarm = g; warmGame = g; warmFull = full; BackgroundProbe(g); return true;
        }
        if (WindowsRefused(false) || EngineBusy(() => ResumeBackground(),true)) return false;
        bgWarm = g;
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Preparation in the background: " + g.Title + (full ? ", Complete (" + g.fullLeft + " left)" : g.prepared > 0 ? ", " + g.prepared + " of " + g.pipelines + " made before" : ""));
        RunWarmup(g,full);
        return true;
    }
    void JoinBackground(GameEntry g) {
        warmThenPlay = g;
        Precompile.Hurry(WorkersFor(warmFull,true));
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Play during the background preparation: " + g.Title + " waits for it");
        RefreshWarm();
        Go("warmup");
    }
    Border prepPill;
    ScaleTransform prepFill;
    TextBlock prepPercent;
    UIElement PrepPill() {
        prepPill = new Border { Background = P("Raised"), BorderBrush = P("Edge"), BorderThickness = new Thickness(Tokens.Number("shape.edgeWidth")),
            Padding = new Thickness(12,9,12,10), Margin = new Thickness(0,0,0,10), Visibility = Visibility.Collapsed, Cursor = System.Windows.Input.Cursors.Hand };
        prepFill = null; prepPercent = null;
        if (warmGame == null) return prepPill;
        prepPill.Visibility = Visibility.Visible;
        var stack = new StackPanel();
        var head = new DockPanel();
        var icon = Glyph("\uE945",12,P("AccentLine")); icon.Margin = new Thickness(0,0,8,0); DockPanel.SetDock(icon,Dock.Left); head.Children.Add(icon);
        prepPercent = Text(WarmPercent(),12,P("Muted")); prepPercent.FontFamily = Mono;
        DockPanel.SetDock(prepPercent,Dock.Right); head.Children.Add(prepPercent);
        head.Children.Add(Line(T("prepPill"),12.5,P("Ink"),600));
        stack.Children.Add(head);
        var bar = new Grid { Height = Tokens.Number("send.pillBar"), Margin = new Thickness(0,8,0,0) };
        bar.Children.Add(new Border { Background = P("Edge") });
        prepFill = new ScaleTransform(WarmFraction(),1);
        bar.Children.Add(new Border { Background = pal.Gradient("progress"), RenderTransform = prepFill, RenderTransformOrigin = new Point(0,0.5) });
        stack.Children.Add(bar);
        prepPill.Child = stack;
        prepPill.ToolTip = warmGame.Title;
        AutomationProperties.SetName(prepPill,T("prepPill") + " " + WarmPercent());
        prepPill.MouseLeftButtonUp += delegate { Guard(delegate { Go("warmup"); }); };
        return prepPill;
    }
    double WarmFraction() {
        if (WarmSnapshot.Live) {
            if (warmReading || warmChecking || warmValue.Total <= 0) return 0;
            double part = (warmBefore + (double)warmValue.Done) / (warmBefore + (double)warmValue.Total);
            return Math.Min(warmGame == null ? 1 : 0.99,part);
        }
        double fraction = WarmFraction(warmReading,warmHadRead,warmRead,warmChecking,warmValue.Total > 0 ? warmBefore + warmValue.Done : 0,warmValue.Total > 0 ? warmBefore + warmValue.Total : 0);
        return WarmSnapshot.Enabled && warmGame != null ? Math.Min(0.99,fraction) : fraction;
    }
    internal static double WarmFraction(bool reading,bool hadRead,int read,bool checking,int done,int total) {
        if (reading) return ReadShare * Math.Min(0.95,read / FirstBatch);
        double head = hadRead ? ReadShare : 0;
        if (checking || total <= 0) return head;
        return head + (1 - head) * Math.Min(1,(double)done / total);
    }
    bool WarmFinishing {
        get { return !warmChecking && !warmReading && (warmValue.Finishing || (warmValue.Total > 0 && warmValue.Done == warmValue.Total)); }
    }
    string WarmStep() {
        if (WarmSnapshot.Enabled && WarmFinishing) return T("warmFinalizing");
        string name = warmReading ? T("readingShaders") : warmChecking ? T("checkingShaders") : T("warmCompiling");
        return warmReading || warmHadRead ? T("warmStep",warmReading ? 1 : 2,2,name) : name;
    }
    string WarmActivity(GameEntry g) {
        string step = LevelWord(g) + "  ·  " + WarmStep();
        if (!WarmSnapshot.Enabled || warmReading || warmChecking || warmValue.Total <= 0 || WarmFinishing) return step;
        int left = warmValue.Total - warmValue.Done;
        return step + "  ·  " + T(left == 1 ? "warmRemainingOne" : "warmRemaining",Grouped(left));
    }
    static string WarmDuration(double seconds) {
        var time = TimeSpan.FromSeconds(Math.Floor(seconds));
        return String.Format(System.Globalization.CultureInfo.InvariantCulture,"{0:00}:{1:00}:{2:00}",(int)time.TotalHours,time.Minutes,time.Seconds);
    }
    string WarmCount() {
        if (warmReading) return T("shadersRead",Grouped(warmRead));
        if (warmChecking) return "";
        int before = warmValue.Total > 0 ? warmBefore : 0;
        string count = T("pipelines",Grouped(before + warmValue.Done),Grouped(before + warmValue.Total));
        if (WarmSnapshot.Live && !warmSkip && !WarmFinishing && warmValue.Total > 0) {
            double idle = (Now - warmStart).TotalSeconds - warmClock.LastAdvance;
            if (idle >= 15) count += "  ·  " + T("warmIdle",WarmDuration(idle));
        }
        return count;
    }
    internal static Action<GameEntry> WarmProbe;
    internal static bool NoWindowsNotice;
    void StartWarmup(GameEntry g) {
        if (WarmProbe != null) { WarmProbe(g); return; }
        if (CopyRefused(g)) return;
        if (working || g == warmGame || warmQueue.Contains(g)) return;
        if (!demo && (WindowsRefused(false) || EngineBusy(() => StartWarmup(g)))) return;
        if (warmGame != null || demo) { warmQueue.Add(g); RefreshWarm(); return; }
        RunWarmup(g);
    }
    readonly HashSet<string> lowDiskSaid = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
    void WarnLowDisk() {
        if (demo) return;
        string cacheRoot = null, driverRoot = null;
        try { driverRoot = (System.IO.Path.GetPathRoot(DriverCache.Folder) ?? "").TrimEnd(System.IO.Path.DirectorySeparatorChar); }
        catch (Exception e) { if (!(e is ArgumentException || e is NotSupportedException || e is System.IO.PathTooLongException)) throw; }
        foreach (var where in new[]{prefs.ActiveCache,Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData)}) {
            if (String.IsNullOrEmpty(where)) continue;
            string root;
            try { root = (System.IO.Path.GetPathRoot(System.IO.Path.GetFullPath(where)) ?? "").TrimEnd(System.IO.Path.DirectorySeparatorChar); }
            catch (Exception e) { if (e is ArgumentException || e is NotSupportedException || e is System.IO.PathTooLongException || e is System.Security.SecurityException) continue; throw; }
            bool cache = cacheRoot == null;
            if (cache) cacheRoot = root;
            else if (String.Equals(root,cacheRoot,StringComparison.OrdinalIgnoreCase)) continue;
            long? free = Requirements.FreeBytes(where);
            if (!free.HasValue || !LowDisk(free.Value) || !lowDiskSaid.Add(root)) continue;
            string body = T("diskValue",Size(free.Value),root) + ". " + (cache ? T("adviceDisk",Requirements.FreeWarnGiB) : T("lowDiskDriver",Requirements.FreeWarnGiB));
            if (String.Equals(root,driverRoot,StringComparison.OrdinalIgnoreCase)) {
                long old = DriverCache.Census(DriverCache.Folder).OldBytes;
                if (old > 0) body += " " + T("lowDiskDriverOld",Size(old));
            }
            Toast(T("lowDiskTitle"),body,Hardware.GiB(free.Value) < Requirements.FreeFailGiB ? "error" : "info");
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Low disk space on " + root + ": " + free.Value / (1L << 20) + " MB free (" + (cache ? "the cache" : "the graphics driver's cache") + ")");
        }
    }
    internal static bool LowDisk(long freeBytes) { return Hardware.GiB(freeBytes) < Requirements.FreeWarnGiB; }
    async void RunWarmup(GameEntry g,bool full = false) {
        warmGame = g; warmFull = full; warmScoped = false; warmValue = new WarmupProgress(); warmClock = new WarmClock(); warmStart = Now; warmSkip = false; warmChecking = true;
        warmBegan = warmStart; warmHadRead = false; warmBefore = 0;
        string failure = null, notice = null, kind = "success";
        int deferred = 0;
        var finish = full && bgWarm == g && CliRun == null && !demo ? PrepFinishState.Begin(home,g) : null;
        try {
            StartPrepGuard();
            if (WarmSnapshot.Live) Guard(RefreshWarm); else RefreshWarm();
            Guard(WarnLowDisk);
            WarmRetry attempt = null;
            if (WarmRetry.Enabled) {
                if (autoWarm == g && g.WorldSincePrep) WarmRetry.Finish(g,false);
                attempt = WarmRetry.Begin(g,full,bgWarm == g || autoWarm == g,Product.Version);
                Persist();
            }
            var game = Installation.Select(g.path); Files.Separate(game.Root,prefs.ActiveData); Files.Separate(game.Root,prefs.ActiveCache);
            var effective = prefs.For(g);
            bool night = dark; var hw = CurrentHardware(); var loc = locale; string log = WarmLog, cache = prefs.ActiveCache;
            string console = PrepConsole(g);
            string titleHome = TitleHome(g);
            try { GraphicsSettings.Ensure(titleHome,prefs.language); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
            string graphicsFile = demo ? null : GraphicsSettings.PathIn(titleHome);
            if (ReadsFirst(g,full)) {
                warmReading = true; warmHadRead = true; warmRead = 0; warmChecking = false; warmStart = Now; RefreshWarm();
                int code;
                try {
                    code = await ObserveWarm<int,int>(n => { warmRead = n; UpdateWarm(); },
                        read => Precompile.ReadShaders(game,effective,loc,night,hw,console,read,() => warmSkip,log,graphicsFile,home));
                } finally { warmReading = false; }
                Diagnostics.LauncherLog(home,"First launch: the game's shaders read (" + warmRead + " pipelines), engine exit code " + code + (warmSkip ? ", skipped" : ""));
                if (CliReadEnded != null) CliReadEnded(code,warmRead,warmSkip,(Now - warmStart).TotalSeconds);
                if (warmSkip) { Persist(); goto Done; }
                if (code == 3) throw new Problem("warmupReadStopped",code.ToString(System.Globalization.CultureInfo.InvariantCulture));
                if (code != 0) throw new Problem("warmupReadFailed",code.ToString(System.Globalization.CultureInfo.InvariantCulture));
                warmChecking = true; RefreshWarm();
            }
            ManifestCount found = null; ScopeCount scoped = null;
            string scope = full ? null : Precompile.Essential;
            long checkedWorld = g.worldAt;
            int? total = await Task.Run(() => Precompile.Check(game,effective,loc,night,hw,console,log,graphicsFile,m => found = m,scope,s => scoped = s));
            if (finish != null) finish.Checked(total);
            warmChecking = false;
            if (found != null) { g.manifestTotal = found.Total; g.manifestBuildable = found.Buildable; g.manifestWaiting = found.Waiting; g.manifestRefused = found.Total == 0; }
            if (warmSkip) { Persist(); goto Done; }
            if (found != null && Precompile.NothingRead(found.Total,found.Buildable,found.Total == 0)) {
                if (!full) { g.shaders = "never"; g.prepared = 0; g.waiting = 0; g.prepPartial = false; }
                Persist();
                throw new Problem("warmupNotRead");
            }
            if (!total.HasValue) throw new Problem("warmupUnsupported");
            warmScoped = scoped != null;
            if (scoped != null) g.essentialTotal = scoped.Total;
            if (full) {
                if (total.Value == 0) {
                    g.fullLeft = 0; g.fullChecked = true; notice = "completeDone";
                    if (found != null) deferred = found.Waiting;
                    Persist(); goto Done;
                }
                warmValue = new WarmupProgress { Total = total.Value }; warmStart = Now; warmClock = new WarmClock(); warmClock.Add(0,0); RefreshWarm();
                bool waited = warmThenPlay == g;
                int workers = WorkersFor(true,waited);
                var made = await ObserveWarm<WarmupProgress,WarmupProgress>(ShowWarmProgress,
                    report => Precompile.Run(game,effective,loc,night,hw,console,total.Value,report,() => warmSkip,log,graphicsFile,!waited,null,workers,finish));
                double spent = (Now - warmStart).TotalSeconds;
                if (made.Done >= FirstPrep.LongDone && spent >= FirstPrep.LongSeconds) { double r = made.Done / spent; prefs.prepRate = prefs.prepRate > 0 ? (prefs.prepRate + r) / 2 : r; }
                bool ended = Precompile.Whole(made);
                g.prepLast = PrepLast.Of("complete",ended ? "done" : made.Skipped ? "paused" : "partial",total.Value,made,
                    made.Listed > 0 ? made.Listed - total.Value : g.essentialTotal,spent,console ?? prefs.console,DateTime.UtcNow);
                g.fullLeft = ended ? 0 : Math.Max(0,made.Total - made.Done);
                g.fullChecked = !WarmSnapshot.Enabled || !made.Skipped;
                notice = ended ? "completeDone" : null;
                if (ended) deferred = made.Missing ?? made.Waiting;
                Persist();
                goto Done;
            }
            Stamp(g,hw);
            if (Precompile.AlreadyPrepared(g,total.Value)) {
                bool recorded = Precompile.HasRecipes(cache,console);
                if (Precompile.HasPreparedSet(recorded,found,scoped,total.Value)) {
                    Precompile.RecordAlreadyPrepared(g,scoped,total.Value);
                    if (WarmRetry.Enabled && total.Value == 0) g.prepCheckedWorldAt = Math.Max(g.prepCheckedWorldAt,checkedWorld);
                    notice = g.PartlyPrepared ? "warmupPartial" : "warmupDone";
                }
                else {
                    g.shaders = "never"; g.prepared = 0; notice = "warmupNothingYet"; kind = "info";
                    if (WarmRetry.Enabled) g.autoPrepare = false;
                }
            } else {
                int preparedBefore = g.prepared;
                warmBefore = scoped != null ? Math.Max(0,scoped.Total - total.Value) : 0;
                warmValue = new WarmupProgress { Total = total.Value }; warmStart = Now; warmClock = new WarmClock(); warmClock.Add(0,0); RefreshWarm();
                bool quiet = (Precompile.Intensity(prefs.warmMode) != "fast" || autoWarm == g || bgWarm == g) && warmThenPlay != g;
                int workers = WorkersFor(false,warmThenPlay == g);
                int crashes = 0;
                var result = await ObserveWarm<WarmupProgress,WarmupProgress>(ShowWarmProgress,
                    report => Precompile.Twice(() => Precompile.Run(game,effective,loc,night,hw,console,total.Value,report,() => warmSkip,log,graphicsFile,quiet,scoped != null ? scope : null,workers),
                    () => warmSkip,n => crashes = n,delegate {
                        if (attempt != null) Dispatcher.Invoke(new Action(delegate { attempt.UseRetry(); Persist(); }));
                    }));
                if (crashes > 0) Diagnostics.LauncherLog(home,"Preparation of " + g.Title + ": the engine ended with an error " + (crashes == 1 ? "once, started again" : "twice, left partial")
                    + " (" + warmValue.Done + " of " + warmValue.Total + ")");
                bool crashedTwice = result == null;
                if (result == null) result = Precompile.Crashed(warmValue,total.Value);
                double seconds = (Now - warmStart).TotalSeconds;
                if (result.Done >= 50 && seconds >= 20) {
                    double rate = result.Done / seconds;
                    prefs.warmRate = prefs.warmRate > 0 ? (prefs.warmRate + rate) / 2 : rate;
                    if (scoped != null && result.Done >= 1000 && seconds >= FirstPrep.LongSeconds) prefs.essentialRate = prefs.essentialRate > 0 ? (prefs.essentialRate + rate) / 2 : rate;
                    else if (scoped == null && result.Done >= FirstPrep.LongDone && seconds >= FirstPrep.LongSeconds) prefs.prepRate = prefs.prepRate > 0 ? (prefs.prepRate + rate) / 2 : rate;
                }
                bool whole = !crashedTwice && Precompile.Whole(result);
                bool partly = !crashedTwice && !whole && Precompile.Partial(result);
                int levelTotal = scoped != null ? scoped.Total : result.Listed;
                g.prepLast = PrepLast.Of(scoped != null ? "essential" : "all",whole ? "done" : partly ? "partial" : result.Skipped ? "paused" : "stopped",
                    total.Value,result,levelTotal > 0 ? levelTotal - total.Value : preparedBefore,seconds,console ?? prefs.console,DateTime.UtcNow);
                autoMade = result.Done;
                if (crashedTwice) {
                    if (autoWarm != g) { g.shaders = "needed"; g.prepPartial = false; g.waiting = 0; g.pipelines = total.Value; g.prepared = Math.Min(result.Done,total.Value); }
                    Persist();
                    throw new Problem("warmupCrashedTwice",Grouped(Math.Min(result.Done,total.Value)),Grouped(total.Value));
                }
                if (autoWarm == g && !whole && !partly) { Persist(); goto Done; }
                Precompile.Record(g,result);
                if (result.Done > 0) g.gamesSincePrep = 0;
                if (whole && scoped != null) {
                    if (WarmSnapshot.Enabled) { warmValue = result.Copy(); warmValue.Finishing = true; UpdateWarm(); }
                    int? rest = await Task.Run(() => Precompile.Check(game,effective,loc,night,hw,console,log,graphicsFile));
                    if (rest.HasValue) { g.fullLeft = rest.Value; g.fullChecked = true; }
                }
                notice = partly || g.PartlyPrepared ? "warmupPartial" : g.shaders == "ready" ? "warmupDone" : "warmupStopped";
                kind = g.shaders == "ready" && !partly ? "success" : "info";
            }
            Persist();
            Done:
            if (notice == "warmupDone") deferred = g.prepMissing;
            if (WarmSnapshot.Enabled && deferred > 0 && (notice == "completeDone" || notice == "warmupDone")) notice = "warmDeferredDone";
            bool yieldedToPlay = WarmSnapshot.Enabled && full && warmSkip && launchAfterWarm != null;
            if (WarmRetry.Enabled && (yieldedToPlay || (!warmSkip && LevelReady(g,full)))) {
                WarmRetry.Finish(g,full);
                Persist();
            }
        } catch (Exception ex) { failure = locale.Error(ex); }
        warmGame = null; warmChecking = false; warmFull = false;
        if (WarmSnapshot.Live && prepGuard != null) prepGuard.Stop();
        if (CliWarmEnded != null) { var ended = CliWarmEnded; CliWarmEnded = null; ended(g,failure); }
        Guard(delegate { DriverCacheAfterRun(g); });
        if (StoreClean.Enabled && g.shaders == "ready") Guard(OldCacheTidy);
        if (g.shaders == "ready" && g.autoPrepare) { g.autoPrepare = false; Guard(Persist); }
        bool background = bgWarm == g;
        bool forPlay = launchAfterWarm != null || closeAfterWarmup || (playAnyway && warmThenPlay == g);
        bool held = HoldAfter(failure != null,warmSkip,forPlay,warmEngine,LevelReady(g,WarmRetry.Enabled && full));
        if (held) bgHeld.Add(g);
        if (!background && held && Diagnostics.Enabled)
            Diagnostics.LauncherLog(home,"Preparation of " + g.Title + ": " + (failure != null ? "failed" : "paused by the player") + ", not taken up in the background until the next start"
                + " (" + g.prepared + " of " + g.pipelines + ")");
        if (!background && Diagnostics.Enabled)
            Diagnostics.LauncherLog(home,PrepStateLog.RunEnd(autoWarm == g ? "after the session" : "in the foreground",g.Title,full,
                failure != null ? "failed" : warmSkip ? "paused" : "ended",warmValue,PrepStateLog.Level(prefs),g));
        if (background) {
            bgWarm = null;
            if (finish != null) finish.Released(g,failure != null,warmSkip,held);
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Preparation in the background of " + g.Title + ": " + (failure != null ? "failed, " + failure
                : g.shaders == "ready" ? "done" : forPlay ? "paused for a game or the launcher's close, taken up again after it"
                : warmEngine ? "paused for another engine, taken up again once none runs" : "paused by the player until the next start")
                + " (" + g.prepared + " of " + g.pipelines + ")");
        }
        if (autoWarm == g) {
            autoWarm = null;
            if (failure != null && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Preparation after the session failed: " + failure);
            if (failure == null && autoMade > 0) Toast(T("warmAfterPlay",Grouped(autoMade)),g.Title,"success");
            autoMade = 0;
            if (launchAfterWarm != null) {
                var next = launchAfterWarm; var nextRun = launchAfterWarmRun; launchAfterWarm = null; launchAfterWarmRun = null;
                RefreshWarm(); LaunchAfterWarm(next,nextRun); return;
            }
            if (closeAfterPlay) { closeAfterPlay = false; Close(); return; }
            if (warmQueue.Count > 0 && !EngineBusy(NextWarm)) { var queued = warmQueue[0]; warmQueue.RemoveAt(0); RunWarmup(queued); }
            else if (!ResumeBackground()) RefreshWarm();
            return;
        }
        if (launchAfterWarm != null) {
            var other = launchAfterWarm; var otherRun = launchAfterWarmRun; launchAfterWarm = null; launchAfterWarmRun = null;
            if (warmThenPlay == g) warmThenPlay = null;
            playAnyway = false;
            RefreshWarm(); LaunchAfterWarm(other,otherRun); return;
        }
        bool skipped = playAnyway && warmThenPlay == g; playAnyway = false;
        bool fallback = full && failure != null && warmThenPlay == g && g.shaders == "ready";
        bool follows = !full && failure == null && !skipped && !warmSkip && warmThenPlay == g && CompleteWaited(g);
        if (failure != null) {
            if (!fallback) warmThenPlay = null;
            Toast(T("warmupFailedTitle"),g.Title + "\n" + failure,"error",Btn(T("logsFolder"),delegate { Reveal(home); },"Button","\uE838"));
        } else if (skipped) { }
        else if (follows) { }
        else if (background && notice == "warmupStopped") { }
        else if (notice == null) { }
        else if (notice == "warmDeferredDone") Toast(T(notice),g.Title + "\n" + T("prepWaitingWorld",Grouped(deferred)),"success");
        else if (notice == "completeDone") Toast(T("completeDone"),g.Title,"success");
        else if (notice == "warmupStopped") Toast(T("warmupStopped"),T("warmupPausedBody",g.Title,Grouped(Math.Max(0,g.pipelines - g.prepared))),"info");
        else if (notice == "warmupNothingYet") Toast(T("warmupNothingYetTitle"),T("prepLaunchOnce"),"info");
        else if (notice == "warmupPartial") Toast(T("warmupPartial"),g.Title + (LeftByPrep(g) != null ? "\n" + LeftByPrep(g) : ""),"info");
        else Toast(T(notice),g.Title,kind);
        if (!demo && !NoWindowsNotice && (!IsVisible || !IsActive || WindowState == WindowState.Minimized) && notice != null && !follows) {
            Action notify = delegate {
                TrayStart();
                if (tray != null && notice == "warmDeferredDone")
                    tray.ShowBalloonTip(8000,T(notice),g.Title + "\n" + T("prepWaitingWorld",Grouped(deferred)),System.Windows.Forms.ToolTipIcon.Info);
                else if (tray != null) tray.ShowBalloonTip(8000,T(notice == "warmupDone" ? "warmupDone" : notice == "completeDone" ? "completeDone" : notice == "warmupStopped" ? "warmupStopped" : notice == "warmupPartial" ? "warmupPartial" : "warmupNothingYetTitle"),g.Title,System.Windows.Forms.ToolTipIcon.Info);
            };
            if (WarmSnapshot.Live) Guard(notify); else notify();
        }
        if (closeAfterWarmup) { Close(); return; }
        bool ready = full ? !warmSkip : g.shaders == "ready";
        if (!PlayAfterWarm(warmThenPlay == g,ready,skipped,failure != null && !fallback)) { if (warmThenPlay == g) warmThenPlay = null; }
        if (follows) { RefreshWarm(); Guard(delegate { WaitComplete(g,false); }); return; }
        if (warmThenPlay == g) {
            warmThenPlay = null;
            RefreshWarm(); Guard(delegate { Launch(g,true); });
            return;
        }
        if (warmQueue.Count > 0 && !EngineBusy(NextWarm)) { var next = warmQueue[0]; warmQueue.RemoveAt(0); RunWarmup(next); }
        else if (!ResumeBackground()) RefreshWarm();
    }
    internal static bool PlayAfterWarm(bool asked,bool ready,bool skipped,bool failed) { return asked && !failed && (ready || skipped); }
    void SkipThenPlay(GameEntry g) {
        if (warmGame != g || warmThenPlay != g || warmSkip) return;
        playAnyway = true; warmSkip = true;
        Diagnostics.LauncherLog(home,"Preparation before playing skipped: " + g.Title + " starts now");
        RefreshWarm(); UpdateWarm();
    }
    void CancelThenPlay(GameEntry g) {
        if (warmThenPlay != g) return;
        warmThenPlay = null; playAnyway = false;
        if (warmGame == g && bgWarm == g) {
            Precompile.Calm();
            Diagnostics.LauncherLog(home,"Preparation before playing cancelled: " + g.Title + " not started, its preparation goes on in the background");
            RefreshWarm(); UpdateWarm();
            return;
        }
        if (warmGame == g) warmSkip = true; else warmQueue.Remove(g);
        Diagnostics.LauncherLog(home,"Preparation before playing cancelled: " + g.Title + " not started");
        RefreshWarm(); UpdateWarm();
    }
    StackPanel ThenPlayButtons(GameEntry g,double height,string skipStyle,string cancelStyle,out Button skip) {
        var row = new StackPanel { Orientation = Orientation.Horizontal };
        skip = Btn(T("skipThenPlay"),delegate { SkipThenPlay(g); },skipStyle,"\uE768");
        skip.IsEnabled = g == warmGame && !warmSkip;
        AutomationProperties.SetHelpText(skip,T("skipStutter")); skip.ToolTip = T("skipStutter");
        var cancel = Btn(T("cancel"),delegate { CancelThenPlay(g); },cancelStyle,"\uE711");
        cancel.IsEnabled = !(playAnyway && warmGame == g);
        foreach (var b in new[]{ skip, cancel }) { if (height > 0) b.MinHeight = height; b.Margin = new Thickness(row.Children.Count == 0 ? 0 : 10,0,0,0); row.Children.Add(b); }
        return row;
    }
    TextBlock SkipCost(bool onArt) {
        var cost = Text(T("skipStutter"),12.5,onArt ? P("OnArtMuted") : P("Muted")); cost.Margin = new Thickness(0,8,0,0);
        return cost;
    }
    void NextWarm() {
        if (working || warmGame != null || warmQueue.Count == 0 || EngineBusy(NextWarm)) { RefreshWarm(); return; }
        var next = warmQueue[0]; warmQueue.RemoveAt(0); RunWarmup(next);
    }
    void Stamp(GameEntry g,Hardware hw) {
        g.shaderBuild = BuildId == "unknown" ? null : BuildId;
        g.shaderCache = CacheKey;
        var gpu = hw == null ? null : hw.Preferred;
        g.shaderDriver = gpu == null ? null : gpu.driver;
    }
    string CacheKey { get { return build == null || String.IsNullOrEmpty(build.cache_digest) ? null : build.cache_digest; } }
    void CacheTidy() {
        if (demo || CacheKey == null) return;
        string cache = prefs.ActiveCache;
        try {
            if ((EnginePidsProbe != null ? EnginePidsProbe() : Product.EnginePids()).Any()) return;
            string recorded = CacheKeeper.Recorded(cache);
            string aside = CacheKeeper.Retire(cache,CacheKey,prefs.library.Any(g => g.shaderCache == CacheKey),DateTime.Now);
            if (aside != null && Diagnostics.Enabled)
                Diagnostics.LauncherLog(home,"Shader cache: made under " + (recorded ?? "an unrecorded key") + ", set aside for the key " + CacheKey + " (old" + "\\" + Path.GetFileName(aside) + ")");
            if (CacheKeeper.Restored != null && Diagnostics.Enabled)
                Diagnostics.LauncherLog(home,"Shader cache: the generation made under the key " + CacheKey + " taken back (old" + "\\" + Path.GetFileName(CacheKeeper.Restored) + ")");
        } catch (Exception e) {
            if (!(e is IOException || e is UnauthorizedAccessException || e is Problem)) throw;
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Shader cache: not set aside yet: " + e.Message);
        }
        if (StoreClean.Enabled) OldCacheTidy(); else DeleteOldCache(null);
    }
    bool oldCacheHeld;
    void OldCacheTidy() {
        if (demo) return;
        string cache = prefs.ActiveCache, updates = Updater.Root, install = Product.Base.TrimEnd('\\');
        if (oldCacheDeleting || !Directory.Exists(Path.Combine(cache,CacheKeeper.OldFolder))) return;
        bool prepared = CacheKey != null && prefs.library.Any(g => g.shaders == "ready" && g.shaderCache == CacheKey);
        oldCacheDeleting = true;
        var weighed = oldCacheWeighed = new TaskCompletionSource<long>();
        var worker = new System.Threading.Thread(() => {
            var said = new List<string>();
            try {
                var generations = CacheKeeper.Removable(cache,KeptVersion.CacheKeys(install));
                foreach (string earlier in generations.Skip(1)) {
                    long size = Files.Size(earlier);
                    Files.RemoveTree(earlier);
                    said.Add("Shader cache: an earlier generation deleted (old\\" + Path.GetFileName(earlier) + ", " + (size >> 20) + " MB)");
                }
                string last = generations.FirstOrDefault();
                long bytes = last == null ? 0 : Files.Size(last);
                long free = Requirements.FreeBytes(cache) ?? -1;
                bool due = last != null && CacheKeeper.Due(StoreClean.Updating(updates),prepared,CacheKeeper.SetAsideAt(last),DateTime.Now,free,bytes);
                oldCacheHeld = last != null && !due;
                weighed.TrySetResult(bytes);
                if (due) {
                    Files.RemoveTree(last);
                    said.Add("Shader cache: the previous generation deleted (old\\" + Path.GetFileName(last) + ", " + (bytes >> 20) + " MB)");
                } else if (last != null)
                    said.Add("Shader cache: the previous generation kept until this engine has prepared a game (old\\" + Path.GetFileName(last) + ", " + (bytes >> 20) + " MB)");
                string old = Path.Combine(cache,CacheKeeper.OldFolder);
                if (Directory.Exists(old) && !Directory.EnumerateFileSystemEntries(old).Any()) Directory.Delete(old);
            } catch (Exception e) { weighed.TrySetResult(0); said.Add("Shader cache: old shaders not deleted yet (" + e.GetType().Name + "): " + e.Message); }
            Dispatcher.BeginInvoke(new Action(() => {
                oldCacheDeleting = false;
                if (Diagnostics.Enabled) foreach (string line in said) Diagnostics.LauncherLog(home,line);
            }));
        }) { IsBackground = true, Priority = System.Threading.ThreadPriority.BelowNormal };
        worker.Start();
    }
    void StoreTidy() {
        if (demo || CliRun != null || !StoreClean.Enabled || !StoreClean.Automatic) return;
        var places = StoreClean.Places.Of(prefs,home);
        Func<bool> busy = () => (EnginePidsProbe != null ? EnginePidsProbe() : Product.EnginePids()).Any();
        var worker = new System.Threading.Thread(() => {
            try { StoreClean.Run(places,busy,DateTime.UtcNow,line => { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,line); }); }
            catch (Exception e) { if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Storage: not cleaned (" + e.GetType().Name + "): " + e.Message); }
        }) { IsBackground = true, Priority = System.Threading.ThreadPriority.Lowest };
        worker.Start();
    }
    bool oldCacheDeleting;
    TaskCompletionSource<long> oldCacheWeighed;
    void DeleteOldCache(Action done) {
        string cache = prefs.ActiveCache;
        if (oldCacheDeleting || !Directory.Exists(Path.Combine(cache,CacheKeeper.OldFolder))) { if (done != null) done(); return; }
        oldCacheDeleting = true;
        var weighed = oldCacheWeighed = new TaskCompletionSource<long>();
        var worker = new System.Threading.Thread(() => {
            string said;
            try {
                long bytes = CacheKeeper.OldSize(cache);
                weighed.TrySetResult(bytes);
                CacheKeeper.DeleteOld(cache);
                said = "Shader cache: old shaders deleted (" + (bytes >> 20) + " MB)";
            } catch (Exception e) { weighed.TrySetResult(0); said = "Shader cache: old shaders not deleted yet (" + e.GetType().Name + "): " + e.Message; }
            Dispatcher.BeginInvoke(new Action(() => {
                oldCacheDeleting = false;
                if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,said);
                if (done != null) Guard(done);
            }));
        }) { IsBackground = true, Priority = System.Threading.ThreadPriority.BelowNormal };
        worker.Start();
    }
    internal static bool EngineOutdated(string preparedCache,string preparedBuild,string cacheNow,string buildNow) {
        if (cacheNow != null) return preparedCache != null && preparedCache != cacheNow;
        return preparedBuild != null && buildNow != "unknown" && preparedBuild != buildNow;
    }
    List<GameEntry> Outdated(Hardware hw) {
        var gpu = hw == null ? null : hw.Preferred;
        var found = new List<GameEntry>();
        bool adopted = false;
        foreach (var g in prefs.library) {
            if (g.shaders != "ready") continue;
            if (g.shaderCache == null && CacheKey != null) { g.shaderCache = CacheKey; adopted = true; }
            bool engine = EngineOutdated(g.shaderCache,g.shaderBuild,CacheKey,BuildId);
            bool driver = g.shaderDriver != null && gpu != null && gpu.driver != null && g.shaderDriver != gpu.driver;
            if (!engine && !driver) continue;
            g.shaders = "needed"; g.prepared = 0; g.fullChecked = false; found.Add(g);
            g.staleBy = engine ? "engine" : "driver";
        }
        if (adopted && found.Count == 0 && !demo) Guard(Persist);
        return found;
    }
    void ReportOutdated(List<GameEntry> games,bool driver,List<GameEntry> auto = null) {
        int mine = auto == null ? 0 : auto.Count;
        if (games.Count == 0 && mine == 0) return;
        Border notice = null;
        Button prepare = null, follow = null;
        string line = T(driver ? "shadersStaleDriver" : "shadersStaleEngine");
        if (mine > 0) {
            line += " " + T("shadersAgainAuto",mine);
            follow = Btn(T("prepFollow"),delegate { Go("warmup"); if (notice != null) Dismiss(notice); },"Button","");
        }
        if (games.Count > 0) {
            line += " " + T("shadersAgainYou",games.Count);
            prepare = Btn(T("warmUp"),delegate { PrepareAgain(games); if (notice != null) Dismiss(notice); },"Primary","\uE945");
        }
        outdatedTitle = T(driver ? "driverUpdatedTitle" : "engineUpdatedTitle"); outdatedLine = line;
        var space = Text("",12.5,P("Faint")); space.TextWrapping = TextWrapping.Wrap; space.Visibility = Visibility.Collapsed;
        notice = Toast(outdatedTitle,line,"update",prepare ?? follow,true,prepare != null ? follow : null,space);
        outdatedPrepare = prepare; outdatedFollow = follow;
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,outdatedTitle + ": " + line);
        SayStaleSpace(space,!driver);
    }
    const string PrepNoticeSwitch = "KELVAROQ_PREP_UPDATE_NOTICE";
    internal static bool PrepUpdateNotice {
        get { return Environment.GetEnvironmentVariable(PrepNoticeSwitch) != "0" && !EngineSwitches.OffForLauncher(PrepNoticeSwitch,Engine.Folder); }
    }
    bool StalePending(GameEntry g) {
        return g.staleBy != null && (g.shaders != "ready" || g == warmGame || (CompleteChosen && (!g.fullChecked || g.fullLeft > 0)));
    }
    internal List<string> PrepUpdateLines() {
        var lines = new List<string>();
        bool settled = false;
        foreach (var g in prefs.library) {
            if (g.staleBy == null) continue;
            if (!StalePending(g)) { g.staleBy = null; settled = true; continue; }
            if (!PrepUpdateNotice) continue;
            string words = T(g.staleBy == "driver" ? "shadersStaleDriver" : "shadersStaleEngine");
            if (!lines.Contains(words)) lines.Add(words);
        }
        if (settled && !demo) Guard(Persist);
        return lines;
    }
    internal Button outdatedPrepare, outdatedFollow;
    internal string outdatedTitle, outdatedLine, outdatedSpace;
    async void SayStaleSpace(TextBlock into,bool engine) {
        outdatedSpace = null;
        string cache = prefs.ActiveCache, local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        var weighed = engine ? oldCacheWeighed : null;
        Func<string> measure = () => demo ? StaleSpace.Line(locale,Size,"D:",412L << 30,"C:",38L << 30,0)
            : StaleSpace.Line(locale,Size,StaleSpace.Root(cache),Requirements.FreeBytes(cache),StaleSpace.Root(local),Requirements.FreeBytes(local),
                weighed == null ? 0 : weighed.Task.Result,weighed != null && oldCacheHeld);
        string said;
        try { said = demo || Motion.Still ? measure() : await Task.Run(measure); }
        catch (Exception e) { if (e is OutOfMemoryException) throw; if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Disk space for the notice not measured: " + e.Message); return; }
        outdatedSpace = said;
        if (said == null) return;
        into.Text = said; into.Visibility = Visibility.Visible;
    }
    void PrepareAgain(List<GameEntry> games) {
        foreach (var g in games.Where(x => prefs.library.Contains(x) && x.shaders != "ready")) StartWarmup(g);
        Go("warmup");
    }
    void RefreshWarm() {
        if (working || stage == null) return;
        if (page == "warmup" || page == "details" || page == "library") RenderPage(false);
        if (layout != null) { layout.Children.RemoveAt(0); layout.Children.Insert(0,Rail()); }
    }
    void UpdateWarm() {
        if (navWarmBadge != null) navWarmBadge.Text = WarmPercent();
        if (prepPercent != null) prepPercent.Text = WarmPercent();
        if (prepFill != null) Motion.To(prepFill,ScaleTransform.ScaleXProperty,WarmFraction(),400);
        if (warmRow == null) return;
        double fraction = WarmFraction();
        Motion.To(warmRow.Fill,ScaleTransform.ScaleXProperty,fraction,400);
        warmRow.Step.Text = WarmActivity(warmGame);
        warmRow.Percent.Text = WarmPercent();
        warmRow.Count.Text = WarmCount();
        warmRow.Eta.Text = WarmEta();
        if (warmRow.Threads != null) warmRow.Threads.Text = WarmThreads();
        if (warmSkip) {
            warmRow.Skip.IsEnabled = false;
            if (warmRow.Play != null) warmRow.Play.IsEnabled = false;
        }
    }

    FrameworkElement WarmupPage() {
        var body = Page();
        var head = new DockPanel { LastChildFill = true };
        var all = Btn(T("warmAll"),delegate { WarmAll(false); },"Primary","\uE945");
        all.IsEnabled = (demo || Precompile.Available) && !working && (prefs.library.Any(x => x.shaders != "ready" && x != warmGame && !warmQueue.Contains(x))
            || (CompleteChosen && prefs.library.Any(x => x != warmGame && (CompleteDue(x) || (x.shaders == "ready" && !x.fullWanted)))));
        WhilePlaying(all);
        var launch = new StackPanel { VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(20,6,0,0) };
        var level = (FrameworkElement)LevelChoice(); level.HorizontalAlignment = HorizontalAlignment.Right; launch.Children.Add(level);
        launch.Children.Add(WarmModeLine());
        all.HorizontalAlignment = HorizontalAlignment.Right; all.Margin = new Thickness(0,10,0,0); launch.Children.Add(all);
        DockPanel.SetDock(launch,Dock.Right); head.Children.Add(launch);
        var titles = new StackPanel(); head.Children.Add(titles);
        string essentialTime = EssentialTime(), completeTime = FirstPrepTime();
        PageTitle(titles,T("warmup"),essentialTime != null ? T("warmupIntro",essentialTime) : T("warmupIntroPlain"));
        titles.Children.RemoveAt(titles.Children.Count - 1);
        var scope = Hints.Mark(Text(completeTime != null ? T("warmupScope",completeTime) : T("warmupScopePlain"),14,P("Muted"))); scope.Margin = new Thickness(0,4,0,0); scope.MaxWidth = 720;
        scope.HorizontalAlignment = HorizontalAlignment.Left; titles.Children.Add(scope);
        body.Children.Add(head);
        foreach (string words in PrepUpdateLines()) body.Children.Add(Callout(words));

        int partial = prefs.library.Count(g => CountedState(g) == "partial");
        var counts = new System.Windows.Controls.Primitives.UniformGrid { Rows = 1, Columns = partial > 0 ? 4 : 3, Margin = new Thickness(-8,24,-8,24) };
        counts.Children.Add(Stat("\uE73E",T("shadersReady"),Grouped(prefs.library.Count(g => CountedState(g) == "ready")),ShaderBrush("ready")));
        if (partial > 0) counts.Children.Add(Stat("\uE7BA",T("shadersPartial"),Grouped(partial),P("Amber")));
        counts.Children.Add(Stat("\uE7BA",T("warmupNeeded"),Grouped(prefs.library.Count(g => CountedState(g) == "needed")),ShaderBrush("needed")));
        counts.Children.Add(Stat("\uE9CE",T("neverWarmed"),Grouped(prefs.library.Count(g => g.shaders == "never")),ShaderBrush("never")));
        body.Children.Add(counts);

        if (!demo && !Precompile.Available) {
            var note = Card(body,T("warmupUnavailableTitle"),T("warmupUnavailable"));
            note.Children.Clear();
        }
        if (prefs.library.Count == 0) {
            var empty = Card(body,T("emptyTitle"),T("emptyHint"));
            Add(Actions(empty,4),Btn(T("chooseFolder"),AddGamesDialog,"Primary","\uE8B7"));
            return Scroll(body);
        }
        var card = Card(body,T("games"),null);
        var rows = new Columns { MinColumn = 780, Gap = 36 };
        card.Children.Add(rows);
        var order = prefs.library.OrderBy(g => g == warmGame ? 0 : warmQueue.Contains(g) ? 1 + warmQueue.IndexOf(g) : 1000)
            .ThenBy(g => g.shaders == "ready" ? 1 : 0).ThenByDescending(g => g.lastPlayed).ThenBy(g => g.Title,StringComparer.Create(locale.Culture,true));
        foreach (var g in order) WarmLine(rows,g);
        var foot = Text(T("warmupFooter"),13,P("Faint")); foot.Margin = new Thickness(4,0,0,0);
        body.Children.Add(foot);
        return Scroll(body);
    }
    string CountedState(GameEntry g) { return g == warmGame && !warmFull && g.shaders == "ready" ? "needed" : g.PartlyPrepared ? "partial" : g.shaders; }
    void WarmLine(Panel rows,GameEntry g) {
        bool active = g == warmGame, queued = warmQueue.Contains(g);
        var line = new Border { BorderBrush = P("Edge"), BorderThickness = new Thickness(0,0,0,1), Tag = active || prefs.library.Count == 1 ? null : Columns.Card };
        var grid = new Grid { Margin = new Thickness(0,14,0,14) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(136) });
        grid.ColumnDefinitions.Add(new ColumnDefinition());
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var thumb = new Grid { Width = 120, Height = 68, HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center };
        var cover = CoverHost(g,"thumb"); thumb.Children.Add(cover); thumb.ClipToBounds = true;
        thumb.Children.Add(new Border { BorderBrush = P("Edge"), BorderThickness = new Thickness(1) });
        grid.Children.Add(thumb);
        var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center }; Grid.SetColumn(info,1);
        info.Children.Add(Line(g.Title,15,P("Ink"),600));
        var state = new DockPanel { Margin = new Thickness(0,6,0,0) };
        var words = Text("",12.5,P("Muted"),500); words.Margin = new Thickness(7,0,0,0); words.VerticalAlignment = VerticalAlignment.Top;
        FrameworkElement mark;
        Run step = null;
        if (active) {
            mark = Dot(P("AccentLine")); Motion.Pulse(mark);
            step = new Run(WarmActivity(g)) { Foreground = P("AccentLine"), FontWeight = FontWeight.FromOpenTypeWeight(600) };
            words.Inlines.Add(step);
            if (g == warmThenPlay) words.Inlines.Add(new Run("  ·  " + T(playAnyway ? "startingNow" : "thenPlay")));
        } else if (queued) {
            double size = Tokens.Number("shape.dot.size");
            mark = new Border { Width = size, Height = size, BorderBrush = P("Faint"), BorderThickness = new Thickness(Tokens.Number("shape.edgeWidth")), VerticalAlignment = VerticalAlignment.Center };
            words.Text = T("queued");
        } else {
            mark = Dot(ShaderBrush(g));
            string detail = Outstanding(g);
            detail = ShaderLabel(g) + (detail != null ? "  ·  " + detail : g.pipelines > 0 ? "  ·  " + T("pipelineCount",Grouped(g.pipelines)) : "");
            string left = LeftByPrep(g);
            if (left != null) detail += "  ·  " + left;
            string complete = CompleteLine(g);
            if (complete != null) detail += "  ·  " + complete;
            else { string found = Discovered(g); if (found != null) detail += "  ·  " + found; }
            words.Text = detail;
            bool fullDue = CompleteDue(g);
            if ((g.shaders != "ready" || fullDue) && WarmRetry.Blocked(g,fullDue,Product.Version)) {
                words.Text += Environment.NewLine + T("warmRetryHeld");
                words.TextWrapping = TextWrapping.Wrap;
            }
        }
        var markLine = new Grid { Height = Math.Ceiling(TextFace.LineSpacing * 12.5), VerticalAlignment = VerticalAlignment.Top };
        markLine.Children.Add(mark);
        DockPanel.SetDock(markLine,Dock.Left); state.Children.Add(markLine); state.Children.Add(words);
        info.Children.Add(state);
        Exception copy = active || queued ? null : CopyIssue(g);
        if (copy != null) {
            var why = Text(locale.Error(copy),12.5,P("Amber"));
            why.Margin = new Thickness(0,6,0,0); why.TextWrapping = TextWrapping.Wrap; info.Children.Add(why);
        }
        string first = active || queued || g.shaders == "ready" || copy != null ? null : FirstStateOf(g);
        if (first == "beforeGame" || first == "launchOnce") {
            var why = Text(T(first == "beforeGame" ? "prepBeforeFirst" : "prepLaunchOnce"),12.5,first == "launchOnce" ? P("Amber") : P("Faint"));
            why.Margin = new Thickness(0,6,0,0); why.TextWrapping = TextWrapping.Wrap; info.Children.Add(why);
        }
        if (active) {
            ScaleTransform fill;
            info.Children.Add(Progress(WarmFraction(),out fill,8,new Thickness(0,12,0,8)));
            var numbers = new DockPanel();
            var eta = Text(WarmEta(),12.5,P("Muted")); eta.TextAlignment = TextAlignment.Right; eta.VerticalAlignment = VerticalAlignment.Top;
            eta.Margin = new Thickness(16,0,0,0); DockPanel.SetDock(eta,Dock.Right); numbers.Children.Add(eta);
            var percent = new Run(WarmPercent()) { FontSize = 13, Foreground = P("AccentLine"), FontWeight = FontWeight.FromOpenTypeWeight(700) };
            var said = Text("",12.5,P("Muted")); said.VerticalAlignment = VerticalAlignment.Center;
            said.Inlines.Add(percent);
            var left = new StackPanel { Orientation = Orientation.Horizontal };
            left.Children.Add(said);
            var toggle = Btn(T("details"),delegate { warmDetails = !warmDetails; RefreshWarm(); },"Ghost",warmDetails ? "\uE70E" : "\uE70D");
            toggle.MinHeight = 26; toggle.Padding = new Thickness(8,0,8,0); toggle.FontSize = 12.5; toggle.Margin = new Thickness(10,-4,0,-4);
            AutomationProperties.SetHelpText(toggle,T("warmDetailsHint"));
            left.Children.Add(toggle);
            numbers.Children.Add(left);
            info.Children.Add(numbers);
            var count = new Run(WarmCount());
            var threads = new Run(WarmThreads());
            var more = Text("",12.5,P("Faint")); more.Margin = new Thickness(0,6,0,0); more.TextWrapping = TextWrapping.Wrap;
            if (WarmSnapshot.Live && !warmChecking) {
                var totals = Text("",12.5,P("Muted"));
                totals.TextWrapping = TextWrapping.Wrap;
                totals.Inlines.Add(count);
                info.Children.Add(totals);
            } else more.Inlines.Add(count);
            more.Inlines.Add(threads);
            string found = warmChecking || warmReading ? null : Discovered(g);
            if (found != null) more.Inlines.Add(new Run("  ·  " + found));
            more.Visibility = warmDetails ? Visibility.Visible : Visibility.Collapsed;
            info.Children.Add(more);
            warmRow = new WarmRow { Step = step, Fill = fill, Percent = percent, Count = count, Threads = threads, Eta = eta };
        }
        grid.Children.Add(info);
        var action = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(24,0,0,0) };
        Grid.SetColumn(action,2);
        if (active && g == warmThenPlay) {
            Button skip;
            var ways = new StackPanel();
            ways.Children.Add(ThenPlayButtons(g,0,"Button","Ghost",out skip));
            ways.Children.Add(SkipCost(false));
            action.Children.Add(ways);
            warmRow.Skip = skip;
        } else if (active) {
            var skip = Btn(T("pause"),delegate { warmSkip = true; UpdateWarm(); },"Button","\uE769");
            skip.IsEnabled = !warmSkip;
            AutomationProperties.SetHelpText(skip,T("pauseHint"));
            skip.ToolTip = T("pauseHint");
            if (WarmSnapshot.Enabled && warmFull && WarmGivesWay) {
                var play = Btn(T("play"),delegate { Launch(g); },"Primary","\uE768");
                play.IsEnabled = !warmSkip;
                play.Margin = new Thickness(0,0,8,0);
                action.Children.Add(play);
                warmRow.Play = play;
            }
            action.Children.Add(skip);
            warmRow.Skip = skip;
            bool labelled = TrayLabel;
            var away = Btn(labelled ? T("warmTrayAction") : "",delegate { TrayStart(); Hide(); },"Button",TrayGlyph);
            away.Padding = new Thickness(12,0,12,0);
            away.ToolTip = T("warmToTrayTip");
            AutomationProperties.SetName(away,T("warmToTray"));
            AutomationProperties.SetHelpText(away,T("warmToTrayTip"));
            if (labelled) {
                var buttons = action;
                action = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Margin = buttons.Margin };
                Grid.SetColumn(action,2);
                buttons.Margin = new Thickness(0);
                action.Children.Add(buttons);
                away.Margin = new Thickness(0,6,0,0);
            } else away.Margin = new Thickness(8,0,0,0);
            action.Children.Add(away);
        } else if (queued) {
            var cancel = Btn(T("cancel"),delegate { warmQueue.Remove(g); if (warmThenPlay == g) warmThenPlay = null; RefreshWarm(); },"Ghost","\uE711");
            cancel.Padding = new Thickness(16,0,16,0);
            action.Children.Add(cancel);
        } else {
            string label = g.shaders == "ready" ? "warmAgain" : g.shaders == "needed" && g.prepared > 0 ? "resume" : "warmUp";
            var warm = Btn(T(label),delegate { StartWarmup(g); },"Button",label == "resume" ? "\uE768" : "\uE945");
            warm.Padding = new Thickness(16,0,16,0);
            warm.IsEnabled = (demo || Precompile.Available) && !working && FirstStateOf(g) != "launchOnce";
            if (CompleteDue(g) && WarmRetry.Blocked(g,true,Product.Version)) {
                label = "resume";
                warm = Btn(T(label),delegate { StartComplete(g); },"Button",GlyphOf(0xE768));
                warm.IsEnabled = (demo || Precompile.Available) && !working;
            } else if (g.WorldSincePrep) {
                warm = Btn(T("warmAgain"),delegate { StartWarmup(g); },"Primary","\uE945");
                warm.Padding = new Thickness(16,0,16,0); warm.ToolTip = T("prepWorldReached",Grouped(g.prepMissing));
                AutomationProperties.SetHelpText(warm,T("prepWorldReached",Grouped(g.prepMissing)));
                warm.IsEnabled = (demo || Precompile.Available) && !working;
            }
            else if (g.shaders == "ready" && g.fullLeft > 0 && !g.fullWanted) {
                warm = Btn(T("prepareComplete"),delegate { StartComplete(g); },"Button",GlyphOf(0xE945));
                warm.Padding = new Thickness(16,0,16,0); warm.ToolTip = T("prepareCompleteHint");
                AutomationProperties.SetHelpText(warm,T("prepareCompleteHint"));
                warm.IsEnabled = (demo || Precompile.Available) && !working;
            }
            WhilePlaying(warm);
            AutomationProperties.SetName(warm,T(label) + " " + g.Title);
            if (copy != null) warm = CopyChoice(g);
            action.Children.Add(warm);
        }
        grid.Children.Add(action);
        line.Child = grid; rows.Children.Add(line);
    }

    string FirstStateOf(GameEntry g) {
        if (demo) return g.shaders == "never" ? "beforeGame" : "recorded";
        return Precompile.FirstState(Precompile.HasRecipes(prefs.ActiveCache,g.console),Precompile.ManifestIn(Engine.Folder,g.console) != null,g.manifestRefused);
    }
    internal static void WarmStepsChecks(string home) {
        UiContext();
        bool still = Motion.Still; Motion.Still = true;
        try {
            Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("warmSteps: " + what); };
            double last = 0;
            Action<double,string> step = (f,what) => { need(f >= last - 1e-9 && f >= 0 && f <= 1,what + ": " + f + " after " + last); last = f; };
            foreach (int read in new[]{0,10000,30000,59000,60000,90000}) step(WarmFraction(true,true,read,false,0,0),"reading " + read);
            need(last < ReadShare,"the reading's part full before it ends");
            step(WarmFraction(false,true,0,true,0,0),"counting");
            foreach (int done in new[]{0,1,500,3000,6977}) step(WarmFraction(false,true,0,false,done,6977),"compiling " + done);
            need(Math.Abs(last - 1) < 1e-9,"the end not full: " + last);
            need(WarmFraction(false,false,0,false,0,6977) == 0 && WarmFraction(false,false,0,false,6977,6977) == 1,"a run without reading: the compiling alone");
            var p = new Preferences { onboarded = true, language = "en" };
            var shell = new Shell(home,p,true);
            Demo.Fill(p);
            var g = p.library[0];
            shell.warmGame = g; shell.warmHadRead = true; shell.warmReading = true; shell.warmRead = 26000; shell.warmChecking = false;
            shell.warmBegan = shell.warmStart = Demo.Clock.AddSeconds(-12);
            need(shell.WarmStep() == shell.T("warmStep",1,2,shell.T("readingShaders")),"reading: " + shell.WarmStep());
            need(shell.WarmEta().Contains(shell.T("elapsed",shell.Duration(12))),"reading: " + shell.WarmEta());
            double reading = shell.WarmFraction();
            shell.warmReading = false; shell.warmBegan = Demo.Clock.AddSeconds(-16); shell.warmStart = Demo.Clock.AddSeconds(-4);
            shell.warmValue = new WarmupProgress { Done = 10, Total = 6977 };
            need(shell.WarmStep() == shell.T("warmStep",2,2,shell.T("warmCompiling")),"compiling: " + shell.WarmStep());
            need(shell.WarmEta().Contains(shell.T("elapsed",shell.Duration(16))),"compiling: the time from the run's start, not the step's: " + shell.WarmEta());
            need(shell.WarmFraction() >= reading,"the bar went back when the compiling began");
            need(shell.WarmPercent() == shell.WarmFraction().ToString("P0",shell.locale.Culture),"the percent is not the bar's: " + shell.WarmPercent());
            Func<List<Border>> lines = () => {
                var size = new Size(1440,900);
                shell.page = "warmup"; shell.view = size; shell.Draw();
                for (int pass = 0; pass < 2; pass++) { shell.root.Measure(size); shell.root.Arrange(new Rect(size)); shell.root.UpdateLayout(); }
                var columns = Below<Columns>(shell.root).FirstOrDefault();
                return columns == null ? new List<Border>() : columns.Children.OfType<Border>().ToList();
            };
            var all = lines();
            need(all.Count == p.library.Count && all[0].Tag == null && all.Skip(1).All(x => (x.Tag as string) == Columns.Card),"the line at work not across the card, or the others not in the columns");
            shell.warmGame = null; p.library.RemoveRange(1,p.library.Count - 1);
            all = lines();
            need(all.Count == 1 && all[0].Tag == null,"a library of one: its line not across the card");
        } finally { Motion.Still = still; }
        Console.WriteLine("warmSteps: one bar for reading and compiling, never back; the steps named; the time from the run's start; the line at work and a lone line across the card");
    }

    bool PlayGate(GameEntry g) {
        if (!g.preload || !Product.PreloadAllowed || !(demo || Precompile.Available)) {
            PlayLog(g,"starts without the preparation's gate: " + (!g.preload ? "its shader preload is off"
                : !Product.PreloadAllowed ? "the preparation is off (KELVAROQ_PIPELINE_PRECOMPILE=0)" : "the engine's precompile unavailable"));
            return false;
        }
        if (g.shaders == "never" && !demo && Precompile.FirstReading(prefs.ActiveCache,g.console)) {
            PlayLog(g,"a first launch, its shaders read first");
            warmThenPlay = g;
            if (warmGame == null) StartWarmup(g); else { warmQueue.Remove(g); warmQueue.Insert(0,g); RefreshWarm(); }
            Go("warmup");
            return true;
        }
        bool restart = relaunchGame == g && relaunchAt.HasValue && DateTime.UtcNow - relaunchAt.Value < SessionEnd.RelaunchWithin;
        if (!restart && CompleteWaited(g)) { WaitComplete(g,true); return true; }
        if (g.shaders != "needed") { PlayLog(g,"starts without waiting for Complete: " + PrepStateLog.NotWaited(CompleteChosen,g,restart)); return false; }
        PlayLog(g,"shaders not ready, the gate shown");
        ShowGate(g);
        return true;
    }
    void GateChoice(GameEntry g,string choice) { PlayLog(g,"the gate: " + choice); }
    void ShowGate(GameEntry g) {
        var shade = new Grid { Background = P("Shade") };
        var card = new Grid { Width = 500, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
        var face = DialogFace(card,new Thickness(28,26,28,24));
        var stack = new StackPanel();
        var badge = new Border { Width = 44, Height = 44, Background = P("AmberSoft"), HorizontalAlignment = HorizontalAlignment.Left,
            Child = Glyph("\uE945",18,P("Amber")) };
        ((TextBlock)badge.Child).HorizontalAlignment = HorizontalAlignment.Center;
        stack.Children.Add(badge);
        var title = Heading(T("gateTitle",g.Title),21,P("Ink")); title.Margin = new Thickness(0,16,0,8); stack.Children.Add(title);
        string work = Outstanding(g) ?? T("warmupNeeded");
        var what = Text(work,13.5,P("AccentLine"),600); what.Margin = new Thickness(0,0,0,8); stack.Children.Add(what);
        stack.Children.Add(Text(T("gateBody"),14,P("Muted")));
        var actions = new WrapPanel { Margin = new Thickness(0,22,0,0) };
        Action close = delegate { overlay.Children.Remove(shade); };
        var prepare = Btn(T("prepareThenPlay"),delegate {
            GateChoice(g,"prepare, then play");
            close(); warmThenPlay = g;
            if (warmGame == g) Precompile.Hurry(WorkersFor(false,true));
            if (warmGame != null) { warmQueue.Remove(g); warmQueue.Insert(0,g); RefreshWarm(); } else StartWarmup(g);
            Go("warmup");
        },"Primary","\uE945");
        var now = Btn(T("playNow"),delegate { GateChoice(g,"play now"); close(); Launch(g,true); },"Button","\uE768");
        var cancel = Btn(T("cancel"),delegate { GateChoice(g,"cancelled"); close(); },"Ghost");
        foreach (var b in new[]{prepare,now,cancel}) { b.Margin = new Thickness(0,0,10,0); b.MinHeight = 40; actions.Children.Add(b); }
        stack.Children.Add(actions);
        card.Children.Add(face); FitDialog(card,face,stack,actions);
        shade.Children.Add(card);
        shade.MouseDown += (s,e) => { if (e.OriginalSource == shade) close(); };
        overlay.Children.Add(shade);
        Motion.Enter(card,14);
        prepare.Focus();
    }
}

internal static class ThenPlayChecks {
    internal static void Run() {
        var table = new[]{
            Tuple.Create(true,true,false,false,true),
            Tuple.Create(true,false,true,false,true),
            Tuple.Create(true,true,true,false,true),
            Tuple.Create(true,false,false,false,false),
            Tuple.Create(true,false,true,true,false),
            Tuple.Create(true,true,false,true,false),
            Tuple.Create(false,true,false,false,false),
            Tuple.Create(false,false,true,false,false) };
        foreach (var row in table)
            if (Shell.PlayAfterWarm(row.Item1,row.Item2,row.Item3,row.Item4) != row.Item5)
                throw new InvalidOperationException("thenPlay: asked " + row.Item1 + ", ready " + row.Item2 + ", skipped " + row.Item3 + ", failed " + row.Item4);
        Console.WriteLine("thenPlay: " + table.Length + " cases");
    }
}

internal static class AfterSession {
    internal enum Step { Wait, Run, Played, GiveUp }
    internal static readonly TimeSpan Every = TimeSpan.FromSeconds(10);
    internal static readonly TimeSpan Longest = TimeSpan.FromHours(12);
    internal static Step Next(EngineState engines,bool playing,TimeSpan waited) {
        if (playing) return Step.Played;
        if (engines != EngineState.Live) return Step.Run;
        return waited >= Longest ? Step.GiveUp : Step.Wait;
    }
}

internal static class AfterSessionChecks {
    internal static void Run() {
        var cases = new[]{
            Tuple.Create(EngineState.Live,false,TimeSpan.FromSeconds(10),AfterSession.Step.Wait,"a live engine: wait"),
            Tuple.Create(EngineState.None,false,TimeSpan.FromMinutes(3),AfterSession.Step.Run,"no engine any more: run"),
            Tuple.Create(EngineState.Ending,false,TimeSpan.FromMinutes(3),AfterSession.Step.Run,"an ending engine: run (the preparation waits for it)"),
            Tuple.Create(EngineState.Live,true,TimeSpan.FromMinutes(3),AfterSession.Step.Played,"a game started meanwhile"),
            Tuple.Create(EngineState.None,true,TimeSpan.FromMinutes(3),AfterSession.Step.Played,"a game started, its engine gone"),
            Tuple.Create(EngineState.Live,false,TimeSpan.FromHours(12),AfterSession.Step.GiveUp,"12 h of a live engine: given up") };
        foreach (var c in cases)
            if (AfterSession.Next(c.Item1,c.Item2,c.Item3) != c.Item4)
                throw new InvalidOperationException("afterSession: " + c.Item5 + ": " + AfterSession.Next(c.Item1,c.Item2,c.Item3));
        Console.WriteLine("afterSession: " + cases.Length + " cases");
    }
}
}
