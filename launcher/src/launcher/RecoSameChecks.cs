// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class RecoSameChecks {
    internal static Tuning Tuned() {
        var h = Hardware.Sample();
        h.gpus[0].name = "NVIDIA GeForce RTX 4070"; h.gpus[0].dxr = 11;
        return Tuning.For(h,false);
    }

    internal static void Run() {
        var failures = new List<string>();
        Action<bool,string> check = (ok,what) => { if (!ok) failures.Add(what); };
        var t = Tuned();
        check(t != null && t.RayTracing,"the card: a Tuning with ray tracing on (DXR 1.1)");
        if (t != null) {
            var game = new GameEntry { console = "series-x", shaders = "ready", prepared = 100 };
            var p = new Preferences();
            foreach (string written in new string[]{ null, "dxr", "off" }) {
                var g = GraphicsSettings.Defaults();
                g.RayTracingMode = written;
                bool diff = Optimizer.Diff(t,g,game,p,false).Any(c => c.Key == "rayTracing");
                bool same = Optimizer.Same(t,g,game,p,false).Contains("rayTracing");
                string what = "ray_tracing_mode " + (written ?? "absent");
                if (written == "off") check(diff && !same,what + ": a difference, not the same");
                else check(!diff && same,what + ": not a difference, the same (diff " + diff + ", same " + same + ")");
            }
        }
        var noRt = new Tuning { Tier = "low", Console = "series-s", Upscaler = "dlss", DlssMode = "performance", Reflex = "on", FrameRate = "30", TextureDetail = 0, RayTracing = false };
        foreach (string written in new string[]{ null, "dxr", "off" }) {
            var g = GraphicsSettings.Defaults(); g.Recommend(noRt); g.RayTracingMode = written;
            bool heavier = Optimizer.HeavierSettings(noRt,g,0).Contains("rayTracing");
            check(heavier == (written != "off"),"heavier settings, ray_tracing_mode " + (written ?? "absent") + ": rayTracing " + (heavier ? "listed" : "not listed"));
        }
        if (failures.Count > 0) throw new InvalidOperationException("recoSame: " + String.Join("; ",failures));
        Console.WriteLine("recoSame: a file without ray_tracing_mode (DXR by default) or with dxr is no difference from the recommendation on a DXR 1.1 card, off is");
    }
}

internal sealed partial class Shell {
    internal static void RecoSameRowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        var failures = new List<string>();
        foreach (string code in new[]{"en","fr"}) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            string prefix = shell.T("recoApply") + ": " + shell.OptLabel("rayTracing");
            foreach (string written in new string[]{ null, "dxr", "off" }) {
                var g = GraphicsSettings.Defaults();
                g.RayTracingMode = written;
                shell.hardware = Hardware.Sample();
                shell.hardware.gpus[0].name = "NVIDIA GeForce RTX 4070"; shell.hardware.gpus[0].dxr = 11;
                shell.demoGraphics = g;
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 2;
                shell.advancedOpen.Clear(); shell.unavailableOpen.Clear();
                shell.lastPageFailure = null;
                shell.RenderPage(false);
                string what = code + ", ray_tracing_mode " + (written ?? "absent");
                if (shell.lastPageFailure != null) { failures.Add(what + ": the page failed (" + shell.lastPageFailure.Message + ")"); continue; }
                bool apply = Logical(shell.stage).OfType<Button>().Any(b => NameOf(b).StartsWith(prefix,StringComparison.Ordinal));
                if (written == "off") { if (!apply) failures.Add(what + ": no Apply under the row"); }
                else if (apply) failures.Add(what + ": an Apply under the row");
            }
        }
        if (failures.Count > 0) throw new InvalidOperationException("recoSame: " + String.Join("; ",failures));
    }
}
}
