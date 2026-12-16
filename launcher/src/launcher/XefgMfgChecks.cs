// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class XefgMfgChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("xefgMfg: " + what); }

    internal static string Capabilities(string tier,string xessMost,string state,string reasonId,string family,string most) {
        string xess = xessMost == null ? "{\"available\":null,\"reason\":null,\"reason_id\":\"not_asked\",\"version\":null,\"most\":null}"
            : "{\"available\":true,\"reason\":null,\"reason_id\":null,\"version\":\"1.3.1.78\",\"most\":\"" + xessMost + "\"}";
        string block = state == null ? "" : ",\"xefg_mfg\":{\"setting\":" + (reasonId == "off_by_player" ? "false" : "true") + ",\"state\":\"" + state + "\",\"reason_id\":\"" + reasonId
            + "\",\"reason\":\"the engine's words for " + reasonId + ".\",\"family\":" + (family == null ? "null" : "\"" + family + "\"") + ",\"runtime\":"
            + (state == "not_loaded" ? "null" : "\"1.3.1.78\"") + ",\"most\":" + (most == null ? "null" : "\"" + most + "\"") + ",\"ring\":false,\"experimental\":true}";
        return "{\"format\":\"kelvaroq-capabilities\",\"version\":1,\"card\":{\"tier\":\"" + tier + "\",\"video_memory_mb\":12288},\"frame_generation\":{\"generators\":{"
            + "\"dlss\":{\"available\":false,\"reason\":null,\"reason_id\":\"not_asked\",\"multipliers\":{}},"
            + "\"fsr\":{\"available\":true,\"reason\":null,\"reason_id\":null,\"multipliers\":{\"2x\":{\"accepted\":true}}}},\"xess\":" + xess + "}" + block + "}";
    }

    internal static void Run(string root) {
        string game = Path.Combine(root,"xefg-game"), file = GraphicsSettings.PathIn(game);
        Func<Dictionary<string,object>> json = () => Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
        var g = GraphicsSettings.Ensure(game,"en");
        Need(XefgMfg.Field == "xefg_mfg" && XefgMfg.On(g) && XefgMfg.ByDefault(g) && !json().ContainsKey(XefgMfg.Field),"on by default, no key in a new file");
        XefgMfg.Set(g,false); g.Save(game,"launcher");
        Need(json()[XefgMfg.Field] is bool && !(bool)json()[XefgMfg.Field] && !XefgMfg.On(GraphicsSettings.Load(game)) && !XefgMfg.ByDefault(GraphicsSettings.Load(game)),"off: false written");
        g = GraphicsSettings.Load(game); XefgMfg.Set(g,true); g.Save(game,"launcher");
        Need(!json().ContainsKey(XefgMfg.Field) && XefgMfg.On(GraphicsSettings.Load(game)) && XefgMfg.ByDefault(GraphicsSettings.Load(game)),"on again: the key removed");
        var raw = json(); raw[XefgMfg.Field] = null; File.WriteAllText(file,Files.Json.Serialize(raw));
        var read = GraphicsSettings.LoadFile(file);
        Need(XefgMfg.On(read) && XefgMfg.ByDefault(read) && !read.Refused.Contains(XefgMfg.Field),"null: on, not refused");
        raw[XefgMfg.Field] = "false"; File.WriteAllText(file,Files.Json.Serialize(raw));
        read = GraphicsSettings.LoadFile(file);
        Need(XefgMfg.On(read) && read.Refused.Contains(XefgMfg.Field),"a word: on, as the engine reads it, and refused");
        raw.Remove(XefgMfg.Field); File.WriteAllText(file,Files.Json.Serialize(raw));
        Need(GraphicsSettings.Effects[XefgMfg.Field] == "next_start" && Shell.When(XefgMfg.Field) == "next","at the next start: the row's clock");
        Need(Presets.Refused(new Dictionary<string,object> { {XefgMfg.Field,false} }) == null && Presets.Refused(new Dictionary<string,object> { {XefgMfg.Field,null} }) == null
            && Presets.Refused(new Dictionary<string,object> { {XefgMfg.Field,"no"} }).HasValue,"a preset shares it, a word refused");
        var spec = (SettingsContractChecks.Contract().Get("keys") as Dictionary<string,object>).Get(XefgMfg.Field) as Dictionary<string,object>;
        Need(spec != null && spec.Get("type") as string == "bool" && Equals(spec.Get("nullable"),true) && Equals(spec.Get("default"),true)
            && spec.Get("effect") as string == "next_start" && spec.Get("label") as string == XefgMfg.MenuKey,"the contract's key");
        var changed = GraphicsSettings.Defaults();
        Need(SettingsChanged.Of(changed).All(c => c.Name != XefgMfg.Field),"on by default: not counted");
        changed.SetField(XefgMfg.Field,true);
        Need(SettingsChanged.Of(changed).All(c => c.Name != XefgMfg.Field),"true: as none");
        XefgMfg.Set(changed,false); changed.SetField("alias_share","off");
        var off = SettingsChanged.Of(changed).FirstOrDefault(c => c.Name == XefgMfg.Field);
        Need(off != null && Equals(off.Value,false) && SettingsChanged.Names.Contains(XefgMfg.Field),"off: counted");
        Need(Files.Json.Serialize(SettingsChanged.Group(changed)).Contains("\"" + XefgMfg.Field + "\""),"off: in the crash reports' group");
        SettingsChanged.Reset(changed);
        Need(changed.Field(XefgMfg.Field) == null && XefgMfg.On(changed),"put back: on, the key gone");

        string forced = GameMenu.Tr("fr","menu.status.forced");
        Need(XefgMfg.Lock(null,forced) == null && XefgMfg.Lock(" ",forced) == null && XefgMfg.Lock("0",forced).Contains(XefgMfg.Env) && XefgMfg.Lock("1",forced).Contains(XefgMfg.Env),
            "the variable locks the row with the menu's sentence");
        foreach (string word in new[]{"0","off","OFF","false","no"," No "}) Need(XefgMfg.ForcedOn(word) == false,"\"" + word + "\" keeps x2");
        foreach (string word in new[]{"1","on","true","YES"," yes "}) Need(XefgMfg.ForcedOn(word) == true,"\"" + word + "\" unlocks");
        foreach (string word in new[]{null,""," ","force","2","maybe"}) Need(XefgMfg.ForcedOn(word) == null,"\"" + word + "\": the option decides");
        Need(!XefgMfg.Effective(null) && !XefgMfg.Effective(" ") && XefgMfg.Effective("1") && XefgMfg.Effective(" yes ") && !XefgMfg.Effective("0")
            && !XefgMfg.Effective("force"),"the next start: the variable alone, the option no longer counts");
        var start = new ProcessStartInfo();
        start.EnvironmentVariables.Remove(XefgMfg.Env);
        g = GraphicsSettings.Load(game); XefgMfg.Set(g,false); g.Apply(start,file); MfgUnlocker.Prepare(start,game,g);
        Need(!start.EnvironmentVariables.ContainsKey(XefgMfg.Env) && XefgMfg.Env == "KELVAROQ_XEFG_MFG","never set by a launch");

        Func<string,int,Gpu> card = (name,vendor) => new Gpu { name = name, vendor = vendor, vram = 12L << 30 };
        Gpu rtx40 = card("NVIDIA GeForce RTX 4070",0x10de), rtx30 = card("NVIDIA GeForce RTX 3070",0x10de), rtx20 = card("NVIDIA GeForce RTX 2070",0x10de),
            rtx50 = card("NVIDIA GeForce RTX 5080",0x10de), gtx = card("NVIDIA GeForce GTX 1660",0x10de), amd = card("AMD Radeon RX 7900 XTX",0x1002),
            rdna4 = card("AMD Radeon RX 9070 XT",0x1002), intel = card("Intel Arc B580",0x8086);
        Func<Gpu,string,bool,FrameGen> before = (gpu,variable,xess) => {
            var x = FrameGen.For(gpu,true,null); x.MfgNext(true,true); x.RouteNext(false,true); x.XessNext(xess); x.XefgNext(variable); return x;
        };
        var two = new[]{"2x"};
        var four = new[]{"2x","3x","4x"};
        foreach (var gpu in new[]{rtx40,rtx30,rtx20,rtx50,gtx,amd,rdna4}) {
            var f = before(gpu,null,true);
            Need(f.Intel == false && f.Xefg == "not_offered" && f.Accepts["xess"].SetEquals(two) && f.Locked("2x","xess") == null && f.Locked("3x","xess") == "xefgNoMfgModel"
                && f.Locked("4x","xess") == "xefgNoMfgModel" && f.Locked("6x","xess") == "fgNotOffered" && f.Generator("2x","xess") == "xess",gpu.name + ": XeSS x2 alone, x3 and x4 for Intel's model");
            Need(before(gpu,"force",true).Xefg == "not_offered" && before(gpu,"maybe",true).Locked("3x","xess") == "xefgNoMfgModel",gpu.name + ": a word the engine does not read, as none");
            f = before(gpu,"1",true);
            Need(f.Xefg == "on" && f.Accepts["xess"].SetEquals(four) && f.Locked("3x","xess") == null && f.Locked("4x","xess") == null && f.Generator("4x","xess") == "xess",
                gpu.name + ": the variable on, XeSS x2 to x4");
            Need(new[]{"5x","6x","8x","dynamic"}.All(c => f.Locked(c,"xess") == "fgNotOffered") && f.ExperimentalOn("3x","xess"),gpu.name + ": beyond x4 not offered, x3 experimental");
            f = before(gpu,"0",true);
            Need(f.Xefg == "off" && f.Accepts["xess"].SetEquals(two) && f.Locked("2x","xess") == null && f.Locked("3x","xess") == "fgXefgOff"
                && f.Locked("4x","xess") == "fgXefgOff" && f.Locked("6x","xess") == "fgNotOffered",gpu.name + ": the variable off, x2 alone, x3 and x4 say why");
        }
        Need(before(amd,null,true).Locked("3x",null) == before(amd,"1",true).Locked("3x",null) && before(amd,null,true).Locked("3x",null) != "xefgNoMfgModel"
            && before(amd,null,true).Generator("2x",null) == "fsr","Automatique as before");
        foreach (string variable in new[]{null,"1","0"}) {
            var f = before(intel,variable,true);
            Need(f.Intel == true && f.Xefg == null && f.Accepts["xess"].SetEquals(two) && f.Locked("3x","xess") == "fgNotOffered" && f.Locked("4x","xess") == "fgNotOffered",
                "Intel, the variable " + (variable ?? "unset") + ": the runtime's own, unchanged");
        }
        var unknown = before(null,null,true);
        Need(unknown.Intel == null && unknown.Xefg == "not_offered" && unknown.Accepts["xess"].SetEquals(two) && before(null,"1",true).Accepts["xess"].SetEquals(four),
            "a card not known yet: x2 alone, x2 to x4 with the variable");
        foreach (string variable in new[]{null,"1"}) {
            var none = before(amd,variable,false);
            Need(!none.Available["xess"] && none.Accepts["xess"].Count == 0 && none.Locked("3x","xess") == "xessNotPackaged","no runtime: nothing (the variable " + (variable ?? "unset") + ")");
        }

        string caps = Path.Combine(root,"xefg-caps","capabilities.json"); Directory.CreateDirectory(Path.GetDirectoryName(caps));
        Func<string,FrameGen> after = variable => { var x = FrameGen.FromFile(caps); x.XessNext(true); x.XefgNext(variable); return x; };
        File.WriteAllText(caps,Capabilities("rtx30","2x","off","not_offered","rtx30","2x"));
        var last = XefgReport.Read(caps);
        Need(last != null && last.State == "off" && last.ReasonId == "not_offered" && last.Most == "2x" && !last.Unlocked && XefgMfg.Status(last) == null,"the engine's block: off, not offered");
        var fa = after(null);
        Need(fa.Intel == false && fa.Xefg == "not_offered" && fa.Accepts["xess"].SetEquals(two) && fa.Locked("3x","xess") == "xefgNoMfgModel" && fa.Locked("4x","xess") == "xefgNoMfgModel",
            "not offered: x2 alone, x3 and x4 for Intel's model");
        fa = after("1");
        Need(fa.Xefg == "on" && fa.Accepts["xess"].SetEquals(four),"not offered, the variable on now: x2 to x4");
        File.WriteAllText(caps,Capabilities("rtx40","4x","unlocked","unlocked","rtx40","4x"));
        last = XefgReport.Read(caps);
        Need(last != null && last.Unlocked && last.State == "unlocked" && last.ReasonId == "unlocked" && last.Setting == true && last.Family == "rtx40" && last.Runtime == "1.3.1.78"
            && last.Most == "4x" && !last.Ring && last.Experimental,"the block read");
        fa = after("1");
        Need(fa.XefgReport != null && fa.Intel == false && fa.Xefg == "on" && fa.Accepts["xess"].SetEquals(four) && fa.XessOffer.Most == "4x" && XefgMfg.Status(fa.XefgReport) == null,
            "unlocked: x2 to x4, nothing said on the row");
        fa = after("0");
        Need(fa.Xefg == "off" && fa.Accepts["xess"].SetEquals(two) && fa.Locked("4x","xess") == "fgXefgOff","unlocked, off since: x2 alone");
        fa = after(null);
        Need(fa.Xefg == "not_offered" && fa.Accepts["xess"].SetEquals(two) && fa.Locked("4x","xess") == "xefgNoMfgModel","unlocked, the variable gone since: x2 alone");
        File.WriteAllText(caps,Capabilities("amd",null,"unlocked","unlocked","amd","4x"));
        Need(after("1").Accepts["xess"].SetEquals(four) && after(null).Accepts["xess"].SetEquals(two),"unlocked, XeSS's most not said yet: x2 to x4 with the variable alone");
        File.WriteAllText(caps,Capabilities("amd","2x","unlocked","unlocked","amd","4x"));
        fa = after("1");
        Need(fa.Xefg == "on" && fa.Accepts["xess"].SetEquals(two) && fa.Locked("3x","xess") == "fgNotOffered","unlocked, the engine's x2: x2 alone");
        foreach (string id in new[]{"runtime_version","runtime_digest","runtime_image","site_changed","page_refused","write_failed"}) {
            File.WriteAllText(caps,Capabilities("rtx30","2x","refused",id,"rtx30","2x"));
            fa = after("1");
            Need(fa.Xefg == "refused" && fa.XefgReport.State == "refused" && fa.XefgReport.ReasonId == id && fa.Accepts["xess"].SetEquals(two)
                && fa.Locked("3x","xess") == "fgXefgRefused" && fa.Locked("4x","xess") == "fgXefgRefused",id + ": x2 alone, x3 and x4 refused");
            var said = XefgMfg.Status(fa.XefgReport);
            Need(said != null && said[0] == "xefgRefused" && said[1] == XefgMfg.RefusedWhy(id) && said[1] != null && XefgMfg.RefusedKeys.Contains(said[1])
                && said[2] == "the engine's words for " + id,id + ": the row's line");
            Need(after("0").Locked("3x","xess") == "fgXefgOff" && XefgMfg.Status(after("0").XefgReport) != null,id + ": off since, the variable's reason, the line kept");
            Need(after(null).Locked("3x","xess") == "xefgNoMfgModel",id + ": the variable gone since, Intel's model");
        }
        File.WriteAllText(caps,Capabilities("amd","2x","refused","a_later_check","amd","2x"));
        last = XefgReport.Read(caps);
        Need(last.ReasonId == "a_later_check" && XefgMfg.RefusedWhy(last.ReasonId) == null
            && XefgMfg.Status(last).SequenceEqual(new[]{"xefgRefused",null,"the engine's words for a_later_check"}),"an unknown reason_id kept as written");
        Need(XefgMfg.Status(new XefgReport { State = "refused", ReasonId = "a_later_check" })[2] == "a_later_check","without the engine's words: its reason_id");
        foreach (var x in new[]{new[]{"off","off_by_player","rtx40","2x"},new[]{"off","off_by_env","amd","2x"},new[]{"not_loaded","not_asked",null,null}}) {
            File.WriteAllText(caps,Capabilities("rtx40",x[0] == "not_loaded" ? null : "2x",x[0],x[1],x[2],x[3]));
            fa = after("1");
            Need(fa.Xefg == "on" && fa.Accepts["xess"].SetEquals(four) && XefgMfg.Status(fa.XefgReport) == null && fa.XefgReport.ReasonId == x[1],x[1] + ": the variable on now, x2 to x4");
            Need(after("0").Accepts["xess"].SetEquals(two) && after(null).Accepts["xess"].SetEquals(two),x[1] + ": the variable off or unset, x2 alone");
        }
        File.WriteAllText(caps,Capabilities("rtx40","2x","off","off_by_player","rtx40","2x"));
        Need(XefgReport.Read(caps).Setting == false,"off_by_player: the option read as off");
        foreach (string family in new[]{"intel",null}) {
            File.WriteAllText(caps,Capabilities("intel","4x","native","intel_native",family,null));
            foreach (string variable in new[]{null,"1","0"}) {
                fa = after(variable);
                Need(fa.Intel == true && fa.Xefg == null && fa.Accepts["xess"].SetEquals(four) && XefgMfg.Status(fa.XefgReport) == null,"Intel's own (family " + (family ?? "none") + ")");
            }
        }
        Need(XefgMfg.IntelSaid("amd","intel") == false && XefgMfg.IntelSaid(null,"intel") == true && XefgMfg.IntelSaid("unknown","rtx40") == false
            && XefgMfg.IntelSaid(null,"not_checked") == null && XefgMfg.IntelSaid(null,null) == null,"the engine's word on the card");
        File.WriteAllText(caps,Capabilities("rtx40","2x",null,null,null,null));
        fa = after(null);
        Need(fa.XefgReport == null && XefgReport.Read(caps) == null && fa.Intel == false && fa.Xefg == "not_offered" && fa.Accepts["xess"].SetEquals(two),"no block: the family, x2 alone");
        Need(after("1").Xefg == "on" && after("1").Accepts["xess"].SetEquals(four),"no block, the variable on: x2 to x4");
        var under = Files.Json.Deserialize<Dictionary<string,object>>(Capabilities("rtx40","4x","unlocked","unlocked","rtx40","4x"));
        var fg = (Dictionary<string,object>)under["frame_generation"];
        ((Dictionary<string,object>)fg["generators"])["xess"] = fg["xess"]; fg.Remove("xess");
        Need(EngineOffer.XessGeneration(under).Most == "4x" && EngineOffer.XessGeneration(under).Available == true,"XeSS's most under generators");

        var line = Journal.Parse("2026-12-10T21:00:00Z  INFO kelvaroq_gpu::presentation::framegen::xefg_mfg: XeSS frame generation unlock (unofficial, experimental): unlocked in memory,"
            + " up to 4x runtime=\"1.3.1.78\" family=\"rtx40\"",DateTime.Now);
        Need(line != null && line.Important && line.Shown,"the unlock's line shown in the journal");

        var menuEn = GameMenu.Texts("en"); var en = new Locale("en","en");
        var mine = new[]{"xefgRefused","fgXefgOff","fgXefgRefused"}.Concat(XefgMfg.RefusedKeys).ToArray();
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            foreach (string key in new[]{XefgMfg.MenuKey,XefgMfg.MenuKey + ".help","search." + XefgMfg.MenuKey})
                Need(menu.ContainsKey(key) && menu[key].Trim().Length > 0 && menu[key].IndexOf("://",StringComparison.Ordinal) < 0,code + ": " + key);
            string label = menu[XefgMfg.MenuKey], hint = menu[XefgMfg.MenuKey + ".help"], keywords = menu["search." + XefgMfg.MenuKey];
            Need(label.StartsWith("XeSS",StringComparison.Ordinal) && label.Contains("×3") && label.Contains("×4") && label.EndsWith(")",StringComparison.Ordinal) && label.Length <= 50,
                code + ": the name, unofficial (" + label + ")");
            Need(hint.Contains("×2") && hint.Contains("NVIDIA") && hint.Contains("AMD") && hint.IndexOf(label,StringComparison.OrdinalIgnoreCase) < 0,code + ": the line, never the name again");
            Need(keywords.Contains("xess") && keywords.Contains("fg"),code + ": the keywords");
            Need(code == "en" || (label != menuEn[XefgMfg.MenuKey] && hint != menuEn[XefgMfg.MenuKey + ".help"]),code + ": F10's own words");
            var l = new Locale(code,code);
            foreach (string key in mine) {
                string text;
                Need(l.Strings.TryGetValue(key,out text) && text.Trim().Length > 0 && text.IndexOf("://",StringComparison.Ordinal) < 0 && text.IndexOf('\n') < 0,key + " in " + code);
                Need(code == "en" || text != en.Strings[key],key + " in " + code + ": its own words");
            }
            Need(l.T("xefgRefused","X1").Contains("X1") && l.T("xefgRefused","X1").Contains("×2"),code + ": the line says x2 and why");
            foreach (string why in XefgMfg.RefusedKeys) {
                string said = l.T("xefgRefused",l.T(why));
                Need(said.Contains(l.T(why)) && said.Length <= 120,code + ": " + why + " (" + said + ")");
            }
        }
        Console.WriteLine("xefgMfg: the option (on without the key, false written, true removes it, null on, a word refused), at the next start, in presets, the contract and the settings"
            + " off their defaults (left out of a session's document); KELVAROQ_XEFG_MFG alone decides, never set; XeSS x2 alone on NVIDIA and AMD for players (x3 and x4 for Intel's model),"
            + " x2 to x4 with the variable, Intel's own unchanged; the engine's block (not offered, unlocked, refused by reason, an unknown reason kept, off, not asked, Intel's, none);"
            + " the journal's line; the words in " + Locale.Codes.Length + " languages");
    }
}

internal sealed partial class Shell {
    internal static void XefgMfgRowChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("xefgMfg: " + what); };
        string variableBefore = Environment.GetEnvironmentVariable(XefgMfg.Env);
        try {
            Environment.SetEnvironmentVariable(XefgMfg.Env,null);
            foreach (string code in new[]{"fr","en","ru"}) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                string caption = shell.M(XefgMfg.MenuKey), generatorName = GameMenu.Label(Setting("frame_generator"),code,false), reflexName = GameMenu.Label(Setting("reflex"),code,false);
                Action<string,int,string,GraphicsSettings> build = (gpu,vendor,caps,g) => {
                    shell.hardware = Hardware.Sample();
                    shell.hardware.gpus[0].name = gpu; shell.hardware.gpus[0].vendor = vendor;
                    shell.hardware.gpus[0].vram = 12L << 30;
                    shell.demoCapabilities = caps == null ? null : Files.Json.Deserialize<Dictionary<string,object>>(caps);
                    shell.demoGraphics = g;
                    shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                    shell.advancedOpen.Clear(); shell.unavailableOpen.Clear();
                    shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + " " + gpu + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                };
                Func<GraphicsSettings> xess = () => { var g = GraphicsSettings.Defaults(); g.Upscaler = "dlss"; g.FrameGeneration = "2x"; g.FrameGenerator = "xess"; return g; };
                Func<bool> shown = () => shell.xefgRow != null && Logical(shell.stage).Contains(shell.xefgRow);
                Func<bool> anySwitch = () => Logical(shell.stage).OfType<CheckBox>().Any(c => NameOf(c) == caption);
                Func<CheckBox> toggle = () => shell.xefgRow == null ? null : Logical(shell.xefgRow).OfType<CheckBox>().FirstOrDefault(c => NameOf(c) == caption);
                Func<string,RadioButton> choice = label => Logical(shell.stage).OfType<RadioButton>().FirstOrDefault(r => (r.Content as string ?? "").StartsWith(label + " ",StringComparison.Ordinal));
                Func<string,string,bool> refusedWith = (label,text) => { var r = choice(label); return r != null && !r.IsEnabled && (r.ToolTip as string) == text; };
                Func<string,string,bool> refused = (label,key) => refusedWith(label,shell.T(key));
                Func<string,bool> offered = label => { var r = choice(label); return r != null && r.IsEnabled; };
                Func<string> said = () => { var r = choice("×3"); return r == null ? "no ×3" : (r.ToolTip as string ?? "none"); };
                string model = shell.T("xefgNoMfgModel"), modelRoute = model + " " + shell.T("xefgTryRoute");
                string refusedHead = shell.T("xefgRefused","\u0001").Split('\u0001')[0];
                Func<List<string>> rowTexts = () => Logical(shell.xefgRow).OfType<TextBlock>().Select(t => t.Text ?? "").ToList();

                foreach (var card in new[]{Tuple.Create("NVIDIA GeForce RTX 4070",0x10de,model),Tuple.Create("NVIDIA GeForce RTX 3070",0x10de,modelRoute),
                        Tuple.Create("AMD Radeon RX 7900 XTX",0x1002,model)}) {
                    foreach (bool option in new[]{true,false}) {
                        var g = xess(); XefgMfg.Set(g,option);
                        build(card.Item1,card.Item2,null,g);
                        need(!shown() && !anySwitch(),code + " " + card.Item1 + ": no row without the variable (the option " + (option ? "on" : "off") + ")");
                        need(refusedWith("×3",card.Item3) && refusedWith("×4",card.Item3),code + " " + card.Item1 + ": XeSS ×3 and ×4 refused for Intel's model (" + said() + ")");
                    }
                }
                build("NVIDIA GeForce RTX 3070",0x10de,XefgMfgChecks.Capabilities("rtx30","2x","off","not_offered","rtx30","2x"),xess());
                need(!shown() && refusedWith("×3",modelRoute) && refusedWith("×4",modelRoute),code + ": not offered at the last game, no row (" + said() + ")");
                build("Intel Arc B580",0x8086,null,xess());
                need(!shown() && !anySwitch() && refused("×3","fgNotOffered"),code + ": no row on Intel's card, XeSS as before (" + said() + ")");
                build("NVIDIA GeForce RTX 4070",0x10de,XefgMfgChecks.Capabilities("intel","4x","native","intel_native","intel",null),xess());
                need(!shown() && (AdapterSettings.Enabled ? refused("×3","xefgNoMfgModel") : offered("×3")),code + ": RTX with an Intel report (" + said() + ")");
                build("Intel Arc B580",0x8086,XefgMfgChecks.Capabilities("amd","2x","off","off_by_player","amd","2x"),xess());
                need(!shown() && (AdapterSettings.Enabled ? refused("×3","fgNotOffered") : refused("×3","xefgNoMfgModel")),code + ": Intel with an AMD report (" + said() + ")");
                build("NVIDIA GeForce RTX 4070",0x10de,null,xess());
                shell.settingsSearch.Text = "xess";
                need(!shell.SearchFound().Contains(caption),code + ": not found without the variable");
                shell.settingsSearch.Text = "";

                try {
                    Environment.SetEnvironmentVariable(XefgMfg.Env,"1");
                    foreach (var card in new Dictionary<string,int> { {"NVIDIA GeForce RTX 4070",0x10de}, {"NVIDIA GeForce RTX 3070",0x10de}, {"AMD Radeon RX 7900 XTX",0x1002} }) {
                        build(card.Key,card.Value,null,xess());
                        need(shown(),code + ": the row on an " + card.Key + " with the variable");
                        var holder = shell.xefgRow.Parent as Panel;
                        var fold = holder == null ? null : holder.Parent as Border;
                        need(holder != null && !(fold != null && fold.Margin.Left < 0),code + ": in the card, not in Advanced");
                        var rows = holder.Children.OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag).ToList();
                        string latencyName = card.Value == 0x1002 && LowLatency.OneRow ? shell.M("menu.antilag") : reflexName;
                        int at = rows.IndexOf(shell.xefgRow), generatorAt = rows.FindIndex(r => NameOf(r).StartsWith(generatorName,StringComparison.Ordinal)),
                            reflexAt = rows.FindIndex(r => NameOf(r).StartsWith(latencyName,StringComparison.Ordinal));
                        need(generatorAt >= 0 && at > generatorAt && reflexAt > at,code + " " + card.Key + ": generator and Reflex visibility (" + String.Join(" | ",rows.Select(NameOf)) + ")");
                        need(card.Value == 0x10de || latencyName != reflexName || Logical(rows[reflexAt]).OfType<Border>().Any(b => NameOf(b) == latencyName && !b.IsEnabled),code + " " + card.Key + ": Reflex locked off NVIDIA");
                        var texts = Logical(shell.xefgRow).OfType<TextBlock>().ToList();
                        need(texts.Any(t => t.Text == caption) && texts.Any(t => t.Text == shell.M(XefgMfg.MenuKey + ".help")),code + ": F10's name and line");
                        need(texts.Any(t => (t.ToolTip as string) == shell.T("whenNext")),code + ": the next start's clock");
                        need(!texts.Any(t => t.Text == shell.T("fgExperimental").ToUpper(shell.locale.Culture)) && !rowTexts().Any(t => t.StartsWith(refusedHead,StringComparison.Ordinal)),
                            code + ": no badge, no line before any game");
                        need(toggle() != null && toggle().IsChecked == true && !toggle().IsEnabled && rowTexts().Any(t => t.Contains(XefgMfg.Env)),code + ": locked by the variable, on");
                        need(offered("×3") && offered("×4"),code + " " + card.Key + ": XeSS ×3 and ×4 offered");
                    }
                    need(XefgMfg.On(shell.demoGraphics) && shell.demoGraphics.Field(XefgMfg.Field) == null,code + ": the option left as it was");
                    var cut = xess(); XefgMfg.Set(cut,false);
                    build("NVIDIA GeForce RTX 4070",0x10de,null,cut);
                    need(toggle() != null && toggle().IsChecked == true && offered("×3") && Equals(shell.demoGraphics.Field(XefgMfg.Field),false),code + ": the option off, the variable decides");
                    build("NVIDIA GeForce RTX 3070",0x10de,XefgMfgChecks.Capabilities("rtx30","2x","refused","page_refused","rtx30","2x"),xess());
                    string line = shell.T("xefgRefused",shell.T("xefgWhyPage"));
                    need(shown() && rowTexts().Contains(line),code + ": the line after a refusal (" + String.Join(" | ",rowTexts()) + ")");
                    need(toggle().IsChecked == true && refused("×3","fgXefgRefused") && refused("×4","fgXefgRefused"),code + ": the switch on, ×3 and ×4 refused for it");
                    build("AMD Radeon RX 7900 XTX",0x1002,XefgMfgChecks.Capabilities("amd","4x","unlocked","unlocked","amd","4x"),xess());
                    need(shown() && !rowTexts().Any(t => t.StartsWith(refusedHead,StringComparison.Ordinal)) && offered("×3") && offered("×4"),code + ": unlocked, nothing more");
                    build("Intel Arc B580",0x8086,null,xess());
                    need(!shown() && !anySwitch() && refused("×3","fgNotOffered"),code + ": no row on Intel's card with the variable");
                    build("NVIDIA GeForce RTX 4070",0x10de,null,xess());
                    foreach (string query in new[]{"xess","unofficial xess",code == "fr" ? "officiel" : code == "ru" ? "неофициально" : "unlock"}) {
                        shell.settingsSearch.Text = query;
                        var found = shell.SearchFound();
                        need(found.Contains(caption),code + ": found by \"" + query + "\" (" + String.Join(" | ",found) + ")");
                        var hit = shell.gameRows.First(r => r.Caption == caption);
                        need(!hit.Advanced && hit.Category == 1,code + ": found in Upscaling's card");
                        shell.settingsSearch.Text = "";
                    }
                    build("Intel Arc B580",0x8086,null,xess());
                    shell.settingsSearch.Text = "xess";
                    need(!shell.SearchFound().Contains(caption),code + ": not found on Intel's card");
                    shell.settingsSearch.Text = "";
                    Environment.SetEnvironmentVariable(XefgMfg.Env,"0");
                    build("NVIDIA GeForce RTX 4070",0x10de,null,xess());
                    need(toggle() != null && !toggle().IsEnabled && toggle().IsChecked == false && rowTexts().Any(t => t.Contains(XefgMfg.Env)) && refused("×3","fgXefgOff"),
                        code + ": locked off by the variable, x2 alone");
                } finally { Environment.SetEnvironmentVariable(XefgMfg.Env,null); }
            }
        } finally { Environment.SetEnvironmentVariable(XefgMfg.Env,variableBefore); }
        Console.WriteLine("xefgMfg (window): no row of the XeSS unlock for players on NVIDIA and AMD cards (before and after a game, the option on or off), XeSS ×3 and ×4 refused"
            + " for Intel's model, the adapter's vendor over another card's report; with KELVAROQ_XEFG_MFG, the row under the frame generator, never on Intel's, F10's name and line,"
            + " the next start's clock, locked with the variable's word; a refusal's line, nothing once unlocked; found by the search only with it");
    }
}
}
