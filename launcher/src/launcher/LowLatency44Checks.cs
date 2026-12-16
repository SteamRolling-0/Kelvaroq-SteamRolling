// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class LowLatency44Checks {
    static readonly string[] Switches = { LowLatency.OneRowSwitch, LowLatency.AntiLagSwitch, LowLatency.XellSwitch, LowLatency.ProfileSwitch,
        "KELVAROQ_ANTILAG2_STATUS", "KELVAROQ_REFLEX", "KELVAROQ_OVERLAY_ADAPTER" };
    const long G = 1L << 30;
    const string AntiLag = LowLatency.AntiLag, Xell = LowLatency.Xell, Reflex = LowLatency.Reflex;

    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("lowLatency44: " + what); }

    internal static void Clean(Action test) {
        var kept = Switches.ToDictionary(s => s,s => Environment.GetEnvironmentVariable(s));
        try {
            foreach (string s in Switches) Environment.SetEnvironmentVariable(s,null);
            test();
        } finally { foreach (var pair in kept) Environment.SetEnvironmentVariable(pair.Key,pair.Value); }
    }
    internal static Gpu Card(string name,int vendor,long gib) {
        return new Gpu { name = name, vendor = vendor, vram = gib * G, fl12 = true, uma = false, sm66 = true, mesh = true, bindless = true,
            root11 = true, upload_heap = true, dxr = 11, probed = true, cpu_visible = gib * G };
    }
    static Hardware Pc(Gpu gpu) {
        return new Hardware { gpus = new[]{ gpu }, physical = 8, logical = 16, ram = 32 * G, available_ram = 16 * G, Build = "26100" };
    }
    internal static Dictionary<string,object> Caps(string row,bool? armed,string unarmed,bool? onRequest,string reason,string antiLagState) {
        var caps = new Dictionary<string,object> {
            {"low_latency",new Dictionary<string,object> { {"one_row",true}, {"row",row}, {"armed",armed}, {"unarmed",unarmed}, {"on_request",onRequest}, {"reason",reason} }} };
        if (antiLagState == "bypassed")
            caps["anti_lag"] = new Dictionary<string,object> { {"available",null}, {"reason",null}, {"reason_id","not_asked"}, {"version",null}, {"state",antiLagState} };
        else if (antiLagState != null)
            caps["anti_lag"] = new Dictionary<string,object> { {"available",antiLagState != "unavailable"}, {"reason",null}, {"reason_id",null}, {"version",null}, {"state",antiLagState} };
        return caps;
    }
    internal static Dictionary<string,object> NotAsked(string row) {
        return Caps(row,false,(row == AntiLag ? LowLatency.AntiLagSwitch : LowLatency.XellSwitch) + "=1",true,null,row == AntiLag ? "bypassed" : null);
    }
    static Func<string,string> Env(params string[] pairs) {
        var said = new Dictionary<string,string>();
        for (int i = 0; i + 1 < pairs.Length; i += 2) said[pairs[i]] = pairs[i + 1];
        return name => { string v; return said.TryGetValue(name,out v) ? v : null; };
    }
    static string Say(LowLatency.Unarmed why) { return why == null ? "set up" : why.Assignment + (why.OnRequest ? " on request" : " off"); }

    internal static void Run(string root) {
        Clean(() => Body(root));
        Console.WriteLine("lowLatency44: one low latency row named after the card (NVIDIA Reflex, AMD Anti-Lag 2 without Boost, Intel XeLL) in " + Locale.Codes.Length
            + " languages; set up by its own switch, then the player's request (vendor_latency), then the profile's lever, else on request; the row the player's,"
            + " locked only by its switch at 0, XeLL's refusal or the SDK's failure; the next launch said during a game that did not set it up; Off until asked,"
            + " a level writing reflex and vendor_latency (anti_lag on AMD); the switch set at the engine's start, never over a value there; Tuning, PS5 Pro,"
            + " the recommendation and the CLI by card; " + LowLatency.OneRowSwitch + "=0 test.43's rows");
    }

    static void Body(string root) {
        Need(LowLatency.OneRowBy(null) && LowLatency.OneRowBy("") && LowLatency.OneRowBy("1") && LowLatency.OneRowBy("off") && !LowLatency.OneRowBy("0")
            && !LowLatency.OneRowBy(" 0 "),LowLatency.OneRowSwitch + ": on unless 0");
        Need(LowLatency.Asked("1") == true && LowLatency.Asked(" ON ") == true && LowLatency.Asked("on") == true && LowLatency.Asked("0") == false
            && LowLatency.Asked("Off ") == false && LowLatency.Asked(null) == null && LowLatency.Asked("") == null && LowLatency.Asked("yes") == null
            && LowLatency.Asked("2") == null,"the switches' words: 1 or on, 0 or off, case and spaces ignored");
        Need(LowLatency.OneRow,LowLatency.OneRowSwitch + ": on by default");

        Need(LowLatency.RowOfVendor(0x10de) == Reflex && LowLatency.RowOfVendor(0x1002) == AntiLag && LowLatency.RowOfVendor(0x8086) == Xell
            && LowLatency.RowOfVendor(0x1414) == null && LowLatency.RowOfVendor(0) == null,"the row by PCI vendor");
        Gpu amd = Card("AMD Radeon RX 9070 XT",0x1002,16), intel = Card("Intel Arc B580",0x8086,12), nvidia = Card("NVIDIA GeForce RTX 4070",0x10de,12);
        Need(LowLatency.Maker(true,amd,null) == AntiLag && LowLatency.Maker(true,intel,null) == Xell && LowLatency.Maker(true,nvidia,null) == null
            && LowLatency.Maker(true,null,null) == null,"the maker's row on AMD and Intel, Reflex's on NVIDIA and an unknown card");
        Need(LowLatency.Maker(true,null,NotAsked(AntiLag)) == AntiLag && LowLatency.Maker(true,amd,Caps(Reflex,null,null,null,null,null)) == null,
            "the last game's word before the card's vendor");
        Need(LowLatency.Maker(false,amd,null) == null && LowLatency.Maker(false,intel,Caps(Xell,true,null,null,null,null)) == null,
            LowLatency.OneRowSwitch + "=0: Reflex's row alone");

        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            foreach (string key in new[]{"menu.antilag","menu.antilag.help","menu.xell","menu.xell.help","menu.latency.no_boost","menu.status.forced",
                    "menu.status.next","menu.status.pending","menu.antilag.sample","menu.antilag.failed","unknown","panel.reflex"})
                Need(menu.ContainsKey(key) && !String.IsNullOrWhiteSpace(menu[key]),code + ": " + key + " in menu-" + code + ".json");
            Need(!menu.ContainsKey("menu.latency.on_request"),code + ": no on request text, the row is the player's");
            Func<string,string> tr = k => GameMenu.Tr(code,k);
            Need(tr(LowLatency.NameKey(AntiLag)) == "AMD Anti-Lag 2" && tr(LowLatency.NameKey(Xell)) == "Intel XeLL"
                && GameMenu.Label(GameMenu.Find("reflex"),code,false) == "NVIDIA Reflex",code + ": the row's three names");
            foreach (string maker in new[]{AntiLag,Xell}) {
                string name = tr(LowLatency.NameKey(maker)), help = tr(LowLatency.HelpKey(maker));
                Need(help != name && !help.Contains(name),code + ": " + maker + "'s help without its name");
                Need(LowLatency.Lock(maker,null,true,Env(),tr) == null,code + ": " + maker + " free before any game");
                string forced = LowLatency.Lock(maker,null,true,Env(maker == AntiLag ? LowLatency.AntiLagSwitch : LowLatency.XellSwitch,"0"),tr);
                Need(forced != null && forced.Contains((maker == AntiLag ? LowLatency.AntiLagSwitch : LowLatency.XellSwitch) + "=0") && forced.IndexOf('{') < 0 && !forced.Contains(name),
                    code + ": " + maker + " with its switch at 0: the switch, not the row's name (" + forced + ")");
                string waits = LowLatency.WaitNote(maker,NotAsked(maker),false,tr), changed = LowLatency.WaitNote(maker,NotAsked(maker),true,tr);
                Need(waits == tr("menu.status.next") && changed == tr("menu.status.pending") && waits != changed && !waits.Contains(name),code + ": " + maker + "'s next launch notes");
            }
            Need(tr("menu.status.forced").Contains("{0}") && !tr("menu.latency.no_boost").Contains("{") && !tr("menu.latency.no_boost").Contains(tr("menu.antilag")),
                code + ": the notes' forms");
        }
        Func<string,string> en = k => GameMenu.Tr("en",k);
        Need(en("menu.xell.help") == "Lowers the delay between input and picture on Intel cards. Boost keeps the card's clocks high."
            && en("menu.latency.no_boost") == "No Boost on this card." && en("menu.status.next") == "Next launch" && en("menu.status.pending") == "Changed · next launch",
            "the English texts, the engine's");

        Func<string,string,bool,string,string> said = (maker,own,requested,profile) => Say(LowLatency.UnarmedBy(maker,own,requested,profile));
        foreach (string maker in new[]{AntiLag,Xell}) {
            string sw = maker == AntiLag ? LowLatency.AntiLagSwitch : LowLatency.XellSwitch;
            Need(said(maker,null,false,null) == sw + "=1 on request" && said(maker,"maybe",false,null) == sw + "=1 on request" && said(maker,null,false,"0") == sw + "=1 on request",
                maker + ": on request by default, the lever at 0 the same (" + said(maker,null,false,null) + ")");
            Need(said(maker,null,true,null) == "set up" && said(maker,null,true,"0") == "set up",maker + ": the player's request sets it up, the lever at 0 aside");
            Need(said(maker,"1",false,null) == "set up" && said(maker," On ",false,"0") == "set up" && said(maker,null,false,"1") == "set up" && said(maker,null,false," ON ") == "set up",
                maker + ": its switch or the lever at 1 set it up");
            Need(said(maker,"0",true,"1") == sw + "=0 off" && said(maker,"off",false,null) == sw + "=0 off",maker + ": its switch at 0 first, over the request and the lever");
        }
        Need(said(Reflex,"0",false,"0") == "set up","Reflex: no switch of its own here");

        Func<string,string> forcedBy = assignment => "Set by " + assignment + " for this session; your choice is kept.";
        foreach (string maker in new[]{AntiLag,Xell}) {
            Need(LowLatency.Lock(maker,null,true,Env(),en) == null && LowLatency.Lock(maker,NotAsked(maker),true,Env(),en) == null
                && LowLatency.Lock(maker,null,true,Env(LowLatency.ProfileSwitch,"0"),en) == null,maker + ": free before and after a game that did not ask for it, the lever at 0 too");
            Need(LowLatency.Lock(maker,Caps(maker,false,(maker == AntiLag ? LowLatency.AntiLagSwitch : LowLatency.XellSwitch) + "=0",false,null,null),true,Env(),en) == null,
                maker + ": a switch at 0 at the last game only: free, the next start follows the launcher's");
        }
        Need(LowLatency.Lock(AntiLag,null,true,Env(LowLatency.AntiLagSwitch,"0"),en) == forcedBy("KELVAROQ_ANTILAG2=0")
            && LowLatency.Lock(Xell,null,true,Env(LowLatency.XellSwitch," OFF "),en) == forcedBy("KELVAROQ_XELL=0"),"its own switch at 0: locked, the switch named");
        Need(LowLatency.Lock(AntiLag,null,true,Env(LowLatency.AntiLagSwitch,"1"),en) == null && LowLatency.Lock(Xell,null,true,Env(LowLatency.XellSwitch,"1"),en) == null,"its switch at 1: free");
        var amdOn = Caps(AntiLag,true,null,null,null,"on");
        Need(LowLatency.Lock(AntiLag,amdOn,true,Env(),en) == null && LowLatency.Sample(AntiLag,amdOn,true,en) == "Last SDK status · On",
            "AMD after a game that set it up: free, the SDK's sample under it");
        Need(LowLatency.Lock(AntiLag,Caps(AntiLag,true,null,null,null,"failed"),true,Env(),en) == "Last SDK status · SDK error"
            && LowLatency.Lock(AntiLag,Caps(AntiLag,true,null,null,null,"unavailable"),true,Env(),en) == "Last SDK status · Unavailable","AMD: the SDK failed or unavailable");
        Need(LowLatency.Lock(AntiLag,Caps(AntiLag,true,null,null,null,"failed"),false,Env(),en) == null
            && LowLatency.Sample(AntiLag,amdOn,false,en) == null,"KELVAROQ_ANTILAG2_STATUS=0: no sample");
        Need(LowLatency.Lock(Xell,Caps(Xell,true,null,null," no runtime ",null),true,Env(),en) == "no runtime"
            && LowLatency.Lock(Xell,Caps(AntiLag,true,null,null,"no runtime",null),true,Env(),en) == null,"Intel after a game that refused XeLL: the engine's reason, its own row's only");
        Need(LowLatency.Lock(Reflex,NotAsked(AntiLag),true,Env(LowLatency.AntiLagSwitch,"0"),en) == null && LowLatency.Sample(Xell,amdOn,true,en) == null,"no maker's lock on Reflex's row");
        Need(LowLatency.WaitNote(AntiLag,NotAsked(AntiLag),false,en) == "Next launch" && LowLatency.WaitNote(Xell,NotAsked(Xell),true,en) == "Changed · next launch",
            "a game without the mode: the next launch, changed once the file asks for it");
        Need(LowLatency.WaitNote(AntiLag,amdOn,true,en) == null && LowLatency.WaitNote(AntiLag,null,true,en) == null && LowLatency.WaitNote(Xell,NotAsked(AntiLag),true,en) == null
            && LowLatency.WaitNote(Xell,Caps(Xell,false,"KELVAROQ_XELL=0",false,null,null),true,en) == null,"no note where the mode runs, without a word, another row's, or a switch at 0");

        Need(LowLatency.Shown(AntiLag,"on",true,false,Env()) == 0 && LowLatency.Shown(AntiLag,"on",true,true,Env()) == 1 && LowLatency.Shown(AntiLag,"boost",true,true,Env()) == 1
            && LowLatency.Shown(AntiLag,"on",false,true,Env()) == 0 && LowLatency.Shown(AntiLag,"off",true,true,Env()) == 0,"AMD: Off until asked and while anti_lag is false, Boost as On");
        Need(LowLatency.Shown(AntiLag,"on",true,false,Env(LowLatency.AntiLagSwitch,"1")) == 1 && LowLatency.Shown(AntiLag,"on",true,false,Env(LowLatency.ProfileSwitch,"1")) == 1,
            "AMD set up by a variable: the file's level");
        Need(LowLatency.Shown(Xell,"boost",false,true,Env()) == 2 && LowLatency.Shown(Xell,"boost",true,false,Env()) == 0 && LowLatency.Shown(Xell,"bogus",true,true,Env()) == 0,
            "Intel: the file's level once asked, anti_lag aside");
        Need(!LowLatency.HasBoost(AntiLag) && LowLatency.HasBoost(Xell) && LowLatency.HasBoost(Reflex),"Boost: Reflex's and XeLL's, not Anti-Lag 2's");
        var g = GraphicsSettings.Defaults();
        Need(!g.VendorLatency && g.Field("vendor_latency") == null,"vendor_latency: off by default, no key");
        g.AntiLag = false; g.Reflex = "off";
        LowLatency.Choose(g,AntiLag,1);
        Need(g.Reflex == "on" && g.VendorLatency && Equals(g.Field("vendor_latency"),true) && g.AntiLag && Equals(g.Field("anti_lag"),true),
            "AMD, On picked: reflex on, vendor_latency true, anti_lag lifted");
        string dir = Path.Combine(root,"low-latency-44"); Directory.CreateDirectory(dir);
        g.Save(dir,"launcher");
        var read = GraphicsSettings.Load(dir);
        Need(read.VendorLatency && read.Reflex == "on" && read.AntiLag && read.Refused.Count == 0,"written and read back (" + String.Join(",",read.Refused) + ")");
        g.AntiLag = false;
        LowLatency.Choose(g,AntiLag,0);
        Need(g.Reflex == "off" && !g.VendorLatency && g.Field("vendor_latency") == null && !g.AntiLag,"AMD, Off picked: reflex off, vendor_latency no key, anti_lag left");
        g = GraphicsSettings.Defaults(); g.AntiLag = false;
        LowLatency.Choose(g,Xell,2);
        Need(g.Reflex == "boost" && g.VendorLatency && !g.AntiLag,"Intel, Boost picked: reflex boost, vendor_latency true, anti_lag left alone");

        Need(LowLatency.LaunchSwitch(0x1002,true,Env()) == LowLatency.AntiLagSwitch && LowLatency.LaunchSwitch(0x8086,true,Env()) == LowLatency.XellSwitch,
            "a level asked on its row: KELVAROQ_ANTILAG2 on an AMD card, KELVAROQ_XELL on an Intel card, at the engine's start");
        Need(LowLatency.LaunchSwitch(0x1002,false,Env()) == null && LowLatency.LaunchSwitch(0x8086,false,Env()) == null,"Off: nothing set");
        Need(LowLatency.LaunchSwitch(0x10de,true,Env()) == null && LowLatency.LaunchSwitch(0x1414,true,Env()) == null,"NVIDIA or another maker: nothing set");
        Need(LowLatency.LaunchSwitch(0x1002,true,Env(LowLatency.AntiLagSwitch,"0")) == null && LowLatency.LaunchSwitch(0x8086,true,Env(LowLatency.XellSwitch,"1")) == null,
            "a value already there kept (the player's 0 wins)");
        Need(LowLatency.LaunchSwitch(0x8086,true,Env(LowLatency.OneRowSwitch,"0")) == null,LowLatency.OneRowSwitch + "=0: nothing set");
        var vars = new StringDictionary();
        LowLatency.ApplyLaunch(vars,amd,true);
        Need(vars[LowLatency.AntiLagSwitch] == "1" && !vars.ContainsKey(LowLatency.XellSwitch),"AMD asked: KELVAROQ_ANTILAG2=1 in the engine's environment");
        vars = new StringDictionary(); vars[LowLatency.XellSwitch] = "0";
        LowLatency.ApplyLaunch(vars,intel,true);
        Need(vars[LowLatency.XellSwitch] == "0","Intel asked, KELVAROQ_XELL=0 there: kept");
        vars = new StringDictionary();
        LowLatency.ApplyLaunch(vars,intel,false); LowLatency.ApplyLaunch(vars,nvidia,true); LowLatency.ApplyLaunch(vars,null,true);
        Need(vars.Count == 0,"Off, NVIDIA, no card: nothing in the engine's environment");

        Func<Gpu,Tuning> tuning = gpu => Tuning.For(Pc(gpu),true,true);
        Func<Gpu,string> tuned = gpu => { var t = tuning(gpu); return t == null ? "no table" : t.Reflex; };
        Func<string> cards = () => "NVIDIA " + tuned(nvidia) + ", AMD " + tuned(amd) + ", Intel " + tuned(intel);
        Need(tuned(nvidia) == "on" && tuned(amd) == "off" && tuned(intel) == "off","by default: Reflex on, Anti-Lag 2 and XeLL off (" + cards() + ")");
        var fresh = GraphicsSettings.Defaults(); fresh.Recommend(tuning(intel));
        Need(!fresh.VendorLatency && fresh.Field("vendor_latency") == null,"the recommendation never asks for the mode");
        Environment.SetEnvironmentVariable(LowLatency.AntiLagSwitch,"1");
        Need(tuned(amd) == "on" && tuned(intel) == "off","KELVAROQ_ANTILAG2=1: Anti-Lag 2 on (" + cards() + ")");
        Environment.SetEnvironmentVariable(LowLatency.AntiLagSwitch,null);
        Environment.SetEnvironmentVariable(LowLatency.XellSwitch,"1");
        Need(tuned(intel) == "on" && tuned(amd) == "off","KELVAROQ_XELL=1: XeLL on (" + cards() + ")");
        var armedArc = tuning(intel);
        Environment.SetEnvironmentVariable(LowLatency.XellSwitch,null);
        Environment.SetEnvironmentVariable(LowLatency.ProfileSwitch,"1");
        Need(tuned(amd) == "on" && tuned(intel) == "on","the lever at 1: both on (" + cards() + ")");
        Environment.SetEnvironmentVariable(LowLatency.XellSwitch,"0");
        Need(tuned(intel) == "off" && tuned(amd) == "on","the lever at 1, KELVAROQ_XELL=0: its own switch first (" + cards() + ")");
        Environment.SetEnvironmentVariable(LowLatency.XellSwitch,null);
        Environment.SetEnvironmentVariable(LowLatency.ProfileSwitch,"0");
        Need(tuned(amd) == "off" && tuned(intel) == "off" && tuned(nvidia) == "on","the lever at 0: both off, Reflex on (" + cards() + ")");
        Environment.SetEnvironmentVariable(LowLatency.ProfileSwitch,null);
        var arc = tuning(intel); var rx = tuning(amd);
        Need(BuiltInPresets.Ps5ProFor(arc,null)["reflex"] as string == "off" && BuiltInPresets.Ps5ProFor(rx,null)["reflex"] as string == "off"
            && BuiltInPresets.Ps5ProFor(armedArc,null)["reflex"] as string == "on","PS5 Pro: off on request, XeLL on once set up");
        var game = new GameEntry { console = arc.Console }; var prefs = new Preferences { console = arc.Console };
        var file = GraphicsSettings.Defaults(); file.Reflex = "off";
        Need(!Optimizer.Diff(arc,file,game,prefs,false).Any(c => c.Key == "reflex")
            && !Optimizer.Diff(rx,file,new GameEntry { console = rx.Console },new Preferences { console = rx.Console },false).Any(c => c.Key == "reflex"),
            "on request: never counted by the recommendation");
        Need(Optimizer.Diff(armedArc,file,new GameEntry { console = armedArc.Console },new Preferences { console = armedArc.Console },false)
            .Any(c => c.Key == "reflex" && (string)c.Picked == "on"),"Intel with KELVAROQ_XELL=1: XeLL off is a difference from the recommendation");

        Func<Gpu,string,string> cli = (gpu,value) => CliPlanner.StaticLock(Pc(gpu),"series-x")("reflex",value);
        Need(LowLatency.NoBoostRefusal == "AMD Anti-Lag 2 has no Boost" && cli(amd,"on") == null && cli(amd,"off") == null && cli(amd,"boost") == LowLatency.NoBoostRefusal,
            "AMD: On taken, Boost refused (" + cli(amd,"boost") + ")");
        Need(cli(intel,"boost") == null && cli(intel,"on") == null && cli(nvidia,"boost") == null,"Intel and NVIDIA: every level");
        Need(LowLatency.Refusal(0x1414,"on") == LowLatency.NvidiaRefusal && cli(Card("Microsoft Basic Render Driver",0x1414,0),"off") == null,"another maker: Off alone");

        Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch," 0 ");
        Need(!LowLatency.OneRow && LowLatency.Maker(LowLatency.OneRow,amd,null) == null && LowLatency.Maker(LowLatency.OneRow,intel,Caps(Xell,true,null,null,null,null)) == null,
            "the switch at 0: no maker's row");
        Need(tuned(nvidia) == "on" && tuned(amd) == "off" && tuned(intel) == "off" && !LowLatency.ArmedByDefault(intel),"the switch at 0: test.43's table (" + cards() + ")");
        Environment.SetEnvironmentVariable(LowLatency.XellSwitch,"1");
        Need(tuned(intel) == "off" && !LowLatency.ArmedByDefault(intel),"the switch at 0, KELVAROQ_XELL=1: no XeLL alone, as test.43 (" + cards() + ")");
        Environment.SetEnvironmentVariable(LowLatency.XellSwitch,null);
        Need(cli(amd,"on") == LowLatency.NvidiaRefusal && cli(intel,"boost") == LowLatency.NvidiaRefusal && cli(amd,"off") == null && LowLatency.NvidiaRefusal == "NVIDIA Reflex needs an NVIDIA card",
            "the switch at 0: test.43's CLI");
        vars = new StringDictionary(); vars[LowLatency.OneRowSwitch] = "0";
        LowLatency.ApplyLaunch(vars,amd,true);
        Need(!vars.ContainsKey(LowLatency.AntiLagSwitch),"the switch at 0: nothing set at the engine's start");
        Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch,null);
    }
}

internal sealed partial class Shell {
    internal static void LowLatency44WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("lowLatency44 (window): " + what); };
        LowLatency44Checks.Clean(() => {
            foreach (string code in new[]{"en","fr","pl","zh-CN"}) {
                var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
                string reflexName = GameMenu.Label(Setting("reflex"),code,false), amdName = shell.M("menu.antilag"), intelName = shell.M("menu.xell");
                string noBoost = shell.M("menu.latency.no_boost"), next = shell.M("menu.status.next"), changed = shell.M("menu.status.pending");
                Func<string,bool,GraphicsSettings> settings = (reflex,antiLag) => {
                    var g = GraphicsSettings.Defaults(); g.Upscaler = "fsr"; g.FrameGeneration = "off"; g.Reflex = reflex;
                    if (!antiLag) g.AntiLag = false;
                    return g;
                };
                Func<string,int> named = name => Logical(shell.sectionHost).OfType<OptRow>().Count(r => NameOf(r) == name);
                Func<string> rows = () => String.Join(" | ",Logical(shell.sectionHost).OfType<OptRow>().Select(NameOf));
                Func<OptRow,int> picked = r => ChoicesOf(r).FindIndex(b => b.IsChecked == true);
                Func<OptRow,string,bool> helped = (r,key) => r != null && Logical(r).OfType<TextBlock>().Any(t => (t.Text ?? "").Contains(shell.M(key)));
                const string amd = "AMD Radeon RX 9070 XT", intel = "Intel Arc B580", nvidia = "NVIDIA GeForce RTX 4070";

                BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,null,settings("on",false));
                var row = RowNamed(shell,amdName);
                need(row != null && named(amdName) == 1 && RowNamed(shell,reflexName) == null && !Logical(row).OfType<CheckBox>().Any(),
                    code + ": AMD: one row, AMD Anti-Lag 2's, no NVIDIA Reflex nor test.43's switch (" + rows() + ")");
                need(helped(row,"menu.antilag.help") && ChoicesOf(row).Count == 3 && picked(row) == 0 && RowOpen(row,amdName),
                    code + ": AMD before any game: its help, free, Off until asked (" + picked(row) + ")");
                need(!ChoicesOf(row)[2].IsEnabled && (ChoicesOf(row)[2].ToolTip as string) == noBoost,code + ": AMD: Boost greyed with its reason");
                ChoicesOf(row)[1].IsChecked = true;
                need(shell.demoGraphics.Reflex == "on" && shell.demoGraphics.VendorLatency && Equals(shell.demoGraphics.Field("vendor_latency"),true)
                    && shell.demoGraphics.AntiLag && Equals(shell.demoGraphics.Field("anti_lag"),true),code + ": AMD: On picked writes reflex, vendor_latency and anti_lag");
                row = RowNamed(shell,amdName);
                need(row != null && picked(row) == 1 && RowOpen(row,amdName),code + ": AMD: On shown once asked");
                ChoicesOf(row)[0].IsChecked = true;
                need(shell.demoGraphics.Reflex == "off" && !shell.demoGraphics.VendorLatency && shell.demoGraphics.Field("vendor_latency") == null,
                    code + ": AMD: Off picked writes reflex off and vendor_latency off");
                Environment.SetEnvironmentVariable(LowLatency.AntiLagSwitch,"1");
                BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,null,settings("on",true));
                row = RowNamed(shell,amdName);
                need(row != null && RowOpen(row,amdName) && picked(row) == 1,code + ": AMD, KELVAROQ_ANTILAG2=1: the file's On");
                Environment.SetEnvironmentVariable(LowLatency.AntiLagSwitch,"0");
                BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,null,settings("on",true));
                row = RowNamed(shell,amdName);
                need(row != null && !RowOpen(row,amdName) && RowSays(row,GameMenu.Format(shell.M("menu.status.forced"),"KELVAROQ_ANTILAG2=0")),code + ": AMD, KELVAROQ_ANTILAG2=0: locked");
                Environment.SetEnvironmentVariable(LowLatency.AntiLagSwitch,null);
                BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,LowLatency44Checks.Caps(LowLatency.AntiLag,true,null,null,null,"failed"),settings("on",true));
                row = RowNamed(shell,amdName);
                string failed = shell.M("menu.antilag.sample") + " · " + shell.M("menu.antilag.failed");
                need(row != null && !RowOpen(row,amdName) && RowSays(row,failed),code + ": AMD after a game whose SDK failed: locked, " + failed);
                BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,LowLatency44Checks.Caps(LowLatency.AntiLag,true,null,null,null,"on"),settings("on",true));
                row = RowNamed(shell,amdName);
                need(row != null && RowOpen(row,amdName) && RowSays(row,shell.M("menu.antilag.sample") + " · " + shell.M("on")),code + ": AMD after a game that ran it: free, its sample");
                shell.playing = true;
                try {
                    BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,LowLatency44Checks.NotAsked(LowLatency.AntiLag),settings("on",true));
                    row = RowNamed(shell,amdName);
                    need(row != null && RowOpen(row,amdName) && picked(row) == 0 && RowSays(row,next) && !RowSays(row,changed),code + ": AMD during a game without it: free, " + next);
                    ChoicesOf(row)[1].IsChecked = true;
                    row = RowNamed(shell,amdName);
                    need(shell.demoGraphics.VendorLatency && row != null && picked(row) == 1 && RowSays(row,changed),code + ": AMD during a game, On picked: " + changed);
                } finally { shell.playing = false; }
                BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,LowLatency44Checks.NotAsked(LowLatency.AntiLag),settings("on",true));
                need(!RowSays(RowNamed(shell,amdName),next),code + ": AMD after that game: no note");
                var sweep = shell.CliSweepLock(GameMenu.Find("reflex"),GraphicsSettings.Defaults(),"series-x");
                need(sweep("on") == null && sweep("off") == null && sweep("boost") == LowLatency.NoBoostRefusal,code + ": AMD: the CLI's sweep takes Off and On, not Boost");

                BuildUpscaling(shell,"lowLatency44",intel,0x8086,12,null,settings("on",true));
                row = RowNamed(shell,intelName);
                need(row != null && named(intelName) == 1 && RowNamed(shell,reflexName) == null && RowNamed(shell,amdName) == null,code + ": Intel: one row, Intel XeLL's (" + rows() + ")");
                need(helped(row,"menu.xell.help") && ChoicesOf(row).Count == 3 && RowOpen(row,intelName) && picked(row) == 0 && ChoicesOf(row)[2].IsEnabled,
                    code + ": Intel before any game: its help, free, Off until asked, Boost a choice");
                ChoicesOf(row)[2].IsChecked = true;
                row = RowNamed(shell,intelName);
                need(shell.demoGraphics.Reflex == "boost" && shell.demoGraphics.VendorLatency && row != null && picked(row) == 2,code + ": Intel: Boost written and shown");
                need(shell.OptLabel("reflex") == intelName && shell.OptReason(new TuneChange { Key = "reflex", Reason = "nvidia" }) == null,
                    code + ": Intel: the recommendation names XeLL, not an NVIDIA card");
                need(shell.CliSweepLock(GameMenu.Find("reflex"),GraphicsSettings.Defaults(),"series-x")("boost") == null,code + ": Intel: the CLI's sweep takes Boost");
                BuildUpscaling(shell,"lowLatency44",intel,0x8086,12,LowLatency44Checks.Caps(LowLatency.Xell,true,null,null,"no runtime",null),settings("on",true));
                row = RowNamed(shell,intelName);
                need(row != null && !RowOpen(row,intelName) && RowSays(row,"no runtime"),code + ": Intel after a game that refused XeLL: locked with the engine's reason");
                Environment.SetEnvironmentVariable(LowLatency.XellSwitch,"0");
                BuildUpscaling(shell,"lowLatency44",intel,0x8086,12,null,settings("on",true));
                row = RowNamed(shell,intelName);
                need(row != null && !RowOpen(row,intelName) && RowSays(row,GameMenu.Format(shell.M("menu.status.forced"),"KELVAROQ_XELL=0")),code + ": Intel, KELVAROQ_XELL=0: locked");
                Environment.SetEnvironmentVariable(LowLatency.XellSwitch,null);

                var dlss = settings("on",true); dlss.Upscaler = "dlss";
                BuildUpscaling(shell,"lowLatency44",nvidia,0x10de,12,null,dlss);
                row = RowNamed(shell,reflexName);
                need(row != null && RowOpen(row,reflexName) && picked(row) == 1 && RowNamed(shell,amdName) == null && RowNamed(shell,intelName) == null,
                    code + ": NVIDIA: Reflex's row, free, the file's On (" + rows() + ")");
                need(shell.OptLabel("reflex") == shell.T("reflex"),code + ": NVIDIA: the recommendation names Reflex");

                Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch,"0");
                BuildUpscaling(shell,"lowLatency44",amd,0x1002,16,null,settings("on",true));
                row = RowNamed(shell,reflexName);
                var lag = RowNamed(shell,amdName);
                need(row != null && !RowOpen(row,reflexName) && picked(row) == 0 && RowSays(row,shell.Capital(shell.M("panel.not_nvidia")))
                    && lag != null && Logical(lag).OfType<CheckBox>().Any(),code + ": " + LowLatency.OneRowSwitch + "=0: test.43's rows on AMD (" + rows() + ")");
                BuildUpscaling(shell,"lowLatency44",intel,0x8086,12,null,settings("on",true));
                row = RowNamed(shell,reflexName);
                need(row != null && !RowOpen(row,reflexName) && RowNamed(shell,intelName) == null && shell.OptLabel("reflex") == shell.T("reflex"),
                    code + ": " + LowLatency.OneRowSwitch + "=0: Reflex locked on Intel (" + rows() + ")");
                Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch,null);
            }
        });
        Console.WriteLine("lowLatency44 (window): AMD Anti-Lag 2's row on an AMD card (free, Off until asked, On writing reflex, vendor_latency and anti_lag, Off both off,"
            + " Boost greyed, KELVAROQ_ANTILAG2 at 1 and 0, the SDK's failure and sample, the next launch during a game without it), Intel XeLL's on an Intel card (free,"
            + " Boost written, a game's refusal and KELVAROQ_XELL=0), Reflex's on NVIDIA; the recommendation and the CLI; " + LowLatency.OneRowSwitch + "=0 test.43's rows;"
            + " English, French, Polish and Chinese");
    }
}
}
