// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal static partial class Demo {
    internal const string RebarCase = "rtx3060ti-8gb-norebar";
    internal static List<ReasonCase> ReasonCases() {
        var list = new List<ReasonCase>();
        Func<string,ReasonCase> add = name => { var c = new ReasonCase { Name = name, Page = 1 }; list.Add(c); return c; };
        foreach (int? code in new int?[]{4,2,null}) {
            var c = add("rtx3060-sl" + (code.HasValue ? code.Value.ToString(System.Globalization.CultureInfo.InvariantCulture) : "none"));
            c.Hardware = Pc("NVIDIA GeForce RTX 3060",0x10de,8,16,"32.0.15.6094",11,true);
            c.Caps = GameCaps("rtx30",8192,"3.1.4");
            SetGenerator(c.Caps,"dlss",false,code.HasValue ? "route_failed" : null);
            SetRoute(c.Caps,"failed","streamline_refused",code);
            c.Graphics = Settings("dlss","2x",null); DlssFgRtx2030.Set(c.Graphics,true);
        }
        foreach (bool low in new[]{false,true}) {
            var c = add(low ? "rtx4060-laptop-lowbase" : "rtx4060-laptop");
            c.Hardware = Pc("NVIDIA GeForce RTX 4060 Laptop GPU",0x10de,8,16,"32.0.16.2147",11,true);
            c.Caps = GameCaps("rtx40",8192,"3.1.4");
            SetRunning(c.Caps,low ? null : "dlss","2x");
            if (low) SetAuto(c.Caps,"suspended","low_base",22.4);
            c.Graphics = Settings("dlss","2x","dlss");
        }
        var rx6600 = add("rx6600-fsr3");
        rx6600.Hardware = Pc("AMD Radeon RX 6600",0x1002,8,16,"32.0.21045.29003",11,true);
        rx6600.Caps = GameCaps("amd",8192,"3.1.4");
        rx6600.Graphics = Settings("fsr","off",null);
        foreach (string served in new[]{"4.0.2","3.1.4"}) {
            var c = add(served.StartsWith("4") ? "rx9070xt-fsr4" : "rx9070xt-fsr3");
            c.Hardware = Pc("AMD Radeon RX 9070 XT",0x1002,16,16,"32.0.21030.1013",11,true);
            c.Caps = GameCaps("amd",16384,served);
            c.Graphics = Settings("fsr","off",null);
        }
        var notOffered = add("rx6600-fsr4-notoffered");
        notOffered.Hardware = Pc("AMD Radeon RX 6600",0x1002,8,16,"32.0.21045.29003",11,true);
        notOffered.Caps = GameCaps("amd",8192,"3.1.6"); SetFsr4(notOffered.Caps,false,"3.1.6","not_offered");
        notOffered.Graphics = Settings("fsr","off",null);
        var offered = add("rx9070xt-fsr4-offered");
        offered.Hardware = Pc("AMD Radeon RX 9070 XT",0x1002,16,16,"32.0.21030.1013",11,true);
        offered.Caps = GameCaps("amd",16384,"4.1.2"); SetFsr4(offered.Caps,true,"4.1.2",null);
        offered.Graphics = Settings("fsr","off",null);
        var rx7800 = add("rx7800xt-fsr3");
        rx7800.Hardware = Pc("AMD Radeon RX 7800 XT",0x1002,16,32,"32.0.32029.2010",11,true);
        rx7800.Caps = GameCaps("amd",16384,"3.1.4");
        rx7800.Graphics = Settings("fsr","off",null);
        var arc = add("arc-b580-xess");
        arc.Hardware = Pc("Intel Arc B580 Graphics",0x8086,12,32,"32.0.101.6297",11,true);
        arc.Caps = GameCaps("intel",12288,"3.1.4");
        SetRunning(arc.Caps,"fsr","2x");
        arc.Graphics = Settings("xess","2x","xess");
        var six = add("rtx2060-6gb-norebar");
        six.Hardware = Pc("NVIDIA GeForce RTX 2060",0x10de,6,16,"32.0.15.6094",11,false);
        six.Page = 0; six.Graphics = Settings("dlss","off",null);
        var eight = add(RebarCase);
        eight.Hardware = Pc("NVIDIA GeForce RTX 3060 Ti",0x10de,8,16,"32.0.15.6094",11,false);
        eight.Page = 0; eight.Graphics = Settings("dlss","off",null);
        var hags = add("rtx4070-hags");
        hags.Hardware = Pc("NVIDIA GeForce RTX 4070",0x10de,12,32,"32.0.16.2147",11,true);
        hags.Caps = GameCaps("rtx40",12288,"3.1.4");
        SetGenerator(hags.Caps,"dlss",false,"hags_off"); SetOs(hags.Caps,false,true);
        hags.Graphics = Settings("dlss","2x",null);
        var notAsked = add("rtx4070-notasked");
        notAsked.Hardware = Pc("NVIDIA GeForce RTX 4070",0x10de,12,32,"32.0.16.2147",11,true);
        notAsked.Caps = GameCaps("rtx40",12288,null);
        SetGenerator(notAsked.Caps,"dlss",false,"not_asked"); SetGenerator(notAsked.Caps,"fsr",false,"not_asked");
        notAsked.Graphics = Settings("dlss","2x","dlss");
        foreach (string word in new[]{"driver_too_old",null}) {
            var c = add(word == null ? "rtx4070-noword" : "rtx4070-driver");
            c.Hardware = Pc("NVIDIA GeForce RTX 4070",0x10de,12,32,"32.0.15.5612",11,true);
            c.Caps = GameCaps("rtx40",12288,"3.1.4");
            SetGenerator(c.Caps,"dlss",false,word);
            c.Graphics = Settings("dlss","2x",null);
        }
        var ffx = add("rx7600-ffx-missing");
        ffx.Hardware = Pc("AMD Radeon RX 7600",0x1002,8,16,"32.0.32029.2010",11,true);
        ffx.Caps = GameCaps("amd",8192,"3.1.4");
        SetGenerator(ffx.Caps,"fsr",false,"ffx_missing");
        ffx.Graphics = Settings("fsr","2x","fsr");
        var nodxr = add("rx5700xt-nodxr");
        nodxr.Hardware = Pc("AMD Radeon RX 5700 XT",0x1002,8,16,"32.0.21045.29003",0,true);
        nodxr.Caps = GameCaps("amd",8192,"3.1.4");
        SetOs(nodxr.Caps,true,false);
        nodxr.Page = 2; nodxr.Graphics = Settings("fsr","off",null);
        var refusedDxr = add("rtx4070-dxrrefused");
        refusedDxr.Hardware = Pc("NVIDIA GeForce RTX 4070",0x10de,12,32,"32.0.16.2147",11,true);
        refusedDxr.Caps = GameCaps("rtx40",12288,"3.1.4");
        SetOs(refusedDxr.Caps,true,false);
        refusedDxr.Page = 2; refusedDxr.Graphics = Settings("dlss","off",null);
        return list;
    }
    static Hardware Pc(string name,int vendor,long vramGiB,long ramGiB,string driver,int dxr,bool rebar) {
        var h = Hardware.Sample();
        var g = h.gpus[0];
        g.name = name; g.vendor = vendor; g.vram = vramGiB << 30; g.budget = (vramGiB << 30) - (512L << 20); g.driver = driver; g.dxr = dxr;
        g.cpu_visible = rebar ? g.vram : 256L << 20; g.upload_heap = rebar;
        h.ram = ramGiB << 30;
        return h;
    }
    static GraphicsSettings Settings(string upscaler,string frameGeneration,string generator) {
        var g = GraphicsSettings.Defaults();
        g.Upscaler = upscaler; g.FrameGeneration = frameGeneration; g.FrameGenerator = generator;
        return g;
    }
    internal static Dictionary<string,object> GameCaps(string tier,int videoMemoryMb,string fsrVersion) {
        bool dlss = tier == "rtx40" || tier == "rtx50";
        Func<bool,string,Dictionary<string,object>> offer = (there,version) => version == null && !there
            ? new Dictionary<string,object> { {"available",null}, {"reason",null}, {"reason_id","not_asked"}, {"version",null} }
            : new Dictionary<string,object> { {"available",there}, {"reason",there ? null : "not on this card"}, {"reason_id",null}, {"version",there ? version : null} };
        var caps = new Dictionary<string,object> {
            {"format","kelvaroq-capabilities"}, {"version",1}, {"card",new Dictionary<string,object> { {"tier",tier}, {"video_memory_mb",videoMemoryMb} }},
            {"frame_generation",new Dictionary<string,object> { {"engine_choice",dlss ? "dlss" : "fsr"}, {"running",null}, {"reflex_forced",true},
                {"generators",new Dictionary<string,object> { {"dlss",Generator(dlss,dlss ? null : "ngx_not_ready")}, {"fsr",Generator(true,null)} }} }},
            {"upscalers",new Dictionary<string,object> { {"dlss",offer(tier.StartsWith("rtx"),"310.2.1")}, {"fsr",offer(fsrVersion != null,fsrVersion)}, {"xess",offer(true,"2.0.1")} }},
            {"os",new Dictionary<string,object> { {"build",26100}, {"hags_enabled",true}, {"checks",new Dictionary<string,object> { {"raytracing_1_1",true}, {"hags",true} }} }} };
        return caps;
    }
    static Dictionary<string,object> Generator(bool available,string reasonId) {
        var multipliers = new Dictionary<string,object>();
        foreach (var c in FrameGen.Choices.Where(x => x != "off")) {
            bool accepted = available && c == "2x";
            multipliers[c] = new Dictionary<string,object> { {"accepted",accepted}, {"reason",accepted ? null : "not offered"}, {"warning",false}, {"warnings",new object[0]} };
        }
        return new Dictionary<string,object> { {"available",available}, {"reason",available ? null : "the engine's words for " + (reasonId ?? "a refusal")},
            {"reason_id",available ? null : reasonId}, {"most",available ? "2x" : null}, {"multipliers",multipliers} };
    }
    static Dictionary<string,object> Block(Dictionary<string,object> caps,string name) { return (Dictionary<string,object>)caps[name]; }
    internal static void SetGenerator(Dictionary<string,object> caps,string name,bool available,string reasonId) {
        ((Dictionary<string,object>)Block(caps,"frame_generation")["generators"])[name] = Generator(available,reasonId);
    }
    internal static void SetRoute(Dictionary<string,object> caps,string state,string reasonId,int? slResult) {
        var route = new Dictionary<string,object> { {"setting",true}, {"state",state}, {"reason_id",reasonId}, {"reason","the engine's words for " + reasonId},
            {"tier","rtx30"}, {"most",state == "on" ? RouteMost : null}, {"experimental",true} };
        if (slResult.HasValue) route["sl_result"] = slResult.Value;
        caps[DlssFgRtx2030.Field] = route;
    }
    internal static void SetRunning(Dictionary<string,object> caps,string generator,string multiplier) {
        Block(caps,"frame_generation")["running"] = generator == null ? null
            : new Dictionary<string,object> { {"generator",generator}, {"multiplier",multiplier}, {"dynamic",false} };
    }
    internal static void SetFsr4(Dictionary<string,object> caps,bool offered,string served,string reasonId) {
        ((Dictionary<string,object>)Block(caps,"upscalers")["fsr"])["fsr4"] = new Dictionary<string,object> { {"offered",offered}, {"served",served}, {"reason_id",reasonId} };
    }
    internal static void SetAuto(Dictionary<string,object> caps,string state,string reasonId,double? baseFps) {
        Block(caps,"frame_generation")["auto"] = new Dictionary<string,object> { {"setting",true}, {"state",state}, {"reason_id",reasonId},
            {"base_fps",baseFps}, {"suspended_s",state == "suspended" ? 42 : 0} };
    }
    internal static void SetOs(Dictionary<string,object> caps,bool hags,bool raytracing11) {
        var os = Block(caps,"os");
        os["hags_enabled"] = hags;
        ((Dictionary<string,object>)os["checks"])["hags"] = hags;
        ((Dictionary<string,object>)os["checks"])["raytracing_1_1"] = raytracing11;
    }
}

internal sealed class ReasonCase {
    internal string Name;
    internal Hardware Hardware;
    internal Dictionary<string,object> Caps;
    internal GraphicsSettings Graphics;
    internal int Page;
}
}
