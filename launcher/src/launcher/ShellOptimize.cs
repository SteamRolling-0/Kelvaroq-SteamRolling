// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;

namespace Kelvaroq {
internal sealed partial class Shell {
    bool WideDisplay { get { var primary = Monitors().FirstOrDefault(m => m.Primary); return primary != null && primary.Wide; } }
    string Count(string key,int n) { return n == 1 ? T(key + "One") : T(key,n); }
    void ShowOptimize(Tuning t) {
        if (overlay == null || current == null) return;
        var game = current;
        var g = CurrentGraphics();
        bool wide = WideDisplay;
        var changes = Optimizer.Diff(t,g,game,prefs,wide);
        var proposals = Optimizer.Proposals(t,g);
        if (changes.Count == 0 && proposals.Count == 0) { RefreshSection(); return; }
        var shade = new Grid { Background = P("Shade") };
        StackPanel body;
        var card = FloatingCard(600,"Accent",out body);
        body.Children.Add(Heading(T("optTitle"),20,P("Ink")));
        var sub = Text(game.Title,13,P("Muted")); sub.Margin = new Thickness(0,4,0,14); body.Children.Add(sub);
        var picks = new List<KeyValuePair<CheckBox,TuneChange>>();
        Button apply = null;
        TextBlock generated = null; TuneChange generation = null;
        Action count = delegate {
            int on = picks.Count(x => x.Key.IsChecked == true);
            bool all = picks.Any(x => !x.Value.Proposal) && picks.All(x => x.Value.Proposal ? x.Key.IsChecked != true : x.Key.IsChecked == true);
            string says = all ? T("optApplyAll") : T("optApplySome");
            ((TextBlock)((StackPanel)apply.Content).Children[1]).Text = says; AutomationProperties.SetName(apply,says);
            apply.IsEnabled = on > 0;
            if (generated != null) generated.Text = ProposalReason(generation,ModeAfter(picks,g.DlssMode,t.DlssMode));
        };
        Action<CheckBox> toggled = box => {
            var mine = picks.First(x => x.Key == box).Value;
            if (box.IsChecked == true)
                foreach (var other in picks) if (other.Key != box && other.Value.Key == mine.Key) other.Key.IsChecked = false;
            count();
        };
        TextBlock reason;
        foreach (var change in changes) body.Children.Add(OptLine(change,true,toggled,picks,out reason));
        var same = Optimizer.Same(t,g,game,prefs,wide);
        if (same.Count > 0) {
            var s = Text(T("optSame",String.Join(", ",same.Select(OptLabel))),12.5,P("Faint"));
            s.Margin = new Thickness(0,12,0,0); body.Children.Add(s);
        }
        if (proposals.Count > 0) {
            var head = Text(T("optProposeHeading",t.Target.ToString("0",locale.Culture)),13,P("Muted"),600);
            head.Margin = new Thickness(0,20,0,4); body.Children.Add(head);
            foreach (var proposal in proposals) {
                body.Children.Add(OptLine(proposal,false,toggled,picks,out reason));
                if (proposal.Key == "frameGeneration") { generated = reason; generation = proposal; }
            }
        }
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,22,0,0) };
        Action close = delegate { overlay.Children.Remove(shade); };
        var cancel = Btn(T("cancel"),delegate { close(); },"Button");
        apply = Btn(T("optApplyAll"),delegate {
            var chosen = picks.Where(x => x.Key.IsChecked == true).Select(x => x.Value).ToList();
            close();
            ApplyOptimize(game,t,chosen,wide);
        },"Primary","\uE73E");
        apply.Margin = new Thickness(10,0,0,0);
        count();
        var guide = DocsButton("recommendations");
        if (guide != null) { guide.Margin = new Thickness(0,0,10,0); buttons.Children.Add(guide); }
        buttons.Children.Add(cancel); buttons.Children.Add(apply);
        body.Children.Add(buttons);
        shade.Children.Add(card);
        shade.PreviewKeyDown += (s,e) => { if (e.Key == Key.Escape) { close(); e.Handled = true; } };
        AutomationProperties.SetName(card,T("optTitle"));
        KeyboardNavigation.SetTabNavigation(card,KeyboardNavigationMode.Cycle);
        overlay.Children.Add(shade);
        Motion.Enter(card,12,0,200);
        if (!Motion.Still) Dispatcher.BeginInvoke(new Action(delegate { (apply.IsEnabled ? (UIElement)apply : cancel).Focus(); }),System.Windows.Threading.DispatcherPriority.Input);
    }
    Border OptLine(TuneChange c,bool ticked,Action<CheckBox> toggled,List<KeyValuePair<CheckBox,TuneChange>> picks,out TextBlock reason) {
        var line = new DockPanel { Margin = new Thickness(0,0,0,2) };
        var box = new CheckBox { Style = S("Check"), IsChecked = ticked, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,14,0), Tag = c };
        AutomationProperties.SetName(box,c.Proposal ? T("optProposeHeading",c.Target.ToString("0",locale.Culture)) + ", " + OptLabel(c.Key) : OptLabel(c.Key));
        box.Click += delegate { toggled(box); };
        DockPanel.SetDock(box,Dock.Left); line.Children.Add(box);
        var values = new TextBlock { TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Right, FontFamily = Mono, FontSize = 13 };
        values.Inlines.Add(new System.Windows.Documents.Run(OptValue(c.Key,c.Now)) { Foreground = P("Muted") });
        var arrow = Glyph("\uE72A",13,P("AccentLine")); arrow.Margin = new Thickness(10,0,10,0);
        values.Inlines.Add(new System.Windows.Documents.InlineUIContainer(arrow) { BaselineAlignment = BaselineAlignment.Center });
        values.Inlines.Add(new System.Windows.Documents.Run(OptValue(c.Key,c.Picked)) { Foreground = P("Ink"), FontWeight = FontWeight.FromOpenTypeWeight(600) });
        var name = new StackPanel();
        var label = Text(OptLabel(c.Key),14,P("Ink"),600); label.TextWrapping = TextWrapping.Wrap; name.Children.Add(label);
        string why = c.Proposal ? ProposalReason(c,null) : OptReason(c);
        reason = null;
        if (why != null) { var w = Text(why,12,P("Faint")); w.Margin = new Thickness(0,1,0,0); w.TextWrapping = TextWrapping.Wrap; name.Children.Add(w); reason = w; }
        var pair = new SideOrBelow(); pair.Children.Add(name); pair.Children.Add(values);
        line.Children.Add(pair);
        var hit = new Border { Child = line, Background = System.Windows.Media.Brushes.Transparent, Padding = new Thickness(0,9,0,9), Cursor = Cursors.Hand,
            BorderBrush = P("Edge"), BorderThickness = new Thickness(0,1,0,0) };
        hit.MouseLeftButtonUp += (s,e) => { if (!(e.OriginalSource is CheckBox) && !box.IsMouseOver) { box.IsChecked = box.IsChecked != true; toggled(box); } };
        picks.Add(new KeyValuePair<CheckBox,TuneChange>(box,c));
        return hit;
    }
    static string ModeAfter(List<KeyValuePair<CheckBox,TuneChange>> picks,string now,string picked) {
        var on = picks.Where(x => x.Value.Key == "upscalerMode" && x.Key.IsChecked == true).Select(x => x.Value).ToList();
        var proposal = on.FirstOrDefault(c => c.Proposal);
        return proposal != null ? (string)proposal.Picked : on.Count > 0 ? picked : now;
    }
    string ProposalReason(TuneChange c,string mode) {
        if (c.Key != "frameGeneration")
            return T(c.Reason == "measured" ? "optProposeMeasured" : "optProposeEstimated",c.BaseFps.ToString("0",locale.Culture),c.Target.ToString("0",locale.Culture));
        double b;
        if (mode == null || c.Bases == null || !c.Bases.TryGetValue(mode,out b)) b = c.BaseFps;
        return T("optProposeFg",(2 * b).ToString("0",locale.Culture),b.ToString("0",locale.Culture));
    }
    void ApplyOptimize(GameEntry game,Tuning t,List<TuneChange> chosen,bool wide) {
        if (chosen.Count == 0) return;
        var g = GraphicsFor(game);
        var before = Optimizer.Remember(g,game,prefs);
        Optimizer.Apply(chosen,t,g,game,prefs,wide);
        Persist(); SaveFor(game,g); UpdateStatus(); RefreshSection();
        LogImage("Optimize, " + String.Join(", ",chosen.Select(c => c.Proposal ? c.Key + " (proposed)" : c.Key).ToArray()),g);
        var undo = Btn(T("optUndo"),null,"Button","\uE777");
        Border notice = null;
        undo.Click += delegate { Guard(delegate {
            var now = GraphicsFor(game);
            Optimizer.Undo(before,now,game,prefs);
            Persist(); SaveFor(game,now); UpdateStatus(); RefreshSection();
            LogImage("Optimize undone",now);
            if (notice != null) Dismiss(notice);
            Toast(T("optUndone"),null,"info");
        }); };
        notice = Toast(Count("optDone",chosen.Count),null,"success",undo,true);
    }
    GraphicsSettings GraphicsFor(GameEntry game) {
        if (demo) return demoGraphics ?? (demoGraphics = GraphicsSettings.Defaults());
        string path = GraphicsSettings.PathIn(TitleHome(game));
        var g = GraphicsSettings.LoadFile(path);
        SayRefused(path,g);
        return g;
    }
    void SaveFor(GameEntry game,GraphicsSettings g) {
        if (demo) { demoGraphics = g; return; }
        try { g.Save(TitleHome(game),"launcher"); } finally { SharedWritten(); }
    }
    string OptLabel(string key) {
        switch (key) {
            case "console": return T("consoleProfile");
            case "upscaler": return T("upscaler");
            case "upscalerMode": return T("upscalerMode");
            case "resolution": return GameMenu.Label(Setting("resolution"),locale.Code,false);
            case "frameGeneration": return T("frameGen");
            case "frameGenerationAuto": return M(FgAuto.MenuKey);
            case "frameRate": return T("frameRate");
            case "rayTracing": return T("rayTracing");
            case "textureDetail": return T("textureDetail");
            case "reflex": { string maker = LatencyMaker(); return maker != null ? M(LowLatency.NameKey(maker)) : T("reflex"); }
            case "streamBudget": return T("streamBudget");
            case "cardBudget": return T("cardBudget");
            default: return T("displayTitle");
        }
    }
    string OptValue(string key,object value) {
        string s = value as string;
        switch (key) {
            case "console": return ConsoleName(s);
            case "upscaler": return s == "off" || s == null ? T("gameDefault") : s == "auto" ? T("optAuto") : s.ToUpperInvariant();
            case "upscalerMode": return DlssName(s);
            case "resolution": var size = OutputShapes.Parse(s); return size == null ? M("menu.hint.default") : SizeText(size);
            case "frameGeneration": return s == null || s == "off" ? T("off")
                : GeneratorName(s,current != null ? GraphicsFor(current).FrameGenerator : null) + (s == "dynamic" ? " · " + T("optDynamic") : " ×" + FrameGen.Multiplier(s));
            case "frameGenerationAuto": return value is bool && (bool)value ? T("on") : T("off");
            case "frameRate": return s == null ? T("gameDefault") : T("fps",s);
            case "rayTracing": return s == "dxr" ? T("on") : s == "off" ? T("off") : s == "console" ? T("rtConsole") : T("optAuto");
            case "textureDetail": int d = Convert.ToInt32(value); return T(d == 0 ? "textureFull" : d == 1 ? "textureDown1" : "textureDown2");
            case "reflex": return s == "on" ? T("on") : s == "boost" ? "Boost" : T("off");
            case "streamBudget": int sb = Convert.ToInt32(value); return sb == 0 ? T("budgetGame") : T("megabytes",sb.ToString("N0",locale.Culture));
            case "cardBudget": int cb = Convert.ToInt32(value); return VideoBudget.Wide
                ? (cb == 0 ? M("menu.prompts.auto") : BudgetText(cb))
                : cb == 0 ? T("budgetSystem") : T("megabytes",cb.ToString("N0",locale.Culture));
            default:
                var parts = (s ?? "borderless").Split(',');
                string mode = T(parts[0] == "windowed" ? "modeWindowed" : "modeBorderless");
                if (parts.Contains("wide")) mode = T("optDisplayWide",mode);
                return parts.Contains("own") ? T("optDisplayOwn",mode) : mode;
        }
    }
    string OptReason(TuneChange c) {
        var gpu = hardware == null ? null : hardware.Preferred;
        if (c.Reason == "goal") return T("optReasonGoal");
        if (Optimizer.ReasonOf(c,hardware) == "rebar") return T("optReasonRebar");
        if (c.Reason == "vram" && gpu != null && gpu.vram > 0) return T("optReasonVram",Hardware.GiB(gpu.vram));
        if (c.Reason == "ram" && hardware != null && hardware.ram.HasValue && hardware.ram.Value > 0) return T("optReasonRam",Hardware.GiB(hardware.ram.Value));
        if (c.Reason == "nvidia" && !(c.Key == "reflex" && LatencyMaker() != null)) return T("optReasonNvidia");
        if (c.Reason == "family" && c.Family != null) return T("optReasonFamily",c.Family);
        if (c.Reason == "laptop") return T("optReasonLaptop");
        if (c.Reason == "unmeasured") return T("optReasonUnmeasured");
        if ((c.Reason == "measured" || c.Reason == "estimated") && c.BaseFps > 0)
            return T(c.Reason == "measured" ? "optReasonMeasured" : "optReasonEstimated",c.BaseFps.ToString("0",locale.Culture),c.Target.ToString("0",locale.Culture));
        return null;
    }
}

internal sealed class SideOrBelow : Panel {
    const double Gap = 16, Below = 4;
    bool below;
    protected override Size MeasureOverride(Size available) {
        if (Children.Count < 2) return new Size();
        UIElement a = Children[0], b = Children[1];
        var free = new Size(double.PositiveInfinity,double.PositiveInfinity);
        a.Measure(free); b.Measure(free);
        double w = available.Width, both = a.DesiredSize.Width + Gap + b.DesiredSize.Width;
        below = !double.IsInfinity(w) && both > w;
        if (!below) return new Size(double.IsInfinity(w) ? both : w,Math.Max(a.DesiredSize.Height,b.DesiredSize.Height));
        var column = new Size(w,double.PositiveInfinity);
        a.Measure(column); b.Measure(column);
        return new Size(w,a.DesiredSize.Height + Below + b.DesiredSize.Height);
    }
    protected override Size ArrangeOverride(Size final) {
        if (Children.Count < 2) return final;
        UIElement a = Children[0], b = Children[1];
        double w = final.Width, h = final.Height;
        Size da = a.DesiredSize, db = b.DesiredSize;
        if (!below) {
            a.Arrange(new Rect(0,(h - da.Height) / 2,Math.Max(0,w - db.Width - Gap),da.Height));
            b.Arrange(new Rect(Math.Max(0,w - db.Width),(h - db.Height) / 2,db.Width,db.Height));
        } else {
            a.Arrange(new Rect(0,0,w,da.Height));
            b.Arrange(new Rect(Math.Max(0,w - db.Width),da.Height + Below,Math.Min(w,db.Width),db.Height));
        }
        return final;
    }
}
}
