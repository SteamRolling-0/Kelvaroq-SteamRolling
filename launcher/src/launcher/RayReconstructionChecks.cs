// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void RayReconstructionChecks(string root,string home) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("rayReconstruction: " + what); };
        need(When("dlss_rr") == "live","effect");
        need(ForcedReconstruction(" 1 ") == true && ForcedReconstruction("0") == false &&
            ForcedReconstruction(null) == null && ForcedReconstruction("auto") == null && ForcedReconstruction("on") == null,"override");
        need(ReconstructionBlock(false,false,"dxr",null) == "model_missing","model");
        need(ReconstructionBlock(true,true,"dxr",null) == "upscaler_not_dlss","console AA");
        need(ReconstructionBlock(true,false,"console",null) == null,"host RT");
        need(ReconstructionBlock(true,false,"off",null) == "rt_off","RT disabled");
        need(ReconstructionBlock(true,false,"dxr","driver_old") == "driver_old","driver");
        need(ReconstructionBlock(true,false,"dxr","rt_off") == null,"previous mode");
        string game = Path.Combine(root,"reconstruction");
        var g = GraphicsSettings.Ensure(game,"en");
        need(!g.RayReconstruction,"default");
        g.DlssPreset = "k"; g.RayReconstruction = true; g.Save(game,"launcher");
        g = GraphicsSettings.Load(game);
        need(g.RayReconstruction && g.DlssPreset == "k","saved choice");
        g.RayReconstruction = false; g.Save(game,"launcher");
        need(!GraphicsSettings.Load(game).RayReconstruction,"withdrawn");
        foreach (string code in Locale.Codes) {
            var words = GameMenu.Texts(code);
            string hint = words["menu.dlss_rr.help"];
            need(hint.Contains("14") && hint.Contains("11") && words["search.menu.dlss_rr"].Contains("dlss"),code);
        }
        UiContext();
        Motion.Still = true;
        var p = new Preferences { onboarded = true, language = "fr" };
        var shell = new Shell(home,p,true);
        shell.hardware = Hardware.Sample();
        shell.hardware.gpus[0].vendor = 0x10de;
        shell.hardware.gpus[0].name = "NVIDIA GeForce RTX 4070";
        shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
        shell.demoGraphics = g;
        g.DlssMode = "quality";
        Func<string,string,CheckBox> row = (up,rt) => {
            g.Upscaler = up; g.RayTracingMode = rt;
            shell.RenderPage(false);
            need(shell.lastPageFailure == null,"page");
            return Logical(shell.stage).OfType<CheckBox>().SingleOrDefault(x => NameOf(x) == shell.M("menu.dlss_rr"));
        };
        var available = row("dlss","dxr");
        need(available != null && available.IsEnabled && available.IsChecked == false,"DLSS");
        var blocked = row("dlss","off");
        need(blocked != null && !blocked.IsEnabled,"RT lock");
        need(row("fsr","dxr") == null,"FSR");
        Console.WriteLine("rayReconstruction: shared choice, locks and cost in seven languages");
    }
}
}
