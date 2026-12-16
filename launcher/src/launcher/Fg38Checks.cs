// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal static class Fg38Checks {
    internal static void Run() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("fg38: " + what); };
        Func<string,string,string,Dictionary<string,object>> caps = (state,id,extra) => Files.Json.Deserialize<Dictionary<string,object>>(
            "{\"" + DlssFgRtx2030.Field + "\":{\"state\":\"" + state + "\",\"reason_id\":\"" + id + "\"" + extra + "}}");
        var refused = caps("failed","streamline_refused",",\"step\":\"no_interposer\",\"display_elsewhere\":true");
        need(DlssFgRtx2030Report.From(refused).DisplayElsewhere == true,"the report reads it");

        Func<string,int,Tuning> tuning = (name,vendor) => {
            var h = Hardware.Sample();
            h.gpus[0].name = name; h.gpus[0].vendor = vendor; h.gpus[0].vram = 8L << 30;
            return Tuning.For(h,true);
        };
        foreach (string name in new[]{"NVIDIA GeForce RTX 3070 Ti Laptop GPU","NVIDIA GeForce RTX 2060","NVIDIA GeForce RTX 3060"})
            need(tuning(name,0x10de).FrameGenerator == "fsr",name + ": FSR picked");
        foreach (string name in new[]{"NVIDIA GeForce RTX 4070","NVIDIA GeForce RTX 5080"}) need(tuning(name,0x10de).FrameGenerator == null,name + ": the engine picks");
        need(tuning("AMD Radeon RX 7800 XT",0x1002).FrameGenerator == null,"a Radeon: the engine picks");
        var noFsr = Hardware.Sample(); noFsr.gpus[0].name = "NVIDIA GeForce RTX 3070"; noFsr.gpus[0].vram = 8L << 30;
        need(Tuning.For(noFsr,false).FrameGenerator == null,"no FSR in the package: none picked");

        var t = tuning("NVIDIA GeForce RTX 3070 Ti Laptop GPU",0x10de);
        Func<GraphicsSettings> cut = () => { var x = GraphicsSettings.Defaults(); DlssFgRtx2030.Set(x,false); return x; };
        var g = cut();
        g.Recommend(t);
        need(g.FrameGenerator == "fsr","the recommended settings, the option off: FSR as the generator");
        var byDefault = GraphicsSettings.Defaults(); byDefault.Recommend(t);
        need(DlssFgRtx2030.On(byDefault) && byDefault.FrameGenerator == null,"the recommended settings by default (the option on): DLSS left to the engine");
        var other = cut(); other.Recommend(tuning("NVIDIA GeForce RTX 4070",0x10de));
        need(other.FrameGenerator == null,"an RTX 40: untouched");
        g.FrameGenerator = "xess"; g.ResetImage(t);
        need(g.FrameGenerator == "fsr","the image group's reset, the option off: FSR");
        var reset = GraphicsSettings.Defaults(); reset.FrameGenerator = "xess"; reset.ResetImage(t);
        need(reset.FrameGenerator == null,"the reset with the option on: the engine's");

        var p = new Preferences();
        var none = new List<TuneChange>();
        var left = cut(); Optimizer.Apply(none,t,left,null,p,false);
        need(left.FrameGenerator == "fsr","Optimize, the option off: FSR where the player named none");
        var named = cut(); named.FrameGenerator = "xess"; Optimizer.Apply(none,t,named,null,p,false);
        need(named.FrameGenerator == "xess","Optimize: a generator the player named stays, frame generation not asked");
        Optimizer.Apply(new List<TuneChange>{ new TuneChange { Key = "frameGeneration", Now = "off", Picked = "2x" } },t,named,null,p,false);
        need(named.FrameGenerator == "fsr","Optimize, the option off: frame generation picked, the generator with it");
        var unofficial = GraphicsSettings.Defaults(); Optimizer.Apply(none,t,unofficial,null,p,false);
        need(unofficial.FrameGenerator == null,"Optimize, the option on by default: DLSS");
        var fast = GraphicsSettings.Defaults(); Optimizer.Apply(none,tuning("NVIDIA GeForce RTX 4070",0x10de),fast,null,p,false);
        need(fast.FrameGenerator == null,"Optimize: an RTX 40 untouched");

        foreach (string code in Locale.Codes) {
            var l = new Locale(code); var en = new Locale("en");
            need(l.T("gpuEngineUses","X").Contains("X") && (code == "en" || l.T("gpuEngineUses","X") != en.T("gpuEngineUses","X")),code + ": gpuEngineUses");
            foreach (string key in new[]{"panel.adv.rendered","panel.warn.vram_full","panel.fg_suspended","panel.fg_suspended.low_base","panel.fg_suspended.vram"}) {
                string said = GameMenu.Text(code,key);
                need(!String.IsNullOrEmpty(said) && said != key,code + ": " + key);
            }
            string slText = l.T("fgNoDlssStreamline");
            need(slText.Length > 40 && slText.Length <= 170 && !slText.Contains("Streamline") && slText.Contains("DLSS") && slText.Contains("FSR") && (code == "en" || slText != en.T("fgNoDlssStreamline")),code + ": fgNoDlssStreamline");
            need(GameMenu.Text("en","panel.adv.rendered") == "base" && GameMenu.Text("en","panel.fg_suspended.low_base").Contains("{0}"),"the engine's words in English");
        }
        Console.WriteLine("fg38: the report's display_elsewhere, FSR x2 on an RTX 20 or 30 with the unofficial option off and in Optimize, the engine's pick with it on"
            + " (the default), the engine's texts, the hybrid laptop's line");
    }
}
}
