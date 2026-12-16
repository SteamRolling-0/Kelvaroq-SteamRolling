// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal static class OutputSelectionChecks {
    static void Need(bool condition,string detail) {
        if (!condition) throw new InvalidOperationException("outputShapes: " + detail);
    }

    internal static void Run() {
        var g = GraphicsSettings.Defaults();
        OutputShapes.SetShape(g,"32:9");
        OutputShapes.SetSize(g,new[]{5120,1440});
        var old = OutputShapes.Plan(g,"series-s",7680,2160,false);
        Need(old.Size.SequenceEqual(new[]{7680,2160}) && !old.Selected,"monitor fallback");
        if (!OutputShapes.WideLinesWanted() || !OutputShapes.SnapWanted()) return;
        var small = OutputShapes.Plan(g,"series-s",7680,2160,true);
        Need(small.Size.SequenceEqual(new[]{5120,1440}) && small.Scene.SequenceEqual(small.Size),
            "5120x1440 on 7680x2160");
        Need(small.Stage.SequenceEqual(new[]{7680,2160}) && OutputShapes.UiPoolMiB(small.Scene,true,true,small.InterfaceStage(g)) == 188,
            "32:9 stage and pool");
        OutputShapes.SetWideUi(g,"centered");
        Need(small.InterfaceStage(g).SequenceEqual(new[]{3840,2160}),"centred interface");

        string[] cases = {
            "3440x1440 3440x1440 2560x1440 3440x1440 3440x968",
            "3440x1440 2560x1080 1920x1080 2560x1080 2560x720",
            "3440x1440 2560x1440 2560x1440 2560x1098 2560x720",
            "2560x1080 2560x1080 1920x1080 2560x1080 2560x720",
            "2560x1080 1920x1080 1920x1080 1920x824 2560x720",
            "5120x1440 5120x1440 2560x1440 3360x1440 5120x1440",
            "5120x1440 3840x1080 1920x1080 2520x1080 3840x1080",
            "7680x2160 7680x2160 3840x2160 5040x2160 7680x2160",
            "7680x2160 5120x1440 2560x1440 3360x1440 5120x1440",
            "3840x2160 3840x2160 3840x2160 3840x1646 3840x1080",
            "3840x2160 2560x1440 2560x1440 2560x1098 2560x720",
        };
        foreach (string row in cases) {
            var values = row.Split(' ').Select(OutputShapes.Parse).ToArray();
            var monitor = values[0];
            var size = values[1];
            foreach (string mode in new[]{"windowed","borderless"})
            foreach (string console in new[]{"series-s","series-x"})
            foreach (string shape in OutputShapes.Shapes)
            foreach (int? lines in new int?[]{null,720,1080,1440,2160}) {
                g = GraphicsSettings.Defaults();
                g.SetDisplay("mode",mode);
                g.SetDisplay("lines",lines);
                OutputShapes.SetSize(g,size);
                OutputShapes.SetShape(g,shape);
                var plan = OutputShapes.Plan(g,console,monitor[0],monitor[1],true);
                int[] scene = values[shape == "screen" ? 1 : shape == "16:9" ? 2 : shape == "21:9" ? 3 : 4];
                Need(plan.Selected && plan.Size.SequenceEqual(size) && plan.Scene.SequenceEqual(scene),
                    row + " " + console + " " + mode + " " + shape + " " + lines);
            }
        }
        if (!OutputShapes.ChosenSize) return;
        g = GraphicsSettings.Defaults();
        OutputShapes.SetShape(g,"21:9");
        g.SetDisplay("lines",1080);
        Need(OutputShapes.OutputOf(g,"series-x",3440,1440).SequenceEqual(new[]{2584,1080}),"saved lines");
        OutputShapes.ChooseDisplay(g,new[]{2560,1080},false);
        var chosen = OutputShapes.Plan(g,"series-x",3440,1440);
        Need(chosen.Stage.SequenceEqual(new[]{5120,2160}) && chosen.Scene.SequenceEqual(new[]{2560,1080}),"snap to selected size");
        OutputShapes.ChooseDisplay(g,new[]{3440,1440},true);
        Need(g.DisplayNumber("width") == 3440 && g.DisplayNumber("height") == 1440 && !OutputShapes.LinesOf(g).HasValue,"native pair");
        OutputShapes.SetShape(g,"32:9");
        Need(OutputShapes.OutputOf(g,"series-x",3440,1440).SequenceEqual(new[]{3440,1440}),"shape preserves size");
        OutputShapes.ChooseResolution(g,null,new[]{7680,2160},1440);
        string home = Files.Unique(Path.GetTempPath());
        Directory.CreateDirectory(home);
        try {
            g.Save(home,"launcher");
            var read = GraphicsSettings.Load(home);
            Need(OutputShapes.OutputOf(read,"series-x",7680,2160).SequenceEqual(new[]{5120,1440})
                && OutputShapes.LinesOf(read) == 1440 && read.DisplayNumber("width") == 5120,"saved wide selection");
        } finally { Files.RemoveTree(home); }
        OutputShapes.ChooseResolution(g,"2560x1440",null,null);
        OutputShapes.SetShape(g,"21:9");
        Need(OutputShapes.OutputOf(g,"series-s",3440,1440).SequenceEqual(new[]{2560,1440}),"listed size survives shape change");
        Console.WriteLine("outputShapes: 880 display selections");
    }
}
}
