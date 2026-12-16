// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    List<Display> displays;
    List<Display> Monitors() { return displays ?? (displays = demo ? Displays.Sample() : Displays.Read()); }
    Display GameMonitor(GraphicsSettings g) {
        var monitors = Monitors(); string device = g.DisplayValue("monitor") as string;
        return monitors.FirstOrDefault(m => m.Device == device) ?? monitors.FirstOrDefault();
    }
    void DisplayModeRow(Panel card,GraphicsSettings g,bool edit) {
        Opt(card,M("panel.display"),When("display.mode"),M("panel.help.display"),Segmented(M("panel.display"),new[]{T("modeBorderless"),T("modeWindowed")},
            Array.IndexOf(GraphicsSettings.DisplayModeChoices,GraphicsSettings.DisplayModeShown(g.DisplayValue("mode") as string)),
            i => { g.SetDisplay("mode",GraphicsSettings.DisplayModeChoices[i]); SaveGraphics(g); },edit),null,null,"display");
    }

    static bool ShapeOnMain(Display screen,string shape) {
        return Product.Enabled("KELVAROQ_SHAPE_ROW_MAIN") && ((screen != null && screen.Wide) || shape != "16:9");
    }

    void DisplayRows(Panel card,GraphicsSettings g,bool edit,Display current) {
        if (GraphicsSettings.TearingOffered) {
            string label = T("displayTearing");
            string forced = Environment.GetEnvironmentVariable("KELVAROQ_PRESENT_TEARING");
            bool locked = forced == "0" || forced == "1";
            Opt(card,label,When("display.tearing"),T("displayTearingHint"),Switch(label,locked ? forced == "1" : g.TearingAllowed,
                edit && !locked,v => { g.AllowTearing(v); SaveGraphics(g); }));
        }
        HdrRows(card,g,edit);
        if (current == null) { Row(card,T("displayMonitor"),T("displayNone")); return; }
        var monitors = Monitors();
        if (monitors.Count > 1)
            Opt(card,T("displayMonitor"),When("display.monitor"),null,Choices(T("displayMonitor"),
                monitors.Select((m,i) => (i + 1) + " · " + m.Name + " · " + m.Width + " × " + m.Height + (m.Primary ? " · " + T("primaryMonitor") : "")).ToArray(),
                monitors.IndexOf(current),i => {
                    g.SetDisplay("monitor",monitors[i].Primary ? null : monitors[i].Device);
                    g.SetDisplay("width",null); g.SetDisplay("height",null); g.SetDisplay("refresh",null);
                    g.SetDisplay("aspect",monitors[i].Wide ? (g.DisplayValue("aspect") ?? "wide") : null);
                    SaveGraphics(g); RefreshSection();
                },edit));
        var others = current.Sizes.Where(s => s.Key != current.Width || s.Value != current.Height).ToList();
        int? width = g.DisplayNumber("width"), height = g.DisplayNumber("height");
        bool chosen = OutputShapes.ChosenSize;
        bool native = width == current.Width && height == current.Height;
        if (chosen && width.HasValue && height.HasValue && !native && !others.Any(s => s.Key == width && s.Value == height))
            others.Add(new KeyValuePair<int,int>(width.Value,height.Value));
        int at = width.HasValue && height.HasValue ? others.FindIndex(s => s.Key == width.Value && s.Value == height.Value) + 1 : 0;
        var names = new[]{T("nativeSize",current.Width + " × " + current.Height)}.Concat(others.Select(s => s.Key + " × " + s.Value)).ToList();
        if (chosen) {
            names.Insert(0,M("menu.hint.default"));
            if (width.HasValue && height.HasValue) at++;
        }
        var details = Text(T("displayDetails",current.Refresh,current.Dpi * 100 / 96,current.Aspect),12.5,P("Faint"));
        details.Margin = new Thickness(0,4,0,0);
        Opt(card,T("displaySize"),When("display.width"),null,Choices(T("displaySize"),names.ToArray(),at,i => {
                int index = i - (chosen ? 1 : 0);
                var size = index < 0 ? null : index == 0 ? new[]{current.Width,current.Height}
                    : new[]{others[index - 1].Key,others[index - 1].Value};
                OutputShapes.ChooseDisplay(g,size,index == 0);
                SaveGraphics(g); RefreshSection();
            },edit),details);
    }

    void OutputShapeRows(Panel card,GraphicsSettings g,bool edit,Display screen,string shape) {
        string console = NextConsole(g);
        bool wide = screen != null && screen.Wide;
        int mw = screen != null ? screen.Width : 0, mh = screen != null ? screen.Height : 0;
        var plan = OutputShapes.Plan(g,console,mw,mh);
        bool screenShaped = OutputShapes.ScreenOutput(mw,mh) != null
            || (plan.Selected && OutputShapes.ScreenOutput(plan.Size[0],plan.Size[1]) != null);
        var shapes = OutputShapes.Shapes.Where(x => x == shape || x != "screen" || screenShaped).ToArray();
        if (shapes.Length > 1) {
            var picker = Segmented(M("menu.shape"),
                shapes.Select(x => M("menu.shape." + x.Replace(":","_"))).ToArray(),Math.Max(0,Array.IndexOf(shapes,shape)),
                i => { OutputShapes.SetShape(g,shapes[i]); SaveGraphics(g); RefreshSection(); },edit);
            var options = ((picker as Border).Child as Panel).Children.OfType<RadioButton>().ToList();
            for (int i = 0; i < shapes.Length && i < options.Count; i++) {
                string untested = OutputShapes.Untested(console,shapes[i]);
                if (untested == null || shapes[i] == shape) continue;
                options[i].IsEnabled = false;
                options[i].ToolTip = GameMenu.Format(M("resolution.untested"),ConsoleName(untested));
                ToolTipService.SetShowOnDisabled(options[i],true);
            }
            Opt(card,M("menu.shape"),When("display.shape"),M("menu.shape.help"),picker);
        }
        if (shape != "screen" && (wide || OutputShapes.ShapeOutput(shape,mw,mh) != null)) {
            string aspect = g.DisplayValue("aspect") as string ?? "wide";
            Opt(card,M("panel.aspect"),When("display.aspect"),M("panel.help.aspect"),Segmented(M("panel.aspect"),
                Enumerable.Range(0,GraphicsSettings.Fills.Length).Select(i => M("panel.aspects." + i)).ToArray(),Math.Max(0,Array.IndexOf(GraphicsSettings.Fills,aspect)),
                i => { g.SetDisplay("aspect",GraphicsSettings.Fills[i]); SaveGraphics(g); },edit));
            if (wide && shape == "16:9") {
                var use = Text(T("aspectUseShape"),12.5,P("Muted")); use.Margin = new Thickness(0,6,0,0); use.TextWrapping = TextWrapping.Wrap; card.Children.Add(use);
            }
        }
    }
}
}
