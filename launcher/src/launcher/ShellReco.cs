// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal sealed partial class Shell {
    Dictionary<string,TuneChange> recoDiff;
    bool recoEdit;
    double recoAim;
    static readonly Dictionary<string,int> RecoPage = new Dictionary<string,int> {
        {"console",0},{"display",0},{"resolution",0},{"frameRate",0},{"textureDetail",0},{"upscaler",1},{"upscalerMode",1},{"frameGeneration",1},{"frameGenerationAuto",1},{"reflex",1},{"rayTracing",2} };

    void RecoBegin(GraphicsSettings g) {
        recoDiff = null; recoEdit = !g.ReadOnly; recoAim = 0;
        var t = TunedFor(current);
        if (t == null || current == null) return;
        recoDiff = Optimizer.Diff(t,g,current,prefs,WideDisplay).ToDictionary(c => c.Key);
        if (Optimizer.Proposals(t,g).Count > 0) recoAim = t.Target;
    }
    int RecoCount(int page) { return recoDiff == null ? 0 : recoDiff.Keys.Count(k => RecoPage.ContainsKey(k) && RecoPage[k] == page); }
    bool RecoDiffers(string key) { return key != null && recoDiff != null && recoDiff.ContainsKey(key); }
    string RecoDifferWords(int n) { return n == 1 ? M("menu.reco.differ_one") : GameMenu.Format(M("menu.reco.differ"),n.ToString(locale.Culture)); }
    Brush Faded(string key,double alpha) {
        var solid = P(key) as SolidColorBrush;
        return solid == null ? P(key) : Palette.Solid(solid.Color,alpha);
    }

    FrameworkElement RecoPill(bool edit) {
        if (recoDiff == null) return null;
        int n = recoDiff.Count;
        var row = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        if (n == 0) {
            var check = Glyph(Icons.Of("circle-check"),15,P("AccentLine")); check.Margin = new Thickness(0,0,8,0); check.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(check);
            row.Children.Add(Text(T("recoMatches"),12.5,P("Muted"),500));
            if (recoAim > 0) {
                var aim = Btn(T("optProposeOpen",recoAim.ToString("0",locale.Culture)),delegate { var t = TunedFor(current); if (t != null) ShowOptimize(t); },"Ghost",Icons.Of("gauge"));
                aim.Foreground = P("Ink"); aim.FontSize = 12.5; aim.MinHeight = 30; aim.Padding = new Thickness(12,0,12,0); aim.IsEnabled = edit && !working;
                row.Children.Add(new Border { BorderBrush = P("Edge"), BorderThickness = new Thickness(1,0,0,0), Margin = new Thickness(12,0,0,0), Child = aim });
            }
            var ok = new Border { BorderBrush = P("Edge"), BorderThickness = new Thickness(1), Padding = new Thickness(12,0,recoAim > 0 ? 0 : 12,0), MinHeight = 32, Child = row,
                VerticalAlignment = VerticalAlignment.Center };
            AutomationProperties.SetName(ok,T("recoMatches"));
            return ok;
        }
        string says = RecoDifferWords(n);
        var dot = Dot(P("Amber")); dot.Margin = new Thickness(12,0,8,0);
        row.Children.Add(dot);
        row.Children.Add(Text(says,12.5,P("Ink"),500));
        var restore = Btn(M("menu.reco.restore"),delegate { var t = TunedFor(current); if (t != null) ShowOptimize(t); },"Ghost",Icons.Of("rotate-ccw"));
        restore.Foreground = P("Ink"); restore.FontSize = 12.5; restore.MinHeight = 30; restore.Padding = new Thickness(12,0,12,0);
        restore.ToolTip = T("recoRestoreHint"); restore.IsEnabled = edit && !working;
        var split = new Border { BorderBrush = Faded("Amber",0.45), BorderThickness = new Thickness(1,0,0,0), Margin = new Thickness(10,0,0,0), Child = restore };
        row.Children.Add(split);
        var pill = new Border { Background = P("AmberSoft"), BorderBrush = Faded("Amber",0.45), BorderThickness = new Thickness(1), MinHeight = 32, Child = row,
            VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(pill,says);
        return pill;
    }

    UIElement RecoLine(string key) {
        TuneChange c;
        if (recoDiff == null || !recoDiff.TryGetValue(key,out c)) return null;
        var line = new WrapPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0,6,0,0), Background = Brushes.Transparent };
        var said = new TextBlock { FontSize = 12.5, VerticalAlignment = VerticalAlignment.Center, TextWrapping = TextWrapping.Wrap };
        said.Inlines.Add(new System.Windows.Documents.Run(T("recoPicked") + " ") { Foreground = P("Muted") });
        said.Inlines.Add(new System.Windows.Documents.Run(OptValue(key,c.Picked)) { FontFamily = Mono, Foreground = P("Ink"), FontWeight = FontWeight.FromOpenTypeWeight(600) });
        line.Children.Add(said);
        var apply = Btn(T("recoApply"),delegate {
            var t = TunedFor(current); if (t == null || current == null) return;
            ApplyOptimize(current,t,new List<TuneChange> { c },WideDisplay);
        },"Ghost");
        apply.Foreground = P("AccentLine"); apply.FontSize = 12.5; apply.MinHeight = 24; apply.Padding = new Thickness(8,0,8,0); apply.Margin = new Thickness(2,0,0,0);
        apply.IsEnabled = recoEdit && !working;
        AutomationProperties.SetName(apply,T("recoApply") + ": " + OptLabel(key) + ", " + OptValue(key,c.Picked));
        line.Children.Add(apply);
        string why = OptReason(c);
        if (why != null) line.ToolTip = why;
        return line;
    }
}
}
