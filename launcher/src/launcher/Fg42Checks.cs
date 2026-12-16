// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class Fg42Checks {
    internal static Dictionary<string,object> RouteNotAsked(string most) {
        var caps = Files.Json.Deserialize<Dictionary<string,object>>(Demo.RouteCapabilities("rtx30","on",null));
        var generators = (Dictionary<string,object>)((Dictionary<string,object>)caps["frame_generation"])["generators"];
        foreach (var name in FrameGen.Generators)
            generators[name] = new Dictionary<string,object> { {"available",false}, {"reason",null}, {"reason_id","not_asked"}, {"multipliers",new Dictionary<string,object>()} };
        ((Dictionary<string,object>)caps[DlssFgRtx2030.Field])["most"] = most;
        return caps;
    }
    static string Accepted(FrameGen f) { return String.Join(",",f.Accepts["dlss"].OrderBy(c => FrameGen.Multiplier(c)).ToArray()); }
    static FrameGen After(Dictionary<string,object> caps,bool on) {
        var f = FrameGen.From(caps); f.Available["fsr"] = true; f.Accepts["fsr"].Add("2x"); f.MfgNext(true,true); f.RouteNext(on,true);
        return f;
    }

    internal static void RouteMost() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("routeMost42: " + what); };
        var f = After(RouteNotAsked("4x"),true);
        string got = Accepted(f);
        need(got == "2x,3x,4x","most 4x: accepted " + got + " instead of 2x,3x,4x");
        need(f.RouteOn && f.Dlss && f.Route.Most == "4x" && !f.Fsr && f.Locked("2x","fsr") == "fgFsrRoute","most 4x: the route holds, FSR refused for it");
        foreach (string c in new[]{"2x","3x","4x"})
            need(f.Locked(c,"dlss") == null && f.Locked(c,null) == null && f.Generator(c,null) == "dlss" && f.ExperimentalOn(c,null),"most 4x: " + c + " by DLSS, experimental");
        foreach (string c in new[]{"5x","6x","8x","dynamic"})
            need(f.Locked(c,"dlss") == "fgNotOffered","most 4x: " + c + " not offered, never an RTX 50's reason (" + f.Locked(c,"dlss") + ")");
        f = After(RouteNotAsked("3x"),true);
        need(Accepted(f) == "2x,3x" && f.Locked("4x","dlss") == "fgNotOffered","most 3x: x2 and x3 (" + Accepted(f) + ")");
        foreach (string most in new[]{"2x",null,"dynamic","9x","x"}) {
            f = After(RouteNotAsked(most),true);
            need(f.RouteOn && Accepted(f) == "2x" && f.Locked("3x","dlss") == "fgNotOffered","most " + (most ?? "none") + ": x2 alone (" + Accepted(f) + ")");
        }
        need(DlssFgRtx2030.Most == "2x","the launcher's own most, while the engine said none: x2");
        var said = RouteNotAsked("4x"); ((Dictionary<string,object>)said[DlssFgRtx2030.Field])["said"] = "6x";
        f = After(said,true);
        need(f.Route.Most == "4x" && Accepted(f) == "2x,3x,4x" && f.Locked("6x","dlss") == "fgNotOffered","Streamline's word beside it: the engine's most stands (" + Accepted(f) + ")");
        var held = Files.Json.Deserialize<Dictionary<string,object>>(Demo.RouteCapabilities("rtx30","on",null));
        ((Dictionary<string,object>)held[DlssFgRtx2030.Field])["most"] = "4x";
        f = FrameGen.From(held); f.DlssNeedsHags = true; f.Accepts["dlss"].Clear(); f.RouteNext(true,true);
        need(f.RouteOn && Accepted(f) == "2x,3x,4x" && f.Locked("2x","dlss") == "fgNeedsHags" && f.Locked("3x","dlss") == "fgNeedsHags" && f.Locked("4x","dlss") == "fgNeedsHags",
            "the scheduler off: x2 to x4 wait for it (" + Accepted(f) + ")");
        f = FrameGen.From(held); f.RouteNext(true,true);
        need(f.RouteOn && Accepted(f) == "2x,3x,4x","the engine's multipliers stand (" + Accepted(f) + ")");
        var dlssBlock = (Dictionary<string,object>)((Dictionary<string,object>)((Dictionary<string,object>)held["frame_generation"])["generators"])["dlss"];
        foreach (string c in new[]{"3x","4x"}) ((Dictionary<string,object>)((Dictionary<string,object>)dlssBlock["multipliers"])[c])["accepted"] = false;
        f = FrameGen.From(held); f.RouteNext(true,true);
        need(f.RouteOn && Accepted(f) == "2x" && f.Locked("3x","dlss") == "fgNotOffered","the engine's x2 alone stands (" + Accepted(f) + ")");
        need(After(RouteNotAsked("4x"),DlssFgRtx2030.On(GraphicsSettings.Defaults())).RouteOn,"the option by default: on");
        f = After(RouteNotAsked("4x"),false);
        need(!f.RouteOn && !f.Dlss && f.Accepts["dlss"].Count == 0 && f.Fsr && f.Accepts["fsr"].SetEquals(new[]{"2x"}) && f.Locked("2x","dlss") == "fgNoDlssStreamline",
            "off since: the family, FSR x2");
        Console.WriteLine("routeMost42: DLSS through Streamline on an RTX 20 or 30 from x2 up to the engine's most (x2 until it said more, a word it cannot take as x2), never dynamic;"
            + " beyond it not offered; the scheduler's wait; the engine's own multipliers kept; off since, the family");
    }

    internal static void MfgRoute() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("mfgRoute42: " + what); };
        Func<string,Gpu> card = name => new Gpu { name = name, vendor = 0x10de, vram = 8L << 30 };
        foreach (var gpu in new[]{card("NVIDIA GeForce RTX 3070"),card("NVIDIA GeForce RTX 2070 SUPER"),card("NVIDIA RTX A4000")})
            foreach (bool on in new[]{true,false}) {
                need(MfgUnlocker.Status(null,gpu,on,true)[0] == "mfgRtx2030Route",gpu.name + ": the family's line");
                foreach (string id in new[]{"rtx2030_route","rtx30_no_streamline","rtx20_no_streamline"})
                    need(MfgUnlocker.Status(new MfgReport { ReasonId = id },gpu,on,true)[0] == "mfgRtx2030Route",gpu.name + ": the line after " + id);
            }
        need(MfgUnlocker.Status(new MfgReport { ReasonId = "rtx2030_route", Loaded = true, Most = "4x" },card("NVIDIA GeForce RTX 3070"),true,true)[0] == "mfgRtx2030Route",
            "loaded for the route: its line, not the RTX 40's");
        need(MfgUnlocker.Status(null,card("NVIDIA GeForce RTX 4070"),true,true)[0] == "mfgNext","an RTX 40: its own line");
        var gone = new[]{"ce que Kelvaroq ne fait pas","which Kelvaroq does not","das tut Kelvaroq nicht","Kelvaroq no lo hace","cosa che Kelvaroq non fa",
            "o que o Kelvaroq não faz","Kelvaroq его не использует"};
        var en = new Locale("en");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            string label = GameMenu.Tr(code,DlssFgRtx2030.MenuKey), line = l.T("mfgRtx2030Route",label);
            need(!l.Strings.ContainsKey("mfgNoStreamline") && l.Strings["mfgRtx2030Route"].Contains("{0}"),code + ": the key renamed, the option's name given");
            need(line.Contains(label) && line.Contains("RTX 30") && line.Contains("20") && line.Contains("×4"),code + ": the line names the option and x4 (" + line + ")");
            need(!line.Contains("Streamline") && !line.Contains("Kelvaroq") && line.Length - label.Length <= 130,code + ": plain and short (" + line + ")");
            need(code == "en" || l.Strings["mfgRtx2030Route"] != en.Strings["mfgRtx2030Route"],code + ": its own words");
            foreach (var pair in l.Strings)
                foreach (string words in gone)
                    need(pair.Value.IndexOf(words,StringComparison.OrdinalIgnoreCase) < 0,code + ": " + pair.Key + " still says \"" + words + "\"");
            string dlss = l.T("fgNoDlssStreamline");
            need(dlss.Contains("×4") && dlss.Contains("DLSS") && dlss.Contains("FSR") && !dlss.Contains("Streamline") && dlss.Length <= 160,code + ": the DLSS line says x4 (" + dlss + ")");
            string help = GameMenu.Tr(code,DlssFgRtx2030.MenuKey + ".help");
            need(help.Contains("×4") && !help.Contains("×2") && help.Contains("Streamline"),code + ": F10's line says x4 (" + help + ")");
        }
        Console.WriteLine("mfgRoute42: the unlock's line on an RTX 20 or 30 (the family, the route, these cards' reasons) names F10's DLSS option and x4 in " + Locale.Codes.Length
            + " languages; the sentence that said Kelvaroq does not go through Streamline gone; the DLSS line and F10's line say x4");
    }

    internal static void XessNoMfg() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("xessNoMfg42: " + what); };
        Func<string,int,Gpu> card = (name,vendor) => new Gpu { name = name, vendor = vendor, vram = 12L << 30 };
        foreach (var gpu in new[]{card("NVIDIA GeForce RTX 3070",0x10de),card("NVIDIA GeForce RTX 4070",0x10de),card("NVIDIA GeForce RTX 5080",0x10de),
                card("AMD Radeon RX 9070 XT",0x1002),card("NVIDIA GeForce GTX 1660",0x10de)}) {
            var f = FrameGen.For(gpu,true,null); f.MfgNext(true,true); f.RouteNext(false,true); f.XessNext(true); f.XefgNext(null);
            need(f.Xefg == "not_offered" && f.Locked("2x","xess") == null && f.Locked("3x","xess") == "xefgNoMfgModel" && f.Locked("4x","xess") == "xefgNoMfgModel",
                gpu.name + ": XeSS x3 and x4 for Intel's model");
            foreach (string c in new[]{"3x","4x"})
                foreach (string generator in new[]{null,"dlss","fsr"})
                    need(f.Locked(c,generator) != "xefgNoMfgModel",gpu.name + ": " + c + " under " + (generator ?? "Automatique") + ", not XeSS's reason");
        }
        var arc = FrameGen.For(card("Intel Arc B580",0x8086),true,null); arc.XessNext(true); arc.XefgNext(null);
        need(arc.Intel == true && arc.Locked("3x","xess") == "fgNotOffered","Intel's card: the runtime's own, not this reason");
        var en = new Locale("en");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            string model = l.T("xefgNoMfgModel"), route = l.T("xefgTryRoute");
            need(model.Contains("XeSS") && model.Contains("Intel") && !model.Contains("×") && model.Length <= 80,code + ": Intel's model (" + model + ")");
            need(route.Contains("DLSS") && route.Contains("×3") && route.Contains("×4") && route.Length <= 80,code + ": DLSS's route named (" + route + ")");
            need(code == "en" || (model != en.T("xefgNoMfgModel") && route != en.T("xefgTryRoute")),code + ": its own words");
            foreach (string words in new[]{model,route})
                need(words.IndexOf("://",StringComparison.Ordinal) < 0 && words.IndexOf('\n') < 0 && words.ToLowerInvariant().IndexOf("unlock") < 0
                    && words.IndexOf("dashdogy",StringComparison.OrdinalIgnoreCase) < 0,code + ": no link, no unlock, no author (" + words + ")");
        }
        Console.WriteLine("xessNoMfg42: XeSS x3 and x4 refused on NVIDIA and AMD cards for Intel's multi-frame model, never for another generator, Intel's own unchanged;"
            + " the words in " + Locale.Codes.Length + " languages");
    }

    internal const string RouteTakenLine = "mfg unlocker   DLSS frame generation on an RTX 20 or 30 (unofficial, experimental): taken on this rtx30 (on), through Streamline,"
        + " up to 4x within what Streamline says of the card (KELVAROQ_DLSS_ROUTE_MFG)";

    internal static void RouteGuard(string root) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("routeGuard42: " + what); };
        var at = new DateTime(2026,12,14,10,0,0,DateTimeKind.Utc);
        string cause = DlssFgRtx2030.FallbackCause(true,true,false,"on",null,at);
        need(cause == "before_world","a start that stopped before the world: " + (cause ?? "none") + " instead of before_world");
        need(DlssFgRtx2030.FallbackCause(true,true,false,"on",at,at.AddSeconds(30)) == "entering_world" && DlssFgRtx2030.FallbackCause(true,true,false,"on",at,at.AddSeconds(59)) == "entering_world",
            "a start that stopped as it entered the world");
        need(DlssFgRtx2030.FallbackCause(true,true,false,"on",at,at.AddSeconds(60)) == null && DlssFgRtx2030.FallbackCause(true,true,false,"on",at,at.AddMinutes(10)) == null,
            "a start that reached the world keeps it");
        need(DlssFgRtx2030.FallbackCause(false,true,false,"on",null,at) == null,"the player's own stop keeps it");
        need(DlssFgRtx2030.FallbackCause(true,false,false,"on",null,at) == null && DlssFgRtx2030.FallbackCause(true,true,true,"on",null,at) == null,
            "the option off, or imposed by the tests' variable: left as it is");
        need(DlssFgRtx2030.FallbackCause(true,true,false,null,null,at) == null && DlssFgRtx2030.FallbackCause(true,true,false,"forced",null,at) == null,
            "the route not taken, or taken by the tests' variable: nothing");

        string taken = RouteTakenLine, e = ((char)27).ToString();
        need(DlssFgRtx2030.Said(taken) == "on" && DlssFgRtx2030.Said(taken.Replace("rtx30","rtx20")) == "on","the route taken on an RTX 30 or 20");
        need(DlssFgRtx2030.Said("2026-12-14T10:00:00Z  INFO kelvaroq_engine::mfg_unlocker: " + taken) == "on" && DlssFgRtx2030.Said(e + "[32mmfg unlocker" + e + "[0m" + taken.Substring(12)) == "on",
            "traced or coloured");
        need(DlssFgRtx2030.Said(taken.Replace("(on)","(forced)")) == "forced" && DlssFgRtx2030.Said(taken.Replace("rtx30","rtx40")) == null,"the tests' variable, another card");
        need(DlssFgRtx2030.Said("mfg unlocker   DLSS frame generation on an RTX 20 or 30: off (third_party_ngx): version.dll is loaded from the engine's folder") == null
            && DlssFgRtx2030.Said("mfg unlocker   loaded before the host device: MFG Unlocker 1.7.3 (unofficial) on this rtx30 (rtx2030_route); " + taken.Substring(15)) == null
            && DlssFgRtx2030.Said("scene          shown: the title's first frame") == null && DlssFgRtx2030.Said(null) == null,"other lines: nothing");
        var journal = new JournalSession();
        journal.Push("mfg unlocker   loading MFG Unlocker 1.7.3 (unofficial) on this rtx30: mfg-unlocker\\MFGUnlocker.dll, its menu on F24, no log file of its own");
        need(journal.RouteTaken == null && journal.MfgAsked,"the unlock's loading line: not the route's");
        journal.Push(taken); journal.Push(taken.Replace("(on)","(forced)"));
        need(journal.RouteTaken == "on" && journal.SceneAt == null,"the route's first line kept");
        journal.Push("scene          shown: the title's first frame of 500 draws or more");
        need(journal.SceneAt.HasValue,"the world's first frame");

        string game = Path.Combine(root,"route-game"), file = GraphicsSettings.PathIn(game);
        var g = GraphicsSettings.Ensure(game,"en");
        need(DlssFgRtx2030.On(g) && !File.ReadAllText(file).Contains(DlssFgRtx2030.Field),"on by default, no key");
        string report = Path.Combine(root,"crash-20261214-100020.txt");
        File.WriteAllText(report,"cause: crash\nsummary: the device was removed");
        var entry = new GameEntry { path = Path.Combine(root,"bin","sample.exe") };
        need(DlssFgRtx2030.TurnOff(game,entry,-2005270523,"0x887A0005","before_world",report,root,at),"turned off");
        var after = GraphicsSettings.Load(game);
        need(!DlssFgRtx2030.On(after) && Equals(after.Field(DlssFgRtx2030.Field),false) && MfgUnlocker.On(after) && MfgUnlocker.ByDefault(after),
            "graphics.json: the route off, the RTX 40's option untouched");
        need(entry.routeFallback != null && entry.routeFallback.cause == "before_world" && entry.routeFallback.code == -2005270523 && entry.routeFallback.at == "2026-12-14T10:00:00Z"
            && entry.mfgFallback == null,"the game marked");
        need(File.ReadAllText(report) == "cause: crash\nsummary: the device was removed\ndlss route fallback: DLSS frame generation on an RTX 20 or 30 turned off for the next session"
            + " by the launcher (exit 0x887A0005, before the world)\n","the line at the end of the engine's report");
        var start = new System.Diagnostics.ProcessStartInfo();
        var mark = DlssFgRtx2030.Prepare(start,entry,after);
        need(mark == entry.routeFallback && start.EnvironmentVariables[DlssFgRtx2030.FallbackVariable] == "before_world" && DlssFgRtx2030.FallbackVariable == "KELVAROQ_DLSS_ROUTE_FALLBACK",
            "the cause told to the engine");
        entry.routeFallback.cause = "entering_world";
        DlssFgRtx2030.Prepare(start,entry,after);
        need(start.EnvironmentVariables[DlssFgRtx2030.FallbackVariable] == "entering_world","its own cause");
        need(DlssFgRtx2030.Prepare(start,new GameEntry(),after) == null && !start.EnvironmentVariables.ContainsKey(DlssFgRtx2030.FallbackVariable),"another game: nothing told");
        need(SettingsChanged.HeldFor(entry,after).Contains(DlssFgRtx2030.Field) && SettingsChanged.HeldFor(new GameEntry(),after).Length == 0,"held out of the game's count");
        var p = new Preferences { data = Path.Combine(root,"route-data"), cache = Path.Combine(root,"route-cache") };
        string prefsHome = Path.Combine(root,"route-prefs"); p.library.Add(entry); p.Write(prefsHome);
        var back = Preferences.Load(prefsHome).library.Single();
        need(back.routeFallback != null && back.routeFallback.cause == "entering_world" && back.routeFallback.code == -2005270523,"kept in the settings");
        entry.routeFallback.cause = "other"; p.Write(prefsHome);
        need(Preferences.Load(prefsHome).library.Single().routeFallback == null,"an unknown cause dropped");
        entry.routeFallback = new MfgFallback { at = "2026-12-14T10:00:30Z", code = 3, cause = "before_world" };
        DlssFgRtx2030.Reactivate(game,entry);
        var again = GraphicsSettings.Load(game);
        need(DlssFgRtx2030.On(again) && again.Field(DlssFgRtx2030.Field) == null && entry.routeFallback == null && DlssFgRtx2030.Shown(entry,again) == null,"turned on again: the key and the mark gone");
        start.EnvironmentVariables[DlssFgRtx2030.FallbackVariable] = "before_world";
        need(DlssFgRtx2030.Prepare(start,entry,again) == null && !start.EnvironmentVariables.ContainsKey(DlssFgRtx2030.FallbackVariable),"nothing told to the engine any more");
        entry.routeFallback = new MfgFallback { at = "2026-12-14T10:00:30Z", code = 3, cause = "before_world" };
        need(DlssFgRtx2030.Shown(entry,again) == null && DlssFgRtx2030.Prepare(start,entry,again) == null,"the option on again elsewhere: the mark no longer counts");
        entry.routeFallback = null;
        var raw = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file)); raw["version"] = 99; File.WriteAllText(file,Files.Json.Serialize(raw));
        need(!DlssFgRtx2030.TurnOff(game,entry,3,"3","before_world",null,root,at) && entry.routeFallback == null,"a newer graphics.json: left as it is");

        string engine = Directory.CreateDirectory(Path.Combine(root,"route-native")).FullName;
        var foreign = new DlssFgRtx2030Report { State = "off", ReasonId = "third_party_ngx" };
        need(!DlssFgRtx2030.ThirdParty(null,engine) && !DlssFgRtx2030.ThirdParty(foreign,engine) && DlssFgRtx2030.ThirdParty(foreign,null)
            && !DlssFgRtx2030.ThirdParty(new DlssFgRtx2030Report { State = "off", ReasonId = "off_by_player" },null),"no file beside the engine: the engine's word where nothing is looked at");
        File.WriteAllText(Path.Combine(engine,DlssFgRtx2030.ThirdPartyFile),"a stand-in");
        need(DlssFgRtx2030.ThirdParty(null,engine) && DlssFgRtx2030.ThirdPartyFile == "version.dll","the file beside the engine");

        var en = new Locale("en");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            foreach (string key in new[]{"dlssFg2030FallbackBefore","dlssFg2030FallbackEntering","dlssFg2030Reactivated","dlssFg2030ThirdParty","mfgReactivate"}) {
                string text;
                need(l.Strings.TryGetValue(key,out text) && text.Trim().Length > 0 && text.Length <= 170 && text.IndexOf('\n') < 0 && text.IndexOf("://",StringComparison.Ordinal) < 0,code + ": " + key);
                string lower = text.ToLowerInvariant();
                need(lower.IndexOf("unlocker") < 0 && lower.IndexOf("dashdogy") < 0 && lower.IndexOf("mfg") < 0,code + ": " + key + " names no project nor author");
                need(code == "en" || text != en.Strings[key],code + ": " + key + ": its own words");
            }
            need(l.T("dlssFg2030FallbackBefore") != l.T("dlssFg2030FallbackEntering") && l.T("dlssFg2030ThirdParty").Contains("version.dll") && l.T("dlssFg2030ThirdParty").Contains("NGX"),
                code + ": the two causes, the file named");
        }
        Console.WriteLine("routeGuard42: a start with the route that stopped before the world or as it entered it turns it off; none that reached it, the player's stop, the tests'"
            + " variable or the route not taken; the engine's line read; graphics.json false, the game marked and kept, the report's line, the cause told at each start while"
            + " the option stays off, nothing once on again; a third-party version.dll said; the words in " + Locale.Codes.Length + " languages");
    }
}

internal sealed partial class Shell {
    static void BuildUpscaling(Shell shell,string suite,string gpu,int vendor,long gib,Dictionary<string,object> caps,GraphicsSettings g) {
        shell.hardware = Hardware.Sample();
        shell.hardware.gpus[0].name = gpu; shell.hardware.gpus[0].vendor = vendor; shell.hardware.gpus[0].vram = gib << 30;
        shell.demoCapabilities = caps;
        shell.demoGraphics = g;
        shell.current = shell.prefs.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
        shell.advancedOpen.Clear(); shell.unavailableOpen.Clear();
        shell.lastPageFailure = null;
        shell.RenderPage(false);
        if (shell.lastPageFailure != null) throw new InvalidOperationException(suite + ": " + gpu + ": the page failed (" + shell.lastPageFailure.Message + ")");
    }
    static RadioButton FgChoice(Shell shell,string label) {
        return Logical(shell.stage).OfType<RadioButton>().FirstOrDefault(r => (r.Content as string ?? "").StartsWith(label + " ",StringComparison.Ordinal));
    }
    static bool PageSays(Shell shell,string words) {
        return Logical(shell.stage).OfType<FrameworkElement>().Any(e => {
            var t = e as TextBlock;
            return (t != null && (t.Text ?? "").Contains(words)) || (e.ToolTip as string ?? "").Contains(words);
        });
    }

    internal static void RouteMost42WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("routeMost42: " + what); };
        foreach (string code in new[]{"fr","en","ru"}) {
            var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
            var g = GraphicsSettings.Defaults(); g.Upscaler = "dlss"; g.FrameGeneration = "2x";
            BuildUpscaling(shell,"routeMost42","NVIDIA GeForce RTX 3070",0x10de,8,Fg42Checks.RouteNotAsked("4x"),g);
            foreach (string label in new[]{"×2","×3","×4"}) {
                var r = FgChoice(shell,label);
                need(r != null && r.IsEnabled && (r.Content as string) == label + " (" + shell.T("fgExperimental") + ")",code + ": " + label + " offered, experimental");
            }
            var six = FgChoice(shell,"×6");
            need(six != null && !six.IsEnabled && (six.ToolTip as string) == shell.T("fgNotOffered"),code + ": ×6 not offered (" + (six == null ? "none" : six.ToolTip as string) + ")");
            need(!PageSays(shell,shell.T("fgNeedsRtx50")),code + ": no RTX 50's reason on the route");
            need(Logical(shell.stage).OfType<RadioButton>().Any(r => (r.Content as string ?? "").EndsWith(" · DLSS",StringComparison.Ordinal)),code + ": Automatique takes DLSS");
        }
        Console.WriteLine("routeMost42 (window): after a game through Streamline with most 4x, ×2 to ×4 offered and experimental, ×6 not offered, no RTX 50's reason");
    }

    internal static void MfgRoute42WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("mfgRoute42: " + what); };
        string unlockerBefore = Environment.GetEnvironmentVariable(MfgUnlocker.Env), adapterBefore = Environment.GetEnvironmentVariable("KELVAROQ_OVERLAY_ADAPTER");
        try {
            foreach (string code in new[]{"fr","en","ru"}) {
                var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
                string option = shell.T("mfgOption"), line = shell.T("mfgRtx2030Route",shell.M(DlssFgRtx2030.MenuKey));
                Func<bool> row = () => Logical(shell.stage).OfType<CheckBox>().Any(c => NameOf(c) == option);
                Func<GraphicsSettings> settings = () => { var g = GraphicsSettings.Defaults(); g.Upscaler = "dlss"; g.FrameGeneration = "2x"; return g; };
                Environment.SetEnvironmentVariable(MfgUnlocker.Env,null);
                Environment.SetEnvironmentVariable("KELVAROQ_OVERLAY_ADAPTER",null);
                BuildUpscaling(shell,"mfgRoute42","NVIDIA GeForce RTX 3070",0x10de,8,null,settings());
                need(!row() && !PageSays(shell,line),code + ": no unlock row on an RTX 30 by default");
                Environment.SetEnvironmentVariable(MfgUnlocker.Env,"1");
                Environment.SetEnvironmentVariable("KELVAROQ_OVERLAY_ADAPTER","0");
                BuildUpscaling(shell,"mfgRoute42","NVIDIA GeForce RTX 3070",0x10de,8,null,settings());
                need(row() && PageSays(shell,line),code + ": the variable's row, its line before any game (" + line + ")");
                var g2 = settings(); DlssFgRtx2030.Set(g2,true);
                BuildUpscaling(shell,"mfgRoute42","NVIDIA GeForce RTX 3070",0x10de,8,Files.Json.Deserialize<Dictionary<string,object>>(Demo.RouteCapabilities("rtx30","on",null)),g2);
                need(row() && PageSays(shell,line),code + ": its line after a game that took the route");
            }
        } finally {
            Environment.SetEnvironmentVariable(MfgUnlocker.Env,unlockerBefore);
            Environment.SetEnvironmentVariable("KELVAROQ_OVERLAY_ADAPTER",adapterBefore);
        }
        Console.WriteLine("mfgRoute42 (window): on an RTX 3070 the unlock's row only with its variable, its line naming F10's DLSS option and x4, before and after a game through the route");
    }

    internal static void XessNoMfg42WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("xessNoMfg42: " + what); };
        string variableBefore = Environment.GetEnvironmentVariable(XefgMfg.Env);
        try {
            Environment.SetEnvironmentVariable(XefgMfg.Env,null);
            foreach (string code in new[]{"fr","en","ru"}) {
                var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
                string model = shell.T("xefgNoMfgModel"), route = shell.T("xefgTryRoute"), both = model + " " + route;
                Func<string,GraphicsSettings> settings = generator => { var g = GraphicsSettings.Defaults(); g.Upscaler = "dlss"; g.FrameGeneration = "2x"; g.FrameGenerator = generator; return g; };
                Func<string,string,bool> refusedWith = (label,text) => { var r = FgChoice(shell,label); return r != null && !r.IsEnabled && (r.ToolTip as string) == text; };
                Func<string> said = () => { var r = FgChoice(shell,"×3"); return r == null ? "no ×3" : (r.ToolTip as string ?? "none"); };
                BuildUpscaling(shell,"xessNoMfg42","NVIDIA GeForce RTX 3070",0x10de,12,null,settings("xess"));
                need(refusedWith("×3",both) && refusedWith("×4",both),code + ": RTX 3070, Intel's model and DLSS's route (" + said() + ")");
                need(Logical(shell.stage).OfType<TextBlock>().Count(t => (t.Text ?? "").Contains(both)) == 1,code + ": RTX 3070, once in the row's line");
                foreach (var other in new Dictionary<string,int> { {"NVIDIA GeForce RTX 4070",0x10de}, {"AMD Radeon RX 7900 XTX",0x1002} }) {
                    BuildUpscaling(shell,"xessNoMfg42",other.Key,other.Value,12,null,settings("xess"));
                    need(refusedWith("×3",model) && refusedWith("×4",model) && !PageSays(shell,route),code + ": " + other.Key + ", Intel's model alone (" + said() + ")");
                    need(Logical(shell.stage).OfType<TextBlock>().Count(t => (t.Text ?? "").Contains(model)) == 1,code + ": " + other.Key + ", once in the row's line");
                }
                BuildUpscaling(shell,"xessNoMfg42","Intel Arc B580",0x8086,12,null,settings("xess"));
                need(!PageSays(shell,model) && !PageSays(shell,route),code + ": Intel's card, neither");
                foreach (string generator in new[]{null,"dlss","fsr"}) {
                    BuildUpscaling(shell,"xessNoMfg42","NVIDIA GeForce RTX 3070",0x10de,12,null,settings(generator));
                    need(!PageSays(shell,model) && !PageSays(shell,route),code + ": " + (generator ?? "Automatique") + " chosen, neither");
                }
            }
        } finally { Environment.SetEnvironmentVariable(XefgMfg.Env,variableBefore); }
        Console.WriteLine("xessNoMfg42 (window): XeSS ×3 and ×4 refused for Intel's model on NVIDIA and AMD cards, DLSS's route named on an RTX 3070, neither on Intel's card"
            + " nor under another generator");
    }

    internal static void RouteGuard42WindowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("routeGuard42: " + what); };
        string taken = Fg42Checks.RouteTakenLine, scene = "scene          shown: the title's first frame of 500 draws or more";
        string loading = "mfg unlocker   loading MFG Unlocker 1.7.3 (unofficial) on this rtx30: mfg-unlocker\\MFGUnlocker.dll, its menu on F24, no log file of its own";
        var prefs = new Preferences { onboarded = true, language = "en" };
        var window = new Shell(home,prefs,true);
        var entry = prefs.library[0];
        string title = Path.Combine(root,"route-title");
        Func<GraphicsSettings> fresh = () => {
            var x = GraphicsSettings.Ensure(title,"en"); DlssFgRtx2030.Set(x,true); MfgUnlocker.Set(x,true); x.Save(title,"launcher");
            entry.routeFallback = null; entry.mfgFallback = null;
            return GraphicsSettings.Load(title);
        };
        Func<string,int,TimeSpan,TimeSpan,bool,string[],Crash> session = (gpu,engineCode,lasted,ago,forced,lines) => {
            window.hardware = Hardware.Sample(); window.hardware.gpus[0].name = gpu; window.hardware.gpus[0].vram = 8L << 30;
            var journal = new JournalSession();
            foreach (string line in lines) journal.Push(line);
            var stopped = new Crash { Game = entry, Code = 1, EngineCode = engineCode, Duration = lasted };
            DateTime started = DateTime.UtcNow - ago;
            window.MfgFallBack(stopped,title,true,false,journal,started);
            window.RouteFallBack(stopped,title,true,forced,journal,started);
            return stopped;
        };
        string rtx30 = "NVIDIA GeForce RTX 3070";
        var lost = TimeSpan.FromSeconds(20);
        fresh();
        var crash = session(rtx30,unchecked((int)0x887A0005),lost,lost,false,new[]{loading,taken});
        var now = GraphicsSettings.Load(title);
        need(crash.RouteFallback == "before_world" && crash.MfgFallback == null && !DlssFgRtx2030.On(now) && MfgUnlocker.On(now) && MfgUnlocker.ByDefault(now),
            "a lost card before the world: the route off, MFG Unlocker's option untouched");
        need(entry.routeFallback != null && entry.routeFallback.cause == "before_world" && entry.mfgFallback == null,"the game marked");
        var start = new System.Diagnostics.ProcessStartInfo();
        need(DlssFgRtx2030.Prepare(start,entry,now) != null && start.EnvironmentVariables[DlssFgRtx2030.FallbackVariable] == "before_world","the next start told why");
        fresh();
        crash = session(rtx30,3,lost,lost,false,new[]{loading,taken,scene});
        need(crash.RouteFallback == "entering_world" && entry.routeFallback != null && entry.routeFallback.cause == "entering_world" && !DlssFgRtx2030.On(GraphicsSettings.Load(title)),
            "a stop as it entered the world: the route off");
        fresh();
        crash = session(rtx30,3,TimeSpan.FromMinutes(10),TimeSpan.FromMinutes(8),false,new[]{loading,taken,scene});
        need(crash.RouteFallback == null && entry.routeFallback == null && DlssFgRtx2030.On(GraphicsSettings.Load(title)),"a session that reached the world keeps it");
        foreach (string why in new[]{"variable","forced line","not taken"}) {
            fresh();
            crash = why == "variable" ? session(rtx30,3,lost,lost,true,new[]{loading,taken})
                : session(rtx30,3,lost,lost,false,why == "forced line" ? new[]{loading,taken.Replace("(on)","(forced)")} : new[]{loading});
            need(crash.RouteFallback == null && entry.routeFallback == null && DlssFgRtx2030.On(GraphicsSettings.Load(title)),why + ": kept");
        }
        fresh();
        crash = session("NVIDIA GeForce RTX 4070",3,lost,lost,false,new[]{loading.Replace("rtx30","rtx40"),taken.Replace("rtx30","rtx40")});
        now = GraphicsSettings.Load(title);
        need(crash.MfgFallback == "before_world" && crash.RouteFallback == null && !MfgUnlocker.On(now) && DlssFgRtx2030.On(now) && entry.routeFallback == null,
            "an RTX 4070: the RTX 40's guard alone");
        entry.mfgFallback = null;

        foreach (string code in new[]{"fr","en","ru"}) {
            var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
            var game = shell.prefs.library[0];
            string caption = shell.M(DlssFgRtx2030.MenuKey), before = shell.T("dlssFg2030FallbackBefore"), entering = shell.T("dlssFg2030FallbackEntering"),
                reactivate = shell.T("mfgReactivate"), foreign = shell.T("dlssFg2030ThirdParty");
            Func<GraphicsSettings> cut = () => { var x = GraphicsSettings.Defaults(); x.Upscaler = "dlss"; x.FrameGeneration = "2x"; DlssFgRtx2030.Set(x,false); return x; };
            Func<List<string>> rowTexts = () => shell.dlssFgRow == null ? new List<string>() : Logical(shell.dlssFgRow).OfType<TextBlock>().Select(t => t.Text ?? "").ToList();
            Func<Button> again = () => shell.dlssFgRow == null ? null : Logical(shell.dlssFgRow).OfType<Button>().FirstOrDefault(b => NameOf(b) == reactivate);
            Func<CheckBox> toggle = () => shell.dlssFgRow == null ? null : Logical(shell.dlssFgRow).OfType<CheckBox>().FirstOrDefault(c => NameOf(c) == caption);
            game.routeFallback = new MfgFallback { at = "2026-12-14T10:00:00Z", code = 3, cause = "before_world" };
            BuildUpscaling(shell,"routeGuard42",rtx30,0x10de,8,null,cut());
            need(rowTexts().Contains(before) && again() != null && again().IsEnabled && toggle() != null && toggle().IsChecked == false,
                code + ": the guard's line and Re-enable (" + String.Join(" | ",rowTexts()) + ")");
            again().RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            need(DlssFgRtx2030.On(shell.demoGraphics) && shell.demoGraphics.Field(DlssFgRtx2030.Field) == null && game.routeFallback == null,code + ": Re-enable: on, the mark gone");
            need(!rowTexts().Contains(before) && again() == null && toggle() != null && toggle().IsChecked == true,code + ": on again, the line gone");
            game.routeFallback = new MfgFallback { at = "2026-12-14T10:00:00Z", code = 3, cause = "entering_world" };
            BuildUpscaling(shell,"routeGuard42",rtx30,0x10de,8,null,cut());
            need(rowTexts().Contains(entering) && !rowTexts().Contains(before),code + ": the line as it entered the world");
            var sw = toggle();
            sw.IsChecked = true; sw.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            need(DlssFgRtx2030.On(shell.demoGraphics) && game.routeFallback == null && !rowTexts().Contains(entering),code + ": the switch on: the mark gone");
            BuildUpscaling(shell,"routeGuard42",rtx30,0x10de,8,null,cut());
            need(!rowTexts().Contains(before) && !rowTexts().Contains(entering) && again() == null && toggle().IsChecked == false,code + ": off by the player: no guard's line");
            var thirdParty = Files.Json.Deserialize<Dictionary<string,object>>(Demo.RouteCapabilities("rtx30","off",null));
            ((Dictionary<string,object>)thirdParty[DlssFgRtx2030.Field])["reason_id"] = "third_party_ngx";
            var on = GraphicsSettings.Defaults(); on.Upscaler = "dlss"; on.FrameGeneration = "2x";
            BuildUpscaling(shell,"routeGuard42",rtx30,0x10de,8,thirdParty,on);
            need(rowTexts().Contains(foreign) && !rowTexts().Contains(before) && toggle().IsChecked == true && game.routeFallback == null,code + ": the third-party file's line, nothing cut");
            BuildUpscaling(shell,"routeGuard42",rtx30,0x10de,8,null,on);
            need(!rowTexts().Contains(foreign),code + ": no such line otherwise");
            game.routeFallback = new MfgFallback { at = "2026-12-14T10:00:00Z", code = 3, cause = "before_world" };
            shell.demoGraphics = cut();
            var stopped = new Crash { Game = game, Code = 1, RouteFallback = "before_world" };
            var note = shell.RouteFallbackNote(stopped);
            var words = Logical(note).OfType<TextBlock>().Select(t => t.Text ?? "").ToList();
            var button = Logical(note).OfType<Button>().FirstOrDefault(b => NameOf(b) == reactivate);
            need(words.Contains(caption) && words.Contains(before) && button != null,code + ": the report's lines (" + String.Join(" | ",words) + ")");
            button.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
            words = Logical(note).OfType<TextBlock>().Select(t => t.Text ?? "").ToList();
            need(stopped.RouteFallback == null && game.routeFallback == null && DlssFgRtx2030.On(shell.demoGraphics) && words.Contains(shell.T("dlssFg2030Reactivated")) && !button.IsEnabled,
                code + ": the report's Re-enable");
        }
        Console.WriteLine("routeGuard42 (window): a lost card before the world and a stop as it entered it turn the route off on an RTX 3070, MFG Unlocker's option kept;"
            + " a session in the world, the tests' variable, the route not taken keep it; an RTX 4070's guard its own; the row's line and Re-enable, the switch, the report,"
            + " the third-party file's line");
    }
}
}
