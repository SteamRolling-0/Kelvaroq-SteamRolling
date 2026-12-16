// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class ConfigReasonsChecks {
    static readonly List<string> Failures = new List<string>();
    static readonly List<Reason> Seen = new List<Reason>();
    internal static void Need(bool ok,string rule,string what) {
        if (ok) return;
        string line = "configReasons: [" + rule + "] " + what;
        Failures.Add(line);
        Console.WriteLine("FAILED " + line);
    }
    internal static void Part(string rule,Action part) {
        try { part(); } catch (Exception e) {
            if (e is OutOfMemoryException || e is StackOverflowException) throw;
            Need(false,rule,"threw " + e.GetType().Name + ": " + e.Message);
        }
    }
    internal static void Run(string home) {
        Failures.Clear(); Seen.Clear();
        Part("fsr4",Fsr4);
        Part("sl",Streamline);
        Part("fsr2",Fsr2);
        Part("laptop",Laptop);
        Part("hags",Hags);
        Part("notAsked",NotAsked);
        Part("component",Component);
        Part("xess",Xess);
        Part("rebar",Rebar);
        Part("dxr",Dxr);
        Part("auto",Auto);
        Part("lock",Locks);
        Part("texts",Texts);
        Part("place",delegate { Shell.ConfigReasonsWindowChecks(home); });
        if (Failures.Count > 0) throw new InvalidOperationException("configReasons: " + Failures.Count + " failed; the first: " + Failures[0]);
        Console.WriteLine("configReasons: " + Demo.ReasonCases().Count + " typical PCs and their variants: FSR 4 by series and the driver, Streamline's cause by group,"
            + " FSR ×2 only with the engine's word, no refusal from a laptop's name, the scheduler and what generates meanwhile, not_asked checked at the next game,"
            + " the component missing, XeSS at the next start, ReBAR only where it lowered a value (rows and Optimize), DXR 1.1 by the engine's word, the automatic"
            + " mode's suspension, the locks by the engine's words and without them; " + Seen.Count + " reasons in " + Locale.Codes.Length + " languages, under their rows");
    }

    internal static readonly Dictionary<string,string[][]> Expected = new Dictionary<string,string[][]> {
        {"rtx3060-sl4",new[]{new[]{"dlssFgRefused","dlssSrKept","fgCause","slHags","fgFsr2Available"}}},
        {"rtx3060-sl2",new[]{new[]{"dlssFgDriverRefused","dlssSrKept","fgCause","slDriverVersion","fgFsr2Available"}}},
        {"rtx3060-slnone",new[]{new[]{"dlssFgRefused","dlssSrKept","fgFsr2Available"}}},
        {"rtx4060-laptop",new string[0][]},
        {"rtx4060-laptop-lowbase",new[]{new[]{"fgAutoBaseLaptop","fgAutoSuspendedBase"}}},
        {"rx6600-fsr3",new[]{new[]{"fsr4Here"}}},
        {"rx9070xt-fsr4",new string[0][]},
        {"rx9070xt-fsr3",new[]{new[]{"fsr4Driver"}}},
        {"rx6600-fsr4-notoffered",new[]{new[]{"fsr4Here"}}},
        {"rx9070xt-fsr4-offered",new string[0][]},
        {"rx7800xt-fsr3",new[]{new[]{"fsr4Here"}}},
        {"arc-b580-xess",new[]{new[]{"xessCheckedNext","fgActiveGenerator"}}},
        {"rtx2060-6gb-norebar",new string[0][]},
        {Demo.RebarCase,new[]{new[]{"rebarLowered"}}},
        {"rtx4070-hags",new[]{new[]{"fgHagsOff","fgFallbackActive","fgHagsWhere"}}},
        {"rtx4070-notasked",new[]{new[]{"checkedNextGame"}}},
        {"rtx4070-driver",new string[0][]},
        {"rtx4070-noword",new string[0][]},
        {"rx7600-ffx-missing",new[]{new[]{"componentMissing","fgWithoutGeneration"},new[]{"fsr4Here"}}},
        {"rx5700xt-nodxr",new string[0][]},
        {"rtx4070-dxrrefused",new[]{new[]{"rtNeedsDxr11","rtStartsWithout"}}},
    };
    internal static readonly Dictionary<string,string> RuleOf = new Dictionary<string,string> {
        {"rtx3060-sl4","sl"}, {"rtx3060-sl2","sl"}, {"rtx3060-slnone","route"}, {"rtx4060-laptop","laptop"}, {"rtx4060-laptop-lowbase","auto"},
        {"rx6600-fsr3","fsr4"}, {"rx9070xt-fsr4","fsr4"}, {"rx9070xt-fsr3","fsr4"}, {"rx6600-fsr4-notoffered","fsr4"}, {"rx9070xt-fsr4-offered","fsr4"}, {"rx7800xt-fsr3","fsr4"}, {"arc-b580-xess","xess"},
        {"rtx2060-6gb-norebar","rebar"}, {Demo.RebarCase,"rebar"}, {"rtx4070-hags","hags"}, {"rtx4070-notasked","notAsked"}, {"rtx4070-driver","lock"},
        {"rtx4070-noword","lock"}, {"rx7600-ffx-missing","component"}, {"rx5700xt-nodxr","dxr"},
        {"rtx4070-dxrrefused","dxr"},
    };
    internal static ReasonCase Case(string name) { return Demo.ReasonCases().First(c => c.Name == name); }
    static Gpu GpuOf(ReasonCase c) { return c.Hardware.Preferred; }
    static Reason R(Reason r) { if (r != null) Seen.Add(r); return r; }
    static bool Keys(Reason r,params string[] keys) { return r != null && r.Keys.SequenceEqual(keys); }
    static string Said(Reason r) { return r == null ? "nothing" : String.Join(",",r.Keys); }
    static FrameGen Offer(ReasonCase c) {
        var f = FrameGen.From(c.Caps) ?? FrameGen.For(GpuOf(c),true,null);
        f.RouteNext(DlssFgRtx2030.On(c.Graphics),true);
        f.XessNext(true);
        return f;
    }

    static void Fsr4() {
        Func<ReasonCase,Reason> of = c => R(ConfigReasons.Fsr4(GpuOf(c),c.Caps,c.Graphics.Upscaler));
        Need(Keys(of(Case("rx6600-fsr3")),"fsr4Here"),"fsr4","RX 6600, FSR 3.1.4 served: the configuration, never the card");
        var rx5700 = Case("rx6600-fsr3"); rx5700.Hardware = Case("rx5700xt-nodxr").Hardware;
        Need(Keys(of(rx5700),"fsr4Card"),"fsr4","RX 5700 XT, FSR 3.1.4 served: this card does not take FSR 4");
        Need(of(Case("rx9070xt-fsr4")) == null,"fsr4","RX 9070 XT, FSR 4.0.2 served: nothing");
        var driver = of(Case("rx9070xt-fsr3"));
        Need(Keys(driver,"fsr4Driver") && driver.Parts[0].Args[0] as string == "32.0.21030.1013" && driver.Parts[0].Args[1] as string == "3.1.4",
            "fsr4","RX 9070 XT, FSR 3.1.4 served: the driver named, then the version served (" + Said(driver) + ")");
        Need(Keys(of(Case("rx7800xt-fsr3")),"fsr4Here"),"fsr4","RX 7800 XT: no incompatibility confirmed, the configuration");
        var noDriver = Case("rx9070xt-fsr3"); noDriver.Hardware.Preferred.driver = null;
        Need(Keys(of(noDriver),"fsr4DriverUnread"),"fsr4","RX 9070 XT without a driver read: the driver, unnamed");
        var word = of(Case("rx6600-fsr4-notoffered"));
        Need(Keys(word,"fsr4Here") && word.Parts[0].Args[0] as string == "3.1.6","fsr4","RX 6600, not_offered: the configuration, the version served (" + Said(word) + ")");
        Need(of(Case("rx9070xt-fsr4-offered")) == null,"fsr4","RX 9070 XT, offered: nothing");
        var said = Case("rx7800xt-fsr3"); Demo.SetFsr4(said.Caps,false,"3.1.6","driver");
        var named = of(said);
        Need(Keys(named,"fsr4Driver") && named.Parts[0].Args[1] as string == "3.1.6","fsr4","RX 7800 XT, the driver named by the engine: the driver");
        var here = Case("rx7800xt-fsr3"); Demo.SetFsr4(here.Caps,false,"3.1.6","not_offered");
        Need(Keys(of(here),"fsr4Here"),"fsr4","RX 7800 XT, not_offered: the configuration, never the card");
        var nine = Case("rx9070xt-fsr3"); Demo.SetFsr4(nine.Caps,false,null,"not_offered");
        var nineSaid = of(nine);
        Need(Keys(nineSaid,"fsr4Driver") && nineSaid.Parts[0].Args[1] as string == "3.1.4","fsr4","RX 9070 XT, not_offered, nothing served said: the driver, upscalers.fsr.version");
        var quiet = Case("rx6600-fsr3"); Demo.SetFsr4(quiet.Caps,false,null,null);
        Need(of(quiet) == null,"fsr4","the block without a word (not asked, no upscaler of the runtime's): nothing");
        var unknown = Case("rx6600-fsr3"); Demo.SetFsr4(unknown.Caps,false,"3.1.6","a_new_word");
        Need(Keys(of(unknown),"fsr4Here"),"fsr4","a word this launcher does not know: the version served says it");
        var unknownFour = Case("rx6600-fsr3"); Demo.SetFsr4(unknownFour.Caps,false,"4.0.2","a_new_word");
        Need(of(unknownFour) == null,"fsr4","a word this launcher does not know, 4.x served: nothing");
        var nvidia = Case("rtx4070-hags"); Demo.SetFsr4(nvidia.Caps,false,"3.1.6","not_offered");
        Need(ConfigReasons.Fsr4(GpuOf(nvidia),nvidia.Caps,"fsr") == null,"fsr4","an NVIDIA card upscaling with FSR 3.1, even said not_offered: nothing");
        var rx = Case("rx6600-fsr3");
        Need(ConfigReasons.Fsr4(GpuOf(rx),rx.Caps,"dlss") == null && ConfigReasons.Fsr4(GpuOf(rx),rx.Caps,"off") == null,"fsr4","FSR not upscaling: nothing");
        Need(ConfigReasons.Fsr4(GpuOf(rx),Demo.GameCaps("amd",8192,null),"fsr") == null && ConfigReasons.Fsr4(GpuOf(rx),Demo.GameCaps("amd",8192,"unknown"),"fsr") == null
            && ConfigReasons.Fsr4(GpuOf(rx),null,"fsr") == null,"fsr4","not asked, no version known, no game: nothing");
        Need(Keys(R(ConfigReasons.Fsr4(null,Demo.GameCaps("amd",8192,"3.1.4"),"fsr")),"fsr4Here"),"fsr4","the engine's AMD card, this PC's not known: the configuration");
        Need(ConfigReasons.Fsr4(GpuOf(rx),Demo.GameCaps("rtx40",8192,"3.1.4"),"fsr") == null,"fsr4","the engine's card is not AMD's: nothing");
    }
    static void Streamline() {
        var gpu = GpuOf(Case("rtx3060-sl4"));
        Func<string,int?,Reason> refused = (id,code) => R(ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "failed", ReasonId = id, SlResult = code },gpu,true));
        Need(Keys(refused("streamline_refused",4),"dlssFgRefused","dlssSrKept","fgCause","slHags","fgFsr2Available"),"sl","code 4: the GPU scheduler");
        var two = refused("streamline_refused",2);
        Need(Keys(two,"dlssFgDriverRefused","dlssSrKept","fgCause","slDriverVersion","fgFsr2Available")
            && ((Said)two.Parts[2].Args[0]).Args[0] as string == "32.0.15.6094","sl","code 2: the driver refused, too old, its version (" + Said(two) + ")");
        var unread = GpuOf(Case("rtx3060-sl4")); unread.driver = null;
        Need(Keys(R(ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "failed", ReasonId = "streamline_refused", SlResult = 2 },unread,false)),
            "dlssFgDriverRefused","dlssSrKept","fgCause","slDriver"),"sl","code 2 without a driver read, FSR x2 not accepted");
        Need(Keys(refused("streamline_refused",3),"dlssFgRefused","dlssSrKept","fgCause","slWindows","fgFsr2Available"),"sl","code 3: Windows");
        foreach (int code in new[]{6,7}) Need(Keys(refused("streamline_refused",code),"dlssFgDriverRefused","dlssSrKept","fgCause","slCard","fgFsr2Available"),"sl","code " + code + ": the card");
        foreach (int code in new[]{8,34,36}) Need(Keys(refused("streamline_refused",code),"dlssFgRefused","dlssSrKept","fgCause","slModule","fgFsr2Available"),"sl","code " + code + ": a module");
        foreach (int code in new[]{31,32}) Need(Keys(refused("streamline_refused",code),"dlssFgDriverRefused","dlssSrKept","fgCause","slFeature","fgFsr2Available"),"sl","code " + code + ": not supported");
        var raw = refused("streamline_refused",15);
        Need(Keys(raw,"dlssFgRefused","dlssSrKept","fgCause","slCode","fgFsr2Available") && ((Said)raw.Parts[2].Args[0]).Args[0] as string == "15","sl","another code: by its number");
        Need(Keys(refused("streamline_refused",null),"dlssFgRefused","dlssSrKept","fgFsr2Available"),"route","no code (an engine before them): no cause");
        Need(Keys(refused("streamline_gave_up",26),"dlssFgStopped","dlssSrKept","fgCause","slCode","fgFsr2Available"),"route","given up during the game");
        foreach (var other in new[]{"sr_failed","unlocker_files_missing","unlocker_load_failed","a_new_word"})
            Need(ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "failed", ReasonId = other },gpu,true) == null,"route",other + ": the row's own line");
        Need(ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "on", ReasonId = "on" },gpu,true) == null
            && ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "off", ReasonId = "off_by_player" },gpu,true) == null
            && ConfigReasons.RouteRefused(null,gpu,true) == null,"route","taken, off or never asked: nothing");
        Need(DlssFgRtx2030Report.From(Case("rtx3060-sl4").Caps).SlResult == 4 && DlssFgRtx2030Report.From(Case("rtx3060-slnone").Caps).SlResult == null,"sl","sl_result read, absent from an older engine");
        foreach (object bad in new object[]{0,40,-1,"4"}) {
            var c = Case("rtx3060-sl4");
            ((Dictionary<string,object>)c.Caps[DlssFgRtx2030.Field])["sl_result"] = bad;
            Need(DlssFgRtx2030Report.From(c.Caps).SlResult == null,"sl","sl_result " + bad + ": not a code");
        }
    }
    static void Fsr2() {
        var c = Case("rtx3060-sl4");
        Need(ConfigReasons.EngineTakesFsr2(c.Caps),"fsr2","the engine accepted FSR ×2 at the last game");
        Need(!ConfigReasons.EngineTakesFsr2(null),"fsr2","no game: not said");
        var refused = Case("rtx3060-sl4"); Demo.SetGenerator(refused.Caps,"fsr",false,"ffx_no_framegen");
        Need(!ConfigReasons.EngineTakesFsr2(refused.Caps),"fsr2","FSR refused at the last game: not said");
        var one = Case("rtx3060-sl4");
        var x2 = (Dictionary<string,object>)((Dictionary<string,object>)((Dictionary<string,object>)((Dictionary<string,object>)((Dictionary<string,object>)one.Caps["frame_generation"])["generators"])["fsr"])["multipliers"])["2x"];
        x2["accepted"] = false;
        Need(!ConfigReasons.EngineTakesFsr2(one.Caps),"fsr2","FSR there but its ×2 refused: not said");
        var r = R(ConfigReasons.RouteRefused(DlssFgRtx2030Report.From(refused.Caps),GpuOf(refused),ConfigReasons.EngineTakesFsr2(refused.Caps)));
        Need(r != null && !r.Keys.Contains("fgFsr2Available"),"fsr2","the refusal without FSR ×2 where the engine did not accept it (" + Said(r) + ")");
    }
    static void Laptop() {
        var lap = Case("rtx4060-laptop");
        Need(ConfigReasons.RouteRefused(DlssFgRtx2030Report.From(lap.Caps),GpuOf(lap),ConfigReasons.EngineTakesFsr2(lap.Caps)) == null,"laptop","RTX 4060 laptop, its generation accepted: no refusal");
        Need(ConfigReasons.AutoSuspended(lap.Caps,GpuOf(lap)) == null && ConfigReasons.Hags(Offer(lap),"2x","dlss") == null && ConfigReasons.Unchecked(Offer(lap),"2x","dlss") == null,
            "laptop","RTX 4060 laptop, its generation accepted: nothing to say");
        var rtx3060m = GpuOf(Case("rtx3060-sl4")); rtx3060m.name = "NVIDIA GeForce RTX 3060 Laptop GPU";
        Need(ConfigReasons.RouteRefused(null,rtx3060m,true) == null && ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "on", ReasonId = "on" },rtx3060m,true) == null
            && ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "off", ReasonId = "not_asked" },rtx3060m,true) == null,"laptop","an RTX 3060 laptop by its name alone: no refusal");
        Need(ConfigReasons.AutoSuspended(null,rtx3060m) == null,"laptop","no game: no suspension");
        var refusedHere = R(ConfigReasons.RouteRefused(new DlssFgRtx2030Report { State = "failed", ReasonId = "streamline_refused", SlResult = 7 },rtx3060m,true));
        Need(Keys(refusedHere,"dlssFgDriverRefused","dlssSrKept","fgCause","slCard","fgFsr2Available"),"laptop","refused on a laptop: the refusal's own sentences");
    }
    static void Hags() {
        var c = Case("rtx4070-hags");
        var f = Offer(c);
        var auto = R(ConfigReasons.Hags(f,"2x",null));
        Need(Keys(auto,"fgHagsOff","fgFallbackActive","fgHagsWhere") && auto.Parts[1].Args[0] as string == "FSR ×2","hags","Automatique: FSR ×2 meanwhile (" + Said(auto) + ")");
        Need(Keys(R(ConfigReasons.Hags(f,"2x","dlss")),"fgHagsOff","fgWithoutGeneration","fgHagsWhere"),"hags","DLSS asked by name: the game goes on without");
        Need(Keys(R(ConfigReasons.Hags(f,"off",null)),"fgHagsOff","fgHagsWhere"),"hags","frame generation off: the need and the way");
        var os = EngineOs.From(c.Caps);
        var family = FrameGen.For(GpuOf(c),true,null); family.DlssNeedsHags = os != null && os.DlssNeedsHags;
        Need(os != null && os.Hags == false && Keys(R(ConfigReasons.Hags(family,"2x",null)),"fgHagsOff","fgFallbackActive","fgHagsWhere"),"hags","hags_enabled false, the family's DLSS: the same");
        Need(ConfigReasons.Hags(Offer(Case("rx6600-fsr3")),"2x",null) == null && ConfigReasons.Hags(Offer(Case("rtx4070-notasked")),"2x",null) == null,"hags","no DLSS here, or the scheduler on: nothing");
    }
    static void NotAsked() {
        foreach (string feature in new[]{"dlss_fg","fsr_fg","ray_reconstruction"}) {
            var said = ConfigReasons.Word(feature,"not_asked");
            Need(said != null && said.Key == "checkedNextGame",
                "notAsked",feature + ": not_asked is checked at the next game");
        }
        var block = new Dictionary<string,object> { {"available",null}, {"reason",null}, {"reason_id","not_asked"} };
        var fromBlock = ConfigReasons.Block("dlss_fg",block);
        Need(fromBlock != null && fromBlock.Key == "checkedNextGame" && ConfigReasons.Block("dlss_fg",new Dictionary<string,object> { {"available",true} }) == null
            && ConfigReasons.Block("dlss_fg",null) == null && ConfigReasons.Block("dlss_fg",new Dictionary<string,object> { {"available",false}, {"reason_id","a_new_word"} }) == null,
            "notAsked","a block: not asked, there, missing, a word without a sentence");
        var c = Case("rtx4070-notasked");
        var f = Offer(c);
        Need(Keys(R(ConfigReasons.Unchecked(f,"2x","dlss")),"checkedNextGame") && Keys(R(ConfigReasons.Unchecked(f,"2x","fsr")),"checkedNextGame"),"notAsked","the generator asked, not asked at the last game");
        Need(ConfigReasons.Unchecked(f,"off","dlss") == null && ConfigReasons.Unchecked(FrameGen.For(GpuOf(c),true,null),"2x","dlss") == null
            && ConfigReasons.Unchecked(Offer(Case("rtx4060-laptop")),"2x","dlss") == null,"notAsked","off, before any game, or asked at the last game: nothing");
        Need(f.MissingKey("dlss") == f.NoDlssKey && f.MissingKey("fsr") == f.NoFsrKey,"notAsked","not_asked gives no lock of its own");
    }
    static void Component() {
        var c = Case("rx7600-ffx-missing");
        var f = Offer(c);
        var missing = R(ConfigReasons.FsrMissing(f,"2x","fsr",true));
        Need(Keys(missing,"componentMissing","fgWithoutGeneration") && missing.Parts[0].Args[0] as string == "AMD FidelityFX","component","ffx_missing, FSR asked: the component, no generation");
        Need(f.Locked("2x","fsr") == "fgFsrSoon","component","FSR's lock: the component (" + f.Locked("2x","fsr") + ")");
        var amd = FrameGen.For(GpuOf(c),false,null); amd.RouteNext(false,false); amd.XessNext(true);
        Need(Keys(R(ConfigReasons.FsrMissing(amd,"2x",null,false)),"componentMissing","fgWithoutGeneration"),"component","a package without the runtime, Automatique on AMD");
        var rtx = FrameGen.For(GpuOf(Case("rtx4070-hags")),false,null);
        Need(ConfigReasons.FsrMissing(rtx,"2x",null,false) == null,"component","RTX 40, Automatique: DLSS generates, nothing to say");
        Need(Keys(R(ConfigReasons.FsrMissing(rtx,"2x","fsr",false)),"componentMissing","fgWithoutGeneration"),"component","RTX 40, FSR asked by name: no generation");
        Need(ConfigReasons.FsrMissing(Offer(Case("rx6600-fsr3")),"2x","fsr",true) == null && ConfigReasons.FsrMissing(f,"off","fsr",true) == null,"component","FSR there, or off: nothing");
    }
    static void Xess() {
        var c = Case("arc-b580-xess");
        var r = R(ConfigReasons.XessNext("2x","xess",c.Caps));
        Need(Keys(r,"xessCheckedNext","fgActiveGenerator") && r.Parts[1].Args[0] as string == "FSR ×2","xess","Arc B580: checked at the next start, FSR ×2 the one that ran (" + Said(r) + ")");
        var none = Case("arc-b580-xess"); Demo.SetRunning(none.Caps,null,null);
        var idle = R(ConfigReasons.XessNext("2x","xess",none.Caps));
        Need(Keys(idle,"xessCheckedNext","fgActiveGenerator","fgActiveNone"),"xess","nothing ran: none");
        var dyn = Case("arc-b580-xess"); Demo.SetRunning(dyn.Caps,"dlss","4x"); ((Dictionary<string,object>)((Dictionary<string,object>)dyn.Caps["frame_generation"])["running"])["dynamic"] = true;
        Need(Keys(R(ConfigReasons.XessNext("2x","xess",dyn.Caps)),"xessCheckedNext","fgActiveGenerator","fgGeneratorDynamic"),"xess","DLSS dynamic ran: said so");
        var ran = Case("arc-b580-xess"); Demo.SetRunning(ran.Caps,"xess","2x");
        Need(ConfigReasons.XessNext("2x","xess",ran.Caps) == null,"xess","XeSS ran at the last game: nothing");
        Need(Keys(R(ConfigReasons.XessNext("2x","xess",null)),"xessCheckedNext"),"xess","before any game: checked at the next start alone");
        Need(ConfigReasons.XessNext("2x","fsr",c.Caps) == null && ConfigReasons.XessNext("2x",null,c.Caps) == null && ConfigReasons.XessNext("off","xess",c.Caps) == null,"xess","XeSS not asked, or off: nothing");
    }
    static void Rebar() {
        var six = Case("rtx2060-6gb-norebar").Hardware;
        var eight = Case(Demo.RebarCase).Hardware;
        Need(!Tuning.LoweredByRebar(six,"textureDetail") && !Tuning.LoweredByRebar(six,"streamBudget") && ConfigReasons.Rebar(six,"textureDetail") == null
            && ConfigReasons.Rebar(six,"streamBudget") == null,"rebar","6 GB: at the floor either way, no line");
        Need(Keys(R(ConfigReasons.Rebar(eight,"textureDetail")),"rebarLowered") && Keys(R(ConfigReasons.Rebar(eight,"streamBudget")),"rebarLowered"),"rebar","8 GB: one band lower, its line under both rows");
        var on = Case(Demo.RebarCase).Hardware; on.Preferred.cpu_visible = on.Preferred.vram;
        var unknown = Case(Demo.RebarCase).Hardware; unknown.Preferred.cpu_visible = null;
        Need(ConfigReasons.Rebar(on,"textureDetail") == null && ConfigReasons.Rebar(unknown,"streamBudget") == null && ConfigReasons.Rebar(null,"streamBudget") == null
            && ConfigReasons.Rebar(eight,"console") == null,"rebar","Resizable BAR on, not known, no PC, another row: nothing");
        var p = new Preferences();
        var diff = Optimizer.Diff(Tuning.For(eight,true),GraphicsSettings.Defaults(),null,p,false);
        var stream = diff.FirstOrDefault(x => x.Key == "streamBudget"); var textures = diff.FirstOrDefault(x => x.Key == "textureDetail");
        Need(stream != null && textures != null && Optimizer.ReasonOf(stream,eight) == "rebar" && Optimizer.ReasonOf(textures,eight) == "rebar","rebar","Optimize on 8 GB: ReBAR for both");
        var six6 = Optimizer.Diff(Tuning.For(six,true),GraphicsSettings.Defaults(),null,p,false).FirstOrDefault(x => x.Key == "textureDetail");
        Need(six6 != null && Optimizer.ReasonOf(six6,six) == "vram","rebar","Optimize on 6 GB: the card's memory");
        Need(Optimizer.ReasonOf(new TuneChange { Key = "console", Reason = "ram" },eight) == "ram","rebar","another change keeps its own reason");
    }
    static void Dxr() {
        var c = Case("rx5700xt-nodxr");
        Need(ConfigReasons.Dxr(GpuOf(c),c.Caps) == null,"dxr","RX 5700 XT, no DXR 1.1 for the probe and the engine: the row's own note alone");
        var given = Case("rx5700xt-nodxr"); Demo.SetOs(given.Caps,true,true);
        Need(ConfigReasons.Dxr(GpuOf(given),given.Caps) == null,"dxr","the engine says yes where the probe said no: nothing more");
        var refused = Case("rtx4070-dxrrefused");
        Need(Keys(R(ConfigReasons.Dxr(GpuOf(refused),refused.Caps)),"rtNeedsDxr11","rtStartsWithout"),"dxr","the engine says no on a card the probe gave DXR 1.1");
        Need(ConfigReasons.Dxr(GpuOf(c),null) == null && ConfigReasons.Dxr(GpuOf(refused),null) == null && ConfigReasons.Dxr(null,null) == null,
            "dxr","before any game: no second note");
    }
    static void Auto() {
        var c = Case("rtx4060-laptop-lowbase");
        var r = R(ConfigReasons.AutoSuspended(c.Caps,GpuOf(c)));
        Need(Keys(r,"fgAutoBaseLaptop","fgAutoSuspendedBase") && Equals(r.Parts[0].Args[0],22),"auto","RTX 4060 laptop, base 22: on this laptop, suspended (" + Said(r) + ")");
        var desk = Case("rtx4060-laptop-lowbase"); desk.Hardware.Preferred.name = "NVIDIA GeForce RTX 4060";
        Need(Keys(R(ConfigReasons.AutoSuspended(desk.Caps,GpuOf(desk))),"fgAutoBase","fgAutoSuspendedBase"),"auto","a desktop card: no laptop");
        var noBase = Case("rtx4060-laptop-lowbase"); Demo.SetAuto(noBase.Caps,"suspended","low_base",null);
        Need(Keys(R(ConfigReasons.AutoSuspended(noBase.Caps,GpuOf(noBase))),"fgAutoBaseLowLaptop","fgAutoSuspendedBase"),"auto","no base given");
        var vram = Case("rtx4060-laptop-lowbase"); Demo.SetAuto(vram.Caps,"suspended","vram_short",31.0);
        Need(Keys(R(ConfigReasons.AutoSuspended(vram.Caps,GpuOf(vram))),"fgAutoVramLaptop","fgAutoSuspendedVram"),"auto","the video memory");
        Need(Keys(R(ConfigReasons.AutoSuspended(vram.Caps,GpuOf(desk))),"fgAutoVram","fgAutoSuspendedVram"),"auto","the video memory, a desktop card");
        var other = Case("rtx4060-laptop-lowbase"); Demo.SetAuto(other.Caps,"suspended","a_new_word",20.0);
        Need(Keys(R(ConfigReasons.AutoSuspended(other.Caps,GpuOf(other))),"fgAutoSuspended"),"auto","a word without a sentence: suspended");
        foreach (var state in new[]{"generating","off"}) {
            var on = Case("rtx4060-laptop-lowbase"); Demo.SetAuto(on.Caps,state,state == "generating" ? "rearmed" : null,45.0);
            Need(ConfigReasons.AutoSuspended(on.Caps,GpuOf(on)) == null,"auto",state + ": nothing");
        }
        Need(ConfigReasons.AutoSuspended(Case("rtx4060-laptop").Caps,GpuOf(c)) == null && ConfigReasons.AutoSuspended(null,GpuOf(c)) == null,"auto","no block, no game: nothing");
    }
    static void Locks() {
        Need(Offer(Case("rtx4070-driver")).Locked("2x","dlss") == "fgWhyDriverTooOld","lock","RTX 4070, driver_too_old: said");
        Need(Offer(Case("rtx4070-noword")).Locked("2x","dlss") == "fgNotOffered","lock","RTX 4070, no word: not offered (the engine's words follow it)");
        var words = new Dictionary<string,string> { {"no_camera_hook","fgWhyNoCameraHook"}, {"ngx_not_ready","fgWhyNgxNotReady"}, {"ngx_no_capabilities","fgWhyNgxNoCapabilities"},
            {"driver_too_old","fgWhyDriverTooOld"}, {"ngx_unavailable","fgWhyNgxUnavailable"}, {"gave_up_no_fence","fgWhyGaveUpNoFence"}, {"gave_up_no_textures","fgWhyGaveUpNoTextures"},
            {"gave_up_list_not_run","fgWhyGaveUpListNotRun"}, {"gave_up_failures","fgWhyGaveUpFailures"}, {"gave_up_ngx_refused","fgWhyGaveUpNgxRefused"},
            {"route_failed","fgNotOffered"}, {"a_new_word","fgNotOffered"} };
        foreach (var pair in words) {
            var c = Case("rtx4070-driver"); Demo.SetGenerator(c.Caps,"dlss",false,pair.Key);
            string got = Offer(c).Locked("2x","dlss");
            Need(got == pair.Value,"lock","DLSS " + pair.Key + " on an RTX 40: " + got + ", not " + pair.Value);
        }
        var amd = Case("rx6600-fsr3"); Demo.SetGenerator(amd.Caps,"dlss",false,"ngx_not_ready");
        Need(Offer(amd).Locked("2x","dlss") == "fgNoDlss","lock","an AMD card: the family's reason (" + Offer(amd).Locked("2x","dlss") + ")");
        var fsrWords = new Dictionary<string,string> { {"ffx_missing","fgFsrSoon"}, {"ffx_no_framegen","fgWhyFfxNoFramegen"}, {"gave_up_failures","fgWhyGaveUpFailures"},
            {"no_camera_hook","fgWhyNoCameraHook"}, {"a_new_word","fgFsrSoon"} };
        foreach (var pair in fsrWords) {
            var c = Case("rx7600-ffx-missing"); Demo.SetGenerator(c.Caps,"fsr",false,pair.Key);
            string got = Offer(c).Locked("2x","fsr");
            Need(got == pair.Value,"lock","FSR " + pair.Key + ": " + got + ", not " + pair.Value);
        }
        Need(FrameGen.For(GpuOf(Case("rtx4070-hags")),true,null).NoDlssKey == "fgNoDlss" && FrameGen.For(GpuOf(Case("rx6600-fsr3")),true,null).Locked("2x","dlss") == "fgNoDlss",
            "lock","before any game: the family's reasons");
    }
    static void Texts() {
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            foreach (var r in Seen) {
                foreach (string key in r.Keys) Need(l.Strings.ContainsKey(key),"texts",code + ": " + key + " missing");
                string text;
                try { text = r.Text(l); } catch (Exception e) {
                    if (!(e is KeyNotFoundException || e is FormatException)) throw;
                    Need(false,"texts",code + ": " + Said(r) + " not said (" + e.GetType().Name + ")"); continue;
                }
                Need(text.Length > 0 && text.IndexOf('{') < 0 && text.IndexOf('}') < 0 && text.IndexOf('\n') < 0 && text.IndexOf("  ",StringComparison.Ordinal) < 0,
                    "texts",code + ": " + Said(r) + " reads \"" + text + "\"");
            }
        }
        var fr = new Locale("fr","fr");
        Func<string,Reason,bool> reads = (want,r) => r != null && r.Text(fr) == want.Replace(" :","\u00a0:").Replace(" ;","\u00a0;");
        var rx = Case("rx6600-fsr3");
        Need(reads("FSR 4 n\u2019est pas proposé sur cette configuration. Le jeu utilise FSR 3.1.4.",ConfigReasons.Fsr4(GpuOf(rx),rx.Caps,"fsr")),"texts","FSR 4, RX 6600");
        Need(reads("Cette carte ne prend pas en charge FSR 4. Le jeu utilise FSR 3.1.4.",ConfigReasons.Fsr4(GpuOf(Case("rx5700xt-nodxr")),rx.Caps,"fsr")),"texts","FSR 4, RX 5700 XT");
        var sl = Case("rtx3060-sl4");
        Need(reads("La génération DLSS a été refusée sur cet adaptateur. La reconstruction DLSS reste active. Cause : planification GPU à accélération matérielle désactivée dans Windows. FSR ×2 est disponible.",
            ConfigReasons.RouteRefused(DlssFgRtx2030Report.From(sl.Caps),GpuOf(sl),ConfigReasons.EngineTakesFsr2(sl.Caps))),"texts","the RTX 3060's refusal, code 4");
        var lap = Case("rtx4060-laptop-lowbase");
        Need(reads("Sur ce portable, le jeu mesure 22 i/s avant génération. La génération est suspendue pour garder les commandes réactives.",ConfigReasons.AutoSuspended(lap.Caps,GpuOf(lap))),
            "texts","the laptop's suspension");
        Need(reads("ReBAR est désactivé. Le jeu réserve moins de mémoire aux textures.",ConfigReasons.Rebar(Case(Demo.RebarCase).Hardware,"textureDetail")),"texts","ReBAR");
        Need(reads("Vérifié au prochain démarrage. Générateur actif : FSR ×2.",ConfigReasons.XessNext("2x","xess",Case("arc-b580-xess").Caps)),"texts","XeSS at the next start");
    }
}

internal sealed partial class Shell {
    internal static void ConfigReasonsWindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string,string> need = (ok,rule,what) => ConfigReasonsChecks.Need(ok,rule,what);
        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            if (shell.locale.Code != code) { need(false,"place",code + ": the window runs in " + shell.locale.Code); continue; }
            string upscaler = GameMenu.Label(Setting("upscaler"),code,false), generatorName = GameMenu.Label(Setting("frame_generator"),code,false),
                frameGeneration = GameMenu.Label(Setting("frame_generation"),code,false), textures = GameMenu.Label(Setting("texture_detail"),code,false),
                route = shell.M(DlssFgRtx2030.MenuKey), rayTracing = shell.T("rayTracing"), stream = shell.T("streamBudget");
            Func<string,string> rowOf = key => key.StartsWith("fsr4",StringComparison.Ordinal) ? upscaler
                : key.StartsWith("dlssFg",StringComparison.Ordinal) ? route
                : key == "checkedNextGame" || key == "componentMissing" || key == "xessCheckedNext" ? generatorName
                : key.StartsWith("fgHags",StringComparison.Ordinal) || key.StartsWith("fgAuto",StringComparison.Ordinal) ? frameGeneration
                : key.StartsWith("rt",StringComparison.Ordinal) ? rayTracing : key == "rebarLowered" ? (shell.page == "settings" ? stream : textures) : null;
            Action<ReasonCase,string> build = (c,where) => {
                shell.hardware = c.Hardware; shell.demoCapabilities = c.Caps; shell.demoGraphics = c.Graphics;
                shell.advancedOpen.Clear(); shell.unavailableOpen.Clear(); shell.lastPageFailure = null;
                if (where == "settings") { shell.page = "settings"; shell.section = "general"; shell.current = null; shell.settingsOpen.Add(MemoryFold); }
                else { shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = c.Page; }
                shell.RenderPage(false);
                need(shell.lastPageFailure == null,"place",code + " " + c.Name + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
            };
            Func<List<TextBlock>> notes = () => Logical(shell.stage).OfType<TextBlock>().Where(t => t.Tag is Reason).ToList();
            Action<ReasonCase,string,string[][]> expect = (c,rule,want) => {
                var lines = notes();
                var got = lines.Select(t => String.Join(",",((Reason)t.Tag).Keys)).OrderBy(x => x,StringComparer.Ordinal).ToList();
                var wanted = want.Select(k => String.Join(",",k)).OrderBy(x => x,StringComparer.Ordinal).ToList();
                need(got.SequenceEqual(wanted),rule,code + " " + c.Name + ": " + (got.Count == 0 ? "nothing" : String.Join(" | ",got)) + ", not " + (wanted.Count == 0 ? "nothing" : String.Join(" | ",wanted)));
                foreach (var line in lines) {
                    var r = (Reason)line.Tag;
                    need(line.Text == r.Text(shell.locale) && line.Text.IndexOf('{') < 0,"texts",code + " " + c.Name + ": \"" + line.Text + "\"");
                    string row = rowOf(r.Keys[0]), under = RowAbove(line);
                    need(row != null && (under == row || under.StartsWith(row + ",",StringComparison.Ordinal)),"place",code + " " + c.Name + ": " + r.Keys[0] + " under \"" + under + "\", not \"" + row + "\"");
                }
            };
            foreach (var c in Demo.ReasonCases()) {
                build(c,"details");
                expect(c,ConfigReasonsChecks.RuleOf[c.Name],ConfigReasonsChecks.Expected[c.Name]);
            }
            string rowNote = shell.T("rtNoDxrWarning"), refusal = shell.T("rtNeedsDxr11");
            Func<int> dxrNotes = () => Logical(shell.stage).OfType<TextBlock>().Count(t => t.Text == rowNote || (t.Text ?? "").StartsWith(refusal,StringComparison.Ordinal));
            build(ConfigReasonsChecks.Case("rx5700xt-nodxr"),"details");
            need(dxrNotes() == 1 && Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text == rowNote),"dxr",code + ": RX 5700 XT, the row's note alone (" + dxrNotes() + ")");
            build(ConfigReasonsChecks.Case("rtx4070-dxrrefused"),"details");
            need(dxrNotes() == 1 && !Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text == rowNote),"dxr",code + ": the engine's refusal alone (" + dxrNotes() + ")");
            Func<string,RadioButton> generatorChoice = label => {
                var row = Logical(shell.stage).OfType<FrameworkElement>().FirstOrDefault(e => (e.Tag as string) == RowTag && NameOf(e).StartsWith(generatorName,StringComparison.Ordinal));
                return row == null ? null : Logical(row).OfType<RadioButton>().FirstOrDefault(r => (r.Content as string) == label);
            };
            Func<string,string,bool> lockedFor = (label,text) => { var r = generatorChoice(label); return r != null && !r.IsEnabled && (r.ToolTip as string) == text; };
            build(ConfigReasonsChecks.Case("rtx4070-driver"),"details");
            need(lockedFor("DLSS",shell.T("fgWhyDriverTooOld")),"lock",code + ": DLSS locked for the driver");
            build(ConfigReasonsChecks.Case("rtx4070-noword"),"details");
            need(lockedFor("DLSS",shell.T("fgNotOffered")),"lock",code + ": DLSS refused without a word: not offered");
            var automatic = ConfigReasonsChecks.Case("rx7600-ffx-missing"); automatic.Graphics.FrameGenerator = null;
            build(automatic,"details");
            need(lockedFor("FSR",shell.T("fgFsrSoon")),"component",code + ": FSR locked for its component");
            expect(automatic,"component",new[]{new[]{"componentMissing","fgWithoutGeneration"},new[]{"fsr4Here"}});
            var notAsked = ConfigReasonsChecks.Case("rtx4070-notasked");
            build(notAsked,"details");
            var dlssChoice = generatorChoice("DLSS");
            need(dlssChoice != null && dlssChoice.IsEnabled && shell.Offered(true,notAsked.Graphics).Locked("2x","dlss") == null,"notAsked",code + ": not asked at the last game, DLSS ×2 offered");
            var srFailed = ConfigReasonsChecks.Case("rtx3060-sl4"); Demo.SetRoute(srFailed.Caps,"failed","sr_failed",null);
            build(srFailed,"details");
            string ownLine = shell.T("dlssFg2030Failed",shell.T("dlssFg2030WhySr"));
            need(notes().Count == 0 && Logical(shell.stage).OfType<TextBlock>().Any(t => t.Text == ownLine),"route",code + ": sr_failed keeps the row's own line");
            foreach (var pc in new[]{ConfigReasonsChecks.Case(Demo.RebarCase),ConfigReasonsChecks.Case("rtx2060-6gb-norebar")}) {
                bool lowered = pc.Name == Demo.RebarCase;
                build(pc,"settings");
                expect(pc,"rebar",lowered ? new[]{new[]{"rebarLowered"}} : new string[0][]);
                string said = shell.OptReason(new TuneChange { Key = "streamBudget", Reason = "vram" });
                need(said == (lowered ? shell.T("optReasonRebar") : shell.T("optReasonVram",Hardware.GiB(pc.Hardware.Preferred.vram))),"rebar",code + " " + pc.Name + ": Optimize says \"" + said + "\"");
            }
        }
    }
    static string RowAbove(FrameworkElement line) {
        DependencyObject at = line;
        while (at != null) {
            var e = at as FrameworkElement;
            if (e != null && (e.Tag as string) == RowTag) return NameOf(e);
            var parent = LogicalTreeHelper.GetParent(at);
            var panel = parent as Panel;
            if (panel != null && at is UIElement) {
                int i = panel.Children.IndexOf((UIElement)at);
                for (int j = i - 1; j >= 0; j--) {
                    var before = panel.Children[j] as FrameworkElement;
                    if (before != null && (before.Tag as string) == RowTag) return NameOf(before);
                }
            }
            at = parent;
        }
        return "";
    }
}
}
