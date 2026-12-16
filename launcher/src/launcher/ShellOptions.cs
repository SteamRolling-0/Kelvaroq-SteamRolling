// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class Shell {
    readonly HashSet<string> pendingNext = new HashSet<string>();
    readonly HashSet<string> fileNext = new HashSet<string>();
    bool NextPending(string caption) { return pendingNext.Contains(caption) || fileNext.Contains(caption); }
    readonly Dictionary<string,Border> nextTags = new Dictionary<string,Border>();
    void ClearPendingNext() { pendingNext.Clear(); fileNext.Clear(); launchedNext = null; }
    internal const string RowTag = "row", KickerTag = "kicker";
    Border Separator() { return new Border { Height = 1, Background = P("Edge"), Margin = new Thickness(0,2,0,2) }; }
    static bool AfterKicker(Panel card) {
        var last = card.Children.Count == 0 ? null : card.Children[card.Children.Count - 1] as FrameworkElement;
        return last != null && (last.Tag as string) == KickerTag;
    }
    TextBlock Kicker(Panel card,string text,bool accent = false) {
        if (card.Children.Count > 0) card.Children.Add(Separator());
        var kicker = new TextBlock { Text = (text ?? "").ToUpper(locale.Culture), FontFamily = Mono, FontSize = 11, Foreground = P(accent ? "AccentLine" : "Faint"),
            Margin = new Thickness(0,18,0,4), Tag = KickerTag, TextWrapping = TextWrapping.Wrap };
        card.Children.Add(kicker);
        return kicker;
    }
    FrameworkElement Opt(Panel card,string caption,string when,string detail,UIElement action = null,UIElement below = null,string flag = null,string reco = null) {
        bool differs = RecoDiffers(reco);
        var head = new StackPanel { Orientation = Orientation.Horizontal };
        if (differs) {
            var mark = Dot(P("Amber")); mark.Margin = new Thickness(0,0,8,0); mark.VerticalAlignment = VerticalAlignment.Center;
            head.Children.Add(mark);
        }
        var name = Text(caption,14,P("Ink"),600); name.TextWrapping = TextWrapping.NoWrap;
        head.Children.Add(name);
        Border nextBadge = null;
        if (when == "next") {
            var clock = Glyph(Icons.Of("timer"),13,P("Faint")); clock.Margin = new Thickness(8,0,0,0); clock.VerticalAlignment = VerticalAlignment.Center;
            clock.ToolTip = T("whenNext"); clock.Background = System.Windows.Media.Brushes.Transparent;
            head.Children.Add(clock);
            nextBadge = Badge(T("whenNext"),P("AmberSoft"),P("Amber"));
            nextBadge.Margin = new Thickness(8,0,0,0);
            if (!(playing && NextPending(caption))) nextBadge.Visibility = Visibility.Collapsed;
            head.Children.Add(nextBadge);
            nextTags[caption] = nextBadge;
        }
        if (!String.IsNullOrEmpty(flag)) { var tag = Badge(flag,P("AmberSoft"),P("Ink")); tag.Margin = new Thickness(8,0,0,0); head.Children.Add(tag); }
        if (card.Children.Count > 0 && !AfterKicker(card)) card.Children.Add(Separator());
        var row = new OptRow { Margin = new Thickness(0,12,0,12), Tag = RowTag, Head = head };
        var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        text.Children.Add(head);
        if (!String.IsNullOrEmpty(detail)) { var d = Hints.Mark(Text(detail,13,P("Muted"))); d.Margin = new Thickness(0,3,0,0); text.Children.Add(d); }
        if (below != null) text.Children.Add(below);
        var line = differs ? RecoLine(reco) : null;
        if (line != null) text.Children.Add(line);
        row.Children.Add(text);
        if (action != null) {
            var host = new Border { Child = action, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(host);
            if (nextBadge != null) {
                var shown = nextBadge;
                RoutedEventHandler changed = delegate {
                    if (!playing) return;
                    pendingNext.Add(caption);
                    shown.Visibility = Visibility.Visible;
                    Border drawn;
                    if (nextTags.TryGetValue(caption,out drawn)) drawn.Visibility = Visibility.Visible;
                    AutomationProperties.SetName(row,caption + ", " + T("whenNext"));
                };
                host.AddHandler(ToggleButton.CheckedEvent,changed);
                host.AddHandler(ToggleButton.UncheckedEvent,changed);
                host.AddHandler(ButtonBase.ClickEvent,changed);
                host.AddHandler(Selector.SelectionChangedEvent,new SelectionChangedEventHandler((s,e) => changed(s,e)));
                host.AddHandler(System.Windows.Controls.Primitives.TextBoxBase.TextChangedEvent,new TextChangedEventHandler((s,e) => changed(s,e)));
            }
        }
        RegisterSearchRow(card,row,caption,detail,name,head);
        bool waits = nextBadge != null && nextBadge.Visibility == Visibility.Visible;
        AutomationProperties.SetName(row,caption + (waits ? ", " + T("whenNext") : "") + (String.IsNullOrEmpty(flag) ? "" : ", " + flag));
        card.Children.Add(row);
        return row;
    }
    Button ResetBtn(Action act) {
        var b = Btn(T("resetGroup"),act,"Ghost",GlyphOf(0xE777));
        b.ToolTip = T("resetGroupHint");
        return b;
    }

    void ConsoleCard(Panel panel) {
        var card = Card(panel,T("consoleMemory"),null,ResetBtn(delegate {
            prefs.console = "series-x"; prefs.PickStream(0); prefs.cardBudget = 0; Persist(); UpdateStatus(); RefreshSection();
        }));
        Opt(card,T("consoleNewGames"),"next",null,Segmented(T("consoleNewGames"),new[]{T("seriesX"),T("seriesS")},prefs.console == "series-s" ? 1 : 0,
            i => { prefs.console = GameEntry.Consoles[i]; StreamLog(Tuning.RaiseToFloor(prefs)); Persist(); UpdateStatus(); RefreshSection(); }));
        SettingsFold(card,MemoryFold,adv => {
            int[] streams = Tuning.StreamBudgetsFor(prefs.console);
            Opt(adv,T("streamBudget"),"next",T("streamBudgetHint"),Choices(T("streamBudget"),
                streams.Select(v => v == 0 ? T("budgetGame") : AdapterSettings.Enabled ? BudgetText(v) : T("megabytes",v.ToString("N0",locale.Culture))).ToArray(),
                Array.IndexOf(streams,prefs.streamBudget),i => { prefs.PickStream(streams[i]); Persist(); },true),ReasonNote(ConfigReasons.Rebar(hardware,"streamBudget")));
            if (VideoBudget.Wide) {
                VideoBudgetRow(adv,T("cardBudget"),"next",T("cardBudgetHint"),prefs.cardBudget,true,
                    mib => { prefs.cardBudget = mib; Persist(); RefreshSection(); });
                return;
            }
            Opt(adv,T("cardBudget"),"next",T("cardBudgetHint"),Choices(T("cardBudget"),
                Preferences.CardBudgets.Select(v => v == 0 ? T("budgetSystem") : AdapterSettings.Enabled ? BudgetText(v) : T("megabytes",v.ToString("N0",locale.Culture))).ToArray(),
                Array.IndexOf(Preferences.CardBudgets,prefs.cardBudget),i => { prefs.cardBudget = Preferences.CardBudgets[i]; Persist(); },true));
        });
    }

    List<AudioOutput> audioOutputs;
    List<AudioOutput> Outputs() { return audioOutputs ?? (audioOutputs = demo ? AudioOutputs.Sample() : AudioOutputs.Read()); }

    void SaveAudio(GraphicsSettings g) {
        if (demo) return;
        try { g.Save(SettingsHome,"launcher"); } finally { SharedWritten(); }
    }
    static Style volumeStyle;
    static Style VolumeStyle() {
        string track = Tokens.Text("shape.slider.track"), knob = Tokens.Text("shape.slider.knob");
        return volumeStyle ?? (volumeStyle = (Style)System.Windows.Markup.XamlReader.Parse(
            "<Style xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation' xmlns:x='http://schemas.microsoft.com/winfx/2006/xaml' TargetType='Slider'>" +
            "<Setter Property='FocusVisualStyle' Value='{x:Null}'/><Setter Property='Template'><Setter.Value><ControlTemplate TargetType='Slider'>" +
            "<Grid Height='24' Background='Transparent'>" +
            "<Border Height='" + track + "' Background='{DynamicResource Field}' BorderBrush='{DynamicResource Edge}' BorderThickness='1' VerticalAlignment='Center'/>" +
            "<Track x:Name='PART_Track'>" +
            "<Track.DecreaseRepeatButton><RepeatButton Command='Slider.DecreaseLarge' Focusable='False'><RepeatButton.Template><ControlTemplate TargetType='RepeatButton'>" +
            "<Border Height='" + track + "' Background='{DynamicResource AccentLine}' VerticalAlignment='Center'/></ControlTemplate></RepeatButton.Template></RepeatButton></Track.DecreaseRepeatButton>" +
            "<Track.IncreaseRepeatButton><RepeatButton Command='Slider.IncreaseLarge' Focusable='False'><RepeatButton.Template><ControlTemplate TargetType='RepeatButton'>" +
            "<Border Background='Transparent'/></ControlTemplate></RepeatButton.Template></RepeatButton></Track.IncreaseRepeatButton>" +
            "<Track.Thumb><Thumb Width='" + knob + "' Height='" + knob + "'><Thumb.Template><ControlTemplate TargetType='Thumb'>" +
            "<Border x:Name='Knob' Background='{DynamicResource Accent}' BorderBrush='{DynamicResource Surface}' BorderThickness='2'/>" +
            "</ControlTemplate></Thumb.Template></Thumb></Track.Thumb></Track></Grid>" +
            "<ControlTemplate.Triggers><Trigger Property='IsEnabled' Value='False'><Setter Property='Opacity' Value='0.45'/></Trigger>" +
            "<Trigger Property='IsKeyboardFocused' Value='True'><Setter Property='Effect'><Setter.Value><DropShadowEffect Color='#8FF59D' BlurRadius='8' ShadowDepth='0' Opacity='0.6'/></Setter.Value></Setter></Trigger>" +
            "</ControlTemplate.Triggers></ControlTemplate></Setter.Value></Setter></Style>"));
    }

    bool windowsSaid;
    void CheckWindows() {
        int build;
        if (demo || windowsSaid || hardware == null || !Int32.TryParse(hardware.Build,out build) || build >= Requirements.MinimumBuild) return;
        windowsSaid = true;
        Toast(T("windowsTooOldTitle"),T("adviceWindowsOld"),"error",null,true);
    }
    DateTime engineSaid = DateTime.MinValue, endingSaid = DateTime.MinValue;
    bool EngineBusy(Action then = null,bool quiet = false) {
        if (!demo && Product.TestHeadless) return true;
        if (demo) return false;
        var state = EngineRunningProbe != null ? (EngineRunningProbe() ? EngineState.Live : EngineState.None) : Product.Engines();
        if (state == EngineState.Ending && then != null && !endingOver) {
            if (!quiet && DateTime.UtcNow - endingSaid > TimeSpan.FromSeconds(5)) { endingSaid = DateTime.UtcNow; Toast(T("engineEnding"),T("engineEndingBody"),"info"); }
            AfterEnding(then);
            return true;
        }
        if (state != EngineState.Live) return false;
        if (quiet) {
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"An engine is running on this PC" + Product.LiveEngines() + ": the preparation after the session waits for it to end");
            WaitForEngines(then);
            return true;
        }
        if (DateTime.UtcNow - engineSaid > TimeSpan.FromSeconds(5)) { engineSaid = DateTime.UtcNow; Toast(T("engineRunningTitle"),T("engineRunning"),"error",null,true); }
        return true;
    }
    DispatcherTimer engineWait;
    Action afterEngines;
    void WaitForEngines(Action then) {
        if (then == null) return;
        afterEngines = then;
        if (engineWait != null) return;
        var since = DateTime.UtcNow;
        engineWait = new DispatcherTimer(DispatcherPriority.Background) { Interval = AfterSession.Every };
        engineWait.Tick += delegate {
            var next = AfterSession.Next(Product.Engines(),playing,DateTime.UtcNow - since);
            if (next == AfterSession.Step.Wait) return;
            engineWait.Stop(); engineWait = null;
            var run = afterEngines; afterEngines = null;
            if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"The preparation after the session: " + (next == AfterSession.Step.Run
                ? "no engine running any more after " + (int)(DateTime.UtcNow - since).TotalSeconds + " s, it starts"
                : next == AfterSession.Step.Played ? "a game started meanwhile, its end starts it" : "an engine still running after " + (int)AfterSession.Longest.TotalHours + " h, not waited for any longer"));
            if (next == AfterSession.Step.Run) Guard(run);
        };
        engineWait.Start();
    }
    static readonly TimeSpan EndingLimit = TimeSpan.FromSeconds(30);
    DispatcherTimer endingWait;
    Action afterEnding;
    bool endingOver;
    void AfterEnding(Action then) {
        afterEnding = then;
        if (endingWait != null) return;
        var since = DateTime.UtcNow;
        endingWait = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        endingWait.Tick += delegate {
            bool late = DateTime.UtcNow - since > EndingLimit;
            if (!late && Product.Engines() == EngineState.Ending) return;
            endingWait.Stop(); endingWait = null;
            var next = afterEnding; afterEnding = null;
            if (late && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"An engine still ending after " + (int)EndingLimit.TotalSeconds + " s: not waited for any longer");
            endingOver = late;
            try { Guard(next); } finally { endingOver = false; }
        };
        endingWait.Start();
    }
    bool WindowsRefused(bool say) {
        if (!Requirements.WindowsTooOld(Requirements.WindowsBuildNow())) return false;
        if (say || !windowsSaid) { windowsSaid = true; Toast(T("windowsRequired"),T("adviceWindowsOld"),"error",null,true); }
        return true;
    }

    void RayTracingRow(Panel card,GraphicsSettings g,bool edit) {
        var gpu = hardware == null ? null : hardware.Preferred;
        bool dxr = gpu == null || gpu.Dxr11;
        int at = g.RayTracingMode == "off" ? 1 : 0;
        var reasons = new[]{ dxr ? null : T("rtNoDxr"), null };
        Opt(card,T("rayTracing"),When("ray_tracing_mode"),null,LockedSegments(T("rayTracing"),new[]{T("on"),T("off")},at,reasons,
            i => { g.RayTracingMode = i == 0 ? "dxr" : "off"; SaveGraphics(g); RefreshSection(); },edit),null,null,"rayTracing");
        var noDxr = ReasonNote(ConfigReasons.Dxr(gpu,EngineCapabilities()),"Amber");
        if (noDxr != null) card.Children.Add(noDxr);
        if (!dxr) { var w = Text(T("rtNoDxrWarning"),12.5,P("Amber")); w.Margin = new Thickness(0,6,0,0); card.Children.Add(w); }
        if (dxr && ArcRt.OffByDefault(gpu)) { var arc = Text(T("arcRtOff"),12.5,P("Muted")); arc.Margin = new Thickness(0,6,0,0); card.Children.Add(arc); }
        var lights = GraphicsSettings.RtOffLights;
        string light = M("menu.rt_off_light");
        Opt(card,light,When("rt_off_light"),M("menu.rt_off_light.help"),Segmented(light,new[]{M("rt_off_light.uniform"),M("off")},
            Math.Max(0,Array.IndexOf(lights,g.RtOffLight)),i => { g.RtOffLight = lights[i]; SaveGraphics(g); },edit));
    }

    Dictionary<string,object> demoCapabilities;
    FrameGen Offered(bool fsr,GraphicsSettings g) {
        var caps = EngineCapabilities();
        if (!AdapterSettings.Enabled) HeedEngineCard();
        bool mfgOn = MfgUnlocker.Effective(g,Environment.GetEnvironmentVariable(MfgUnlocker.Env));
        bool mfgPackaged = demo || MfgUnlocker.Packaged(Engine.Folder);
        bool routeOn = DlssFgRtx2030.On(g);
        string xefgVariable = Environment.GetEnvironmentVariable(XefgMfg.Env);
        bool xess = demo || Engine.HasXess(Engine.Folder);
        if (!demo || demoCapabilities != null) {
            var engine = FrameGen.From(caps);
            if (engine != null) {
                if (!engine.HagsReason.HasValue) { var os = EngineOs.From(caps); engine.DlssNeedsHags = os != null && os.DlssNeedsHags; }
                var family = AdapterSettings.Family(SettingsGpu,fsr,null,engine.RuntimeMost);
                foreach (string name in FrameGen.Generators) {
                    if (engine.Available[name] || engine.EngineReason.ContainsKey(name) || (name == "dlss" && engine.HagsReason == true)) continue;
                    engine.Available[name] = family.Available[name];
                    foreach (var c in family.Accepts[name]) engine.Accepts[name].Add(c);
                    if (name == "dlss") foreach (var c in family.AfterGame) engine.AfterGame.Add(c);
                }
                if (engine.RtxSeries == 0) engine.RtxSeries = family.RtxSeries;
                if (!engine.Intel.HasValue) engine.Intel = family.Intel;
                engine.MfgNext(mfgOn,mfgPackaged);
                RouteNextOf(engine,routeOn,fsr);
                engine.XessNext(xess);
                engine.XefgNext(xefgVariable);
                if (AdapterSettings.Enabled) AdapterSettings.Restrict(engine,SettingsGpu,demo || Engine.HasDlss(Engine.Folder));
                return engine;
            }
        }
        var t = Tuned;
        var gpu = SettingsGpu;
        var f = AdapterSettings.Family(gpu,fsr,t == null ? null : t.Tier);
        int build = demo ? 0 : Requirements.WindowsBuildNow();
        f.DlssNeedsHags = build > 0 && Requirements.HagsSetting(build) == false;
        f.MfgNext(mfgOn,mfgPackaged);
        RouteNextOf(f,routeOn,fsr);
        f.XessNext(xess);
        f.XefgNext(xefgVariable);
        if (AdapterSettings.Enabled) AdapterSettings.Restrict(f,gpu,demo || Engine.HasDlss(Engine.Folder));
        return f;
    }
    void RouteNextOf(FrameGen f,bool routeOn,bool fsr) {
        bool thirdParty = DlssFgRtx2030.ThirdParty(f.Route,demo ? null : Engine.Folder);
        f.RouteNext(routeOn,fsr,thirdParty,DlssFgRtx2030.OfferEarly,DlssFgRtx2030.Bound(Environment.GetEnvironmentVariable(DlssFgRtx2030.MfgVariable)));
    }
    string GeneratorName(string choice,string asked) {
        string c = choice == null || choice == "off" ? "2x" : choice;
        var f = Offered(demo || Engine.HasFsr(Engine.Folder),demo ? demoGraphics ?? GraphicsSettings.Defaults() : GraphicsSettings.Load(SettingsHome));
        string word = FrameGen.Asked.Contains(asked) ? asked : null;
        if (word == null && !demo) {
            var caps = EngineCapabilities();
            string said = (caps.Get("frame_generation") as Dictionary<string,object>).Get("engine_choice") as string;
            if (FrameGen.Asked.Contains(said) && f.Locked(c,said) == null) word = said;
        }
        return GameMenu.Choice(word ?? f.Generator(c,null),"en");
    }
    static readonly string[] BaseWarnings = {"fgLowBase","fgLowBaseVram","fgWarnBase30","fgWarnBase40","fgWarnMemory"};
    FrameGen FrameGenRows(Panel card,GraphicsSettings g,bool edit,bool dlss,bool fsr,string[] names) {
        var f = Offered(fsr,g);
        string generator = g.FrameGenerator;
        var labels = FrameGen.Choices.Select(c => (c == "off" ? T("off") : c == "dynamic" ? T("fgDynamic") : "×" + FrameGen.Multiplier(c))
            + (f.ExperimentalOn(c,generator) ? " (" + T("fgExperimental") + ")" : "")).ToArray();
        string engineSays; f.EngineReason.TryGetValue("dlss",out engineSays);
        var keys = FrameGen.Choices.Select(c => f.Locked(c,generator)).ToArray();
        bool route = keys.Contains("xefgNoMfgModel") && RouteOffered(f);
        var reasons = keys.Select(key => key == null ? null : (key == "fgNoDlss" || (key == "fgNotOffered" && !f.Dlss && generator == "dlss")) && engineSays != null ? T(key) + " (" + engineSays + ")"
            : key == "xefgNoMfgModel" && route ? T(key) + " " + T("xefgTryRoute") : T(key)).ToArray();
        string chosen = g.FrameGeneration;
        var caps = EngineCapabilities();
        var suspended = ConfigReasons.AutoSuspended(caps,SettingsGpu);
        var warnings = f.Warnings(chosen,generator);
        if (suspended != null) warnings = warnings.Where(w => !BaseWarnings.Contains(w[0])).ToList();
        TextBlock note = null;
        fgWarnNote = null;
        if (warnings.Count > 0) {
            string text = String.Join("\n",warnings.Select(w => w[0] == "fgWarnCard" ? T("fgWarnCard",w[1] == "dyn" ? T("fgDynamic") : w[1],w[2]) : T(w[0])));
            note = Text(text,12.5,P("Amber")); note.Margin = new Thickness(0,6,0,0);
            fgWarnNote = note;
        }
        Opt(card,names[0],When("frame_generation"),names[1],LockedSegments(names[0],labels,Math.Max(0,Array.IndexOf(FrameGen.Choices,chosen)),reasons,i => {
            g.FrameGeneration = FrameGen.Choices[i]; SaveGraphics(g); MfgConfigWritten(g); RefreshSection();
        },edit,true),null,null,"frameGeneration");
        if (note != null) card.Children.Add(note);
        if (suspended != null) card.Children.Add(ReasonNote(suspended));
        string native = FrameGen.NativeUpscaler(chosen,g.Upscaler,dlss,fsr);
        if (native != null) { var n = Text(T(native),12.5,P("Muted")); n.Margin = new Thickness(0,6,0,0); card.Children.Add(n); }
        if (f.RouteOn && f.RouteBound != null && FrameGen.Multiplier(chosen) >= 3 && f.Generator(chosen,generator) == "dlss" && f.Locked(chosen,generator) == null) {
            var down = Text(T("fgRouteStepDown"),12.5,P("Muted")); down.Margin = new Thickness(0,6,0,0); card.Children.Add(down);
        }
        var why = FrameGen.Choices.Select((c,i) => new { label = labels[i], reason = reasons[i], key = keys[i] })
            .Where(x => x.reason != null && !(f.NoDlssOnRtx && x.key == f.NoDlssKey))
            .GroupBy(x => x.reason).Select(grp => String.Join(", ",grp.Select(x => x.label)) + " : " + grp.Key).ToList();
        if (why.Count > 0) {
            var unavailable = Text(T("fgUnavailable",String.Join("  ·  ",why)),12.5,P("Muted")); unavailable.Margin = new Thickness(0,6,0,0);
            card.Children.Add(unavailable);
        }
        if (f.NoDlssOnRtx) FsrInsteadRow(card,g,edit,f,chosen,generator);
        var hags = ReasonNote(ConfigReasons.Hags(f,chosen,generator),"Amber");
        if (hags != null) card.Children.Add(hags);
        if (EngineMultiFgPending && (FrameGen.Multiplier(chosen) > 2 || chosen == "dynamic")) {
            var pending = Text(T("fgPending"),12.5,P("Amber")); pending.Margin = new Thickness(0,6,0,0); card.Children.Add(pending);
        }
        return f;
    }
    TextBlock fgWarnNote;
    FrameworkElement dlssFgRow;
    void DlssFgRtx2030Row(Panel card,GraphicsSettings g,bool edit,FrameGen f) {
        dlssFgRow = null;
        if (!RouteOffered(f)) return;
        string forced = DlssFgRtx2030.Lock(Environment.GetEnvironmentVariable(DlssFgRtx2030.Env),M("menu.status.forced"));
        var below = new StackPanel();
        string why = DlssFgRtx2030.FailedWhy(f.Route);
        var refused = ReasonNote(ConfigReasons.RouteRefused(f.Route,SettingsGpu,ConfigReasons.EngineTakesFsr2(EngineCapabilities())));
        if (refused != null) below.Children.Add(refused);
        else if (why != null) { var failed = Text(T("dlssFg2030Failed",T(why)),12.5,P("Muted")); failed.Margin = new Thickness(0,6,0,0); below.Children.Add(failed); }
        if (DlssFgRtx2030.ThirdParty(f.Route,demo ? null : Engine.Folder)) {
            var foreign = Text(T("dlssFg2030ThirdParty"),12.5,P("Amber")); foreign.Margin = new Thickness(0,6,0,0); below.Children.Add(foreign);
        }
        Action<bool> turn = v => {
            DlssFgRtx2030.Set(g,v);
            if (v && current != null && current.routeFallback != null) { current.routeFallback = null; Persist(); }
            SaveGraphics(g);
            if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"DLSS frame generation on an RTX 20 or 30 (unofficial) turned " + (v ? "on" : "off") + " by the player for the next session");
        };
        var mark = DlssFgRtx2030.Shown(current,g);
        if (mark != null) {
            var note = Text(T(RouteFallbackKey(mark.cause)),12.5,P("Amber")); note.Margin = new Thickness(0,6,0,0); below.Children.Add(note);
            var again = Btn(T("mfgReactivate"),delegate { turn(true); },"Button",GlyphOf(0xE72C));
            again.HorizontalAlignment = HorizontalAlignment.Left; again.Margin = new Thickness(0,8,0,0); again.IsEnabled = edit && forced == null;
            below.Children.Add(again);
        }
        if (forced != null) below.Children.Add(LockNote(forced));
        string name = M(DlssFgRtx2030.MenuKey);
        dlssFgRow = Opt(card,name,When("dlss_fg_rtx2030"),M(DlssFgRtx2030.MenuKey + ".help"),Switch(name,DlssFgRtx2030.On(g),edit && forced == null,turn),below);
    }
    static string RouteFallbackKey(string cause) { return cause == "entering_world" ? "dlssFg2030FallbackEntering" : "dlssFg2030FallbackBefore"; }
    void RouteReactivate(GameEntry game) {
        if (demo) { if (demoGraphics != null) DlssFgRtx2030.Set(demoGraphics,true); if (game != null) game.routeFallback = null; return; }
        string where = game != null ? TitleHome(game) : SettingsHome;
        try { DlssFgRtx2030.Reactivate(where,game); } finally { SharedWritten(); }
        Persist();
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"DLSS frame generation on an RTX 20 or 30 turned on again by the player for the next session");
    }
    bool RouteOffered(FrameGen f) {
        if (AdapterSettings.Enabled && (!NvidiaCard() || (!demo && !Engine.HasDlss(Engine.Folder)))) return false;
        return DlssFgRtx2030.Card(f.Tier,f.RtxSeries);
    }
    FrameworkElement xefgRow;
    void XefgMfgRow(Panel card,GraphicsSettings g,bool edit,FrameGen f) {
        xefgRow = null;
        string variable = Environment.GetEnvironmentVariable(XefgMfg.Env);
        string forced = XefgMfg.Lock(variable,M("menu.status.forced"));
        if (forced == null || f.Intel == true || (AdapterSettings.Enabled && !f.Available["xess"])) return;
        var below = new StackPanel();
        var said = XefgMfg.Status(f.XefgReport);
        if (said != null) {
            var status = Text(T(said[0],said[1] != null ? T(said[1]) : said[2] ?? ""),12.5,P("Muted")); status.Margin = new Thickness(0,6,0,0);
            below.Children.Add(status);
        }
        below.Children.Add(LockNote(forced));
        string name = M(XefgMfg.MenuKey);
        xefgRow = Opt(card,name,When(XefgMfg.Field),M(XefgMfg.MenuKey + ".help"),Switch(name,XefgMfg.Effective(variable),false,v => { }),below);
    }
    void MfgRow(Panel card,GraphicsSettings g,bool edit,FrameGen f) {
        if (AdapterSettings.Enabled && (!NvidiaCard() || f.RtxSeries != 40 || !f.Dlss || (!demo && !MfgUnlocker.Packaged(Engine.Folder)))) return;
        string variable = Environment.GetEnvironmentVariable(MfgUnlocker.Env);
        string forced = MfgUnlocker.Lock(variable,M("menu.status.forced"));
        bool on = MfgUnlocker.Effective(g,variable);
        var below = new StackPanel();
        var said = MfgUnlocker.Status(f.MfgReport,SettingsGpu,on,demo || MfgUnlocker.Packaged(Engine.Folder));
        if (forced == null && ((said != null && said[0] == "mfgRtx2030Route") || DlssFgRtx2030.Card(f.Tier,f.RtxSeries))) return;
        string line = MfgStatusText(said);
        if (line != null) { var status = Text(line,12.5,P("Muted")); status.Margin = new Thickness(0,6,0,0); below.Children.Add(status); }
        var mark = MfgUnlocker.Shown(current,g);
        if (mark != null) {
            var note = Text(T(MfgFallbackKey(mark.cause)),12.5,P("Amber")); note.Margin = new Thickness(0,6,0,0); below.Children.Add(note);
            var again = Btn(T("mfgReactivate"),delegate { MfgReactivate(current); RefreshSection(); },"Button",GlyphOf(0xE72C));
            again.HorizontalAlignment = HorizontalAlignment.Left; again.Margin = new Thickness(0,8,0,0); again.IsEnabled = edit && forced == null;
            below.Children.Add(again);
        }
        if (forced != null) below.Children.Add(LockNote(forced));
        Opt(card,T("mfgOption"),When("mfg_unlocker"),T("mfgHint"),Switch(T("mfgOption"),on,edit && forced == null,v => {
            if (v) { MfgReactivate(current); RefreshSection(); return; }
            MfgUnlocker.Set(g,false); SaveGraphics(g);
            if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"MFG Unlocker turned off by the player for the next session");
        }),below);
    }
    static string MfgFallbackKey(string cause) { return cause == "entering_world" ? "mfgFallbackEntering" : "mfgFallbackBefore"; }
    void FsrInsteadRow(Panel card,GraphicsSettings g,bool edit,FrameGen f,string chosen,string generator) {
        var line = Text(T(f.RouteOff ? "fgRouteOff" : "fgNoDlssStreamline"),12.5,P("Muted")); line.Margin = new Thickness(0,6,0,0);
        card.Children.Add(line);
        if (!f.Fsr || f.RunsFsr2(chosen,generator)) return;
        var use = Btn(T("fgUseFsr"),delegate {
            g.FrameGeneration = "2x";
            if (g.FrameGenerator == "dlss") g.FrameGenerator = null;
            SaveGraphics(g); MfgConfigWritten(g); RefreshSection();
        },"Button",GlyphOf(0xE768));
        use.HorizontalAlignment = HorizontalAlignment.Left; use.Margin = new Thickness(0,8,0,0); use.IsEnabled = edit;
        card.Children.Add(use);
    }
    string MfgStatusText(string[] s) {
        if (s == null) return null;
        if (s[0] == "mfgLoaded" || s[0] == "mfgLoadedForced") {
            string most = s.Length > 2 ? s[2] : null;
            return T(s[0],"×" + (most != null && Regex.IsMatch(most,@"^[2-8]x$") ? most.TrimEnd('x') : "6"));
        }
        if (s[0] == "mfgNotLoaded") {
            string why = s[1] != null ? T(s[1]) : null, engine = s.Length > 2 ? s[2] : null;
            return T("mfgNotLoaded",why != null && engine != null ? why + " (" + engine + ")" : why ?? engine ?? "");
        }
        if (s[0] == "mfgRtx2030Route") return T(s[0],M(DlssFgRtx2030.MenuKey));
        return T(s[0]);
    }
    void MfgReactivate(GameEntry game) {
        if (demo) { if (demoGraphics != null) MfgUnlocker.Set(demoGraphics,true); if (game != null) game.mfgFallback = null; return; }
        string where = game != null ? TitleHome(game) : SettingsHome;
        try { MfgUnlocker.Reactivate(where,game,Environment.GetEnvironmentVariable(MfgUnlocker.Env)); } finally { SharedWritten(); }
        Persist();
        if (Diagnostics.Enabled) Diagnostics.LauncherLog(home,"MFG Unlocker turned on by the player for the next session");
    }
    void MfgConfigWritten(GraphicsSettings g) {
        if (demo) return;
        try { MfgUnlocker.WriteConfig(SettingsHome,g,Environment.GetEnvironmentVariable(MfgUnlocker.Env)); }
        catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
    }
    UIElement LockedSegments(string name,string[] labels,int selected,string[] reasons,Action<int> changed,bool enabled,bool respectAvailability = false) {
        if (respectAvailability && AdapterSettings.Enabled)
            selected = AdapterSettings.AvailablePick(selected,reasons);
        var row = new WrapPanel { Orientation = Orientation.Horizontal };
        string group = "seg" + Guid.NewGuid().ToString("N");
        for (int i = 0; i < labels.Length; i++) {
            int index = i;
            bool locked = reasons != null && i < reasons.Length && reasons[i] != null && i != selected;
            var option = new RadioButton { Style = S("Segment"), Content = labels[i], GroupName = group, IsChecked = i == selected, IsEnabled = !locked };
            if (locked) {
                option.ToolTip = reasons[i]; ToolTipService.SetShowOnDisabled(option,true);
                AutomationProperties.SetHelpText(option,reasons[i]);
            }
            option.Checked += delegate { Guard(delegate { changed(index); }); };
            row.Children.Add(option);
        }
        return SegmentFrame(name,row,enabled);
    }

    void ClearLogsRow(Panel card) {
        long size = demo ? 18874368L : LogFiles.Size(home);
        var clear = Btn(T("clearLogs"),delegate {
            if (demo || working) return;
            Ask(T("clearLogs"),T("confirmClearLogs"),T("clearLogs"),delegate {
                int removed = 0;
                Work(() => Task.Run(delegate { removed = LogFiles.Clear(home); }),null,null,delegate { Toast(T("logsCleared",removed),null,"success"); });
            },true);
        },"DangerStyle",GlyphOf(0xE74D));
        WhilePlaying(clear);
        Row(card,T("clearLogs"),T("clearLogsHint",Size(size)),clear);
    }

    internal void HdrRows(Panel card,GraphicsSettings g,bool edit) {
        string code = locale.Code, hdr = g.DisplayHdr;
        Opt(card,GameMenu.Tr(code,"menu.hdr"),When("display.hdr"),GameMenu.Tr(code,"menu.hdr.help"),Segmented(GameMenu.Tr(code,"menu.hdr"),
            GraphicsSettings.HdrModes.Select(x => GameMenu.Tr(code,"menu.hdr." + x)).ToArray(),Array.IndexOf(GraphicsSettings.HdrModes,hdr),
            i => { g.SetHdr(GraphicsSettings.HdrModes[i]); SaveGraphics(g); },edit));
        if (!HdrPeakShown(g)) return;
        Opt(card,GameMenu.Tr(code,"menu.hdr_peak"),When("display.hdr_peak"),null,Choices(GameMenu.Tr(code,"menu.hdr_peak"),
            GraphicsSettings.HdrPeaks.Select(x => x == 0 ? GameMenu.Tr(code,"menu.hdr_peak.screen") : GameMenu.Format(GameMenu.Tr(code,"menu.hdr_peak.nits"),x.ToString(CultureInfo.InvariantCulture))).ToArray(),
            Array.IndexOf(GraphicsSettings.HdrPeaks,g.DisplayHdrPeak),i => { g.SetHdrPeak(GraphicsSettings.HdrPeaks[i]); SaveGraphics(g); },edit));
        string unit = GameMenu.Tr(code,"menu.hdr_peak.nits");
        Opt(card,GameMenu.Tr(code,"menu.hdr_paper_white"),When("display.hdr_paper_white"),GameMenu.Tr(code,"menu.hdr_paper_white.help"),Choices(GameMenu.Tr(code,"menu.hdr_paper_white"),
            GraphicsSettings.HdrPaperWhites.Select(x => GameMenu.Format(unit,x.ToString(CultureInfo.InvariantCulture))).ToArray(),
            Array.IndexOf(GraphicsSettings.HdrPaperWhites,g.DisplayHdrPaperWhite),i => { g.SetHdrPaperWhite(GraphicsSettings.HdrPaperWhites[i]); SaveGraphics(g); },edit));
        Opt(card,GameMenu.Tr(code,"menu.hdr_black"),When("display.hdr_black"),GameMenu.Tr(code,"menu.hdr_black.help"),Choices(GameMenu.Tr(code,"menu.hdr_black"),
            GraphicsSettings.HdrBlacks.Select(x => x == 0 ? GameMenu.Tr(code,"menu.hdr_peak.screen") : GameMenu.Format(unit,HdrBlackNits(x))).ToArray(),
            Array.IndexOf(GraphicsSettings.HdrBlacks,g.DisplayHdrBlack),i => { g.SetHdrBlack(GraphicsSettings.HdrBlacks[i]); SaveGraphics(g); },edit));
    }
    internal static string HdrBlackNits(int units) { return (units / 10000.0).ToString("0.####",CultureInfo.InvariantCulture); }
    internal static bool HdrPeakShown(GraphicsSettings g) { return g.DisplayHdr != "off"; }
    static readonly bool EngineMultiFgPending = false;

    string demoCorner = "top-left", demoView = "simple"; int demoOpacity = 88;
    int demoScale = 100; string demoBenchSize = "compact", demoBenchAt = "top-left";
    void SetPanelField(string name,string value,Action demoSet) {
        if (demo) demoSet();
        else try { OverlayKey.SetField(SettingsHome,name,value); } finally { KeyWritten(); }
    }

    void ShadersCard(Panel panel) {
        var prep = Card(panel,T("warmup"),null,ResetBtn(delegate { prefs.preload = true; Persist(); RefreshSection(); }));
        Opt(prep,T("preload"),"next",T("preloadHint"),Switch(T("preload"),prefs.preload && Product.PreloadAllowed,Product.PreloadAllowed,
            on => { prefs.preload = on; Persist(); }));
        int processors = Environment.ProcessorCount;
        Opt(prep,T("warmMode"),"live",WarmModeHint(processors),WarmModeChoice());
        Opt(prep,T("prepLevel"),"live",T("prepLevelHint"),LevelChoice());
        if (demo || Precompile.Available) {
            var now = Btn(T("prepareNow"),delegate { Go("warmup"); },"Button",GlyphOf(0xE945));
            now.IsEnabled = prefs.library.Count > 0 && !working;
            WhilePlaying(now);
            Add(Actions(prep,6),now);
        }
        var card = Card(panel,T("shadersCache"),T("shadersCacheHint"));
        foreach (string console in GameEntry.Consoles) ConsoleCacheRow(card,console);
        if (NvidiaPc) DriverCacheRow(card);
        DefenderRow(card);
    }
    internal string WarmModeHint(int processors) {
        string hint = T(Precompile.CompleteCores ? "warmModeHintCores" : "warmModeHint",Precompile.Workers("gentle",processors),
            Precompile.Workers("quiet",processors));
        if (Precompile.QuietForced == "0") return hint;
        return hint + (hint.EndsWith("\u3002",StringComparison.Ordinal) ? "" : " ") + T("warmModeQuietHint");
    }
    async void ConsoleCacheRow(Panel card,string console) {
        string path = Engine.CacheFor(prefs.ActiveCache,console);
        var size = new Border { Width = 70, Height = 14, Background = Motion.Shimmer(pal), HorizontalAlignment = HorizontalAlignment.Left };
        var sizeHost = new Border { Child = size, Margin = new Thickness(0,6,0,0), MinHeight = 18 };
        var clear = Btn(T("clearConsoleCache"),delegate {
            if (demo || working) return;
            string what = T(console == "series-s" ? "cacheSeriesS" : "cacheSeriesX");
            Ask(what,T("confirmClearConsole",ConsoleName(console)),T("clearConsoleCache").TrimEnd('\u2026'),delegate {
                Work(() => Task.Run(delegate { Files.ClearConsoleCache(prefs.ActiveCache,console); }),T("busy"),delegate {
                    foreach (var g in prefs.library.Where(x => x.console == console)) { g.shaders = "never"; g.pipelines = 0; g.prepared = 0; }
                    Persist(); RefreshSection();
                });
            },true);
        },"DangerStyle",GlyphOf(0xE74D));
        WhilePlaying(clear);
        Row(card,T(console == "series-s" ? "cacheSeriesS" : "cacheSeriesX"),null,clear,sizeHost);
        Func<string> measure = () => Size(demo ? (console == "series-s" ? 1288490188L : 5905580032L) : Directory.Exists(path) ? Files.Size(path) : 0);
        try { sizeHost.Child = Text(demo || Motion.Still ? measure() : await Task.Run(measure),13.5,P("Ink"),600); }
        catch (Exception ex) { sizeHost.Child = Text(locale.Error(ex),13,P("Danger")); }
    }

    [StructLayout(LayoutKind.Sequential)] struct PadState { public uint Packet; public ushort Buttons; public byte LeftTrigger, RightTrigger; public short LX, LY, RX, RY; }
    [DllImport("xinput1_4.dll")] static extern int XInputGetState(int user,out PadState state);
    DispatcherTimer padTimer;
    ushort padHeld;
    DateTime padRepeat;
    void StartPad() {
        if (demo || padTimer != null) return;
        padTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(50) };
        padTimer.Tick += delegate { try { PollPad(); } catch (DllNotFoundException) { padTimer.Stop(); } catch (EntryPointNotFoundException) { padTimer.Stop(); } };
        padTimer.Start();
    }
    void PollPad() {
        if (!IsActive) { padHeld = 0; return; }
        ushort buttons = 0;
        for (int user = 0; user < 4; user++) {
            PadState s;
            if (XInputGetState(user,out s) != 0) continue;
            buttons |= s.Buttons;
            const short dead = 16000;
            if (s.LY > dead) buttons |= 0x0001; else if (s.LY < -dead) buttons |= 0x0002;
            if (s.LX < -dead) buttons |= 0x0004; else if (s.LX > dead) buttons |= 0x0008;
        }
        ushort pressed = (ushort)(buttons & ~padHeld);
        if ((buttons & 0x000F) != 0 && (buttons & 0x000F) == (padHeld & 0x000F) && DateTime.UtcNow >= padRepeat) { pressed |= (ushort)(buttons & 0x000F); padRepeat = DateTime.UtcNow.AddMilliseconds(120); }
        else if ((pressed & 0x000F) != 0) padRepeat = DateTime.UtcNow.AddMilliseconds(400);
        padHeld = buttons;
        if (pressed == 0) return;
        padLast = true; UpdateSearchHint();
        var focused = Keyboard.FocusedElement as UIElement;
        if ((pressed & 0x0020) != 0 && SearchablePage) { OpenSettingsSearch(true); return; }
        if ((pressed & 0x0001) != 0) Move(focused,FocusNavigationDirection.Up);
        if ((pressed & 0x0002) != 0) Move(focused,FocusNavigationDirection.Down);
        if ((pressed & 0x0004) != 0) Move(focused,FocusNavigationDirection.Left);
        if ((pressed & 0x0008) != 0) Move(focused,FocusNavigationDirection.Right);
        if ((pressed & 0x1000) != 0) Press(focused);
        if ((pressed & 0x2000) != 0) Back(focused);
        if ((pressed & 0x0100) != 0) NextSection(-1);
        if ((pressed & 0x0200) != 0) NextSection(1);
    }
    void Move(UIElement focused,FocusNavigationDirection direction) {
        var combo = focused as ComboBox;
        if (combo != null && combo.IsDropDownOpen) return;
        if (focused == null) { MoveFocus(new TraversalRequest(FocusNavigationDirection.First)); return; }
        if (focused.MoveFocus(new TraversalRequest(direction))) return;
        bool forward = direction == FocusNavigationDirection.Down || direction == FocusNavigationDirection.Right;
        focused.MoveFocus(new TraversalRequest(forward ? FocusNavigationDirection.Next : FocusNavigationDirection.Previous));
    }
    void Press(UIElement focused) {
        var item = focused as ComboBoxItem;
        if (item != null) {
            item.IsSelected = true;
            var owner = ItemsControl.ItemsControlFromItemContainer(item) as ComboBox;
            if (owner != null) { owner.IsDropDownOpen = false; owner.Focus(); }
            return;
        }
        var combo = focused as ComboBox;
        if (combo != null) { combo.IsDropDownOpen = !combo.IsDropDownOpen; return; }
        if (focused is ButtonBase && focused.IsEnabled) {
            var source = PresentationSource.FromVisual(focused);
            if (source == null) return;
            focused.RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice,source,0,Key.Space) { RoutedEvent = Keyboard.KeyDownEvent });
            focused.RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice,source,0,Key.Space) { RoutedEvent = Keyboard.KeyUpEvent });
        }
    }
    void Back(UIElement focused) {
        var combo = focused as ComboBox;
        if (combo != null && combo.IsDropDownOpen) { combo.IsDropDownOpen = false; return; }
        var source = PresentationSource.FromVisual(this);
        if (source == null) return;
        var e = new KeyEventArgs(Keyboard.PrimaryDevice,source,0,Key.Escape) { RoutedEvent = Keyboard.PreviewKeyDownEvent };
        padSending = true;
        try { RaiseEvent(e); } finally { padSending = false; }
        if (!e.Handled && page != "library") Go("library");
    }
    void NextSection(int by) {
        if (page != "settings") return;
        var sections = Sections();
        int at = Math.Max(0,sections.IndexOf(section));
        section = sections[(at + by + sections.Count) % sections.Count];
        RenderPage(false);
    }
}

internal sealed class OptRow : Panel {
    internal FrameworkElement Head;
    const double Gap = 20, Below = 12, NameMost = 300;
    bool stacked;
    protected override Size MeasureOverride(Size available) {
        if (Children.Count == 0) return new Size();
        UIElement text = Children[0], control = Children.Count > 1 ? Children[1] : null;
        double w = available.Width;
        var free = new Size(Double.PositiveInfinity,Double.PositiveInfinity);
        if (control == null) { text.Measure(new Size(w,Double.PositiveInfinity)); stacked = false; return text.DesiredSize; }
        control.Measure(free);
        double cw = control.DesiredSize.Width, name = NameMost, whole = 0;
        if (Head != null) { Head.Measure(free); whole = Head.DesiredSize.Width; name = Math.Min(whole + 40,NameMost); }
        stacked = !Double.IsInfinity(w) && (cw + Gap + name > w || cw + Gap + whole > w);
        if (stacked) {
            text.Measure(new Size(w,Double.PositiveInfinity)); control.Measure(new Size(w,Double.PositiveInfinity));
            return new Size(w,text.DesiredSize.Height + Below + control.DesiredSize.Height);
        }
        text.Measure(new Size(Double.IsInfinity(w) ? Double.PositiveInfinity : Math.Max(0,w - cw - Gap),Double.PositiveInfinity));
        return new Size(Double.IsInfinity(w) ? text.DesiredSize.Width + Gap + cw : w,Math.Max(text.DesiredSize.Height,control.DesiredSize.Height));
    }
    protected override Size ArrangeOverride(Size final) {
        if (Children.Count == 0) return final;
        UIElement text = Children[0], control = Children.Count > 1 ? Children[1] : null;
        double w = final.Width, h = final.Height;
        Size dt = text.DesiredSize;
        if (control == null) { text.Arrange(new Rect(0,0,w,dt.Height)); return final; }
        Size dc = control.DesiredSize;
        if (stacked) {
            text.Arrange(new Rect(0,0,w,dt.Height));
            control.Arrange(new Rect(0,dt.Height + Below,Math.Min(w,dc.Width),dc.Height));
        } else {
            text.Arrange(new Rect(0,(h - dt.Height) / 2,Math.Max(0,w - dc.Width - Gap),dt.Height));
            control.Arrange(new Rect(Math.Max(0,w - dc.Width),(h - dc.Height) / 2,dc.Width,dc.Height));
        }
        return final;
    }
}
}
