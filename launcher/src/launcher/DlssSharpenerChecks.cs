// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void DlssSharpenerChecks(string root,string home) {
        const string S = "dlssSharpener", key = "dlss_sharpener";
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(S + ": " + what); };
        Func<IEnumerable<string>,string> list = words => words.Any() ? String.Join(",",words) : "none";
        string dir = Path.Combine(root,"dlss-sharpener"); Directory.CreateDirectory(dir);
        string path = GraphicsSettings.PathIn(dir);
        Func<Dictionary<string,object>,GraphicsSettings> fileWith = fields => {
            var all = new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version} };
            foreach (var pair in fields) all[pair.Key] = pair.Value;
            File.WriteAllText(path,Files.Json.Serialize(all));
            return GraphicsSettings.LoadFile(path);
        };
        Func<Dictionary<string,object>> disk = () => Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
        Func<object,string> json = v => v == null ? "null" : Files.Json.Serialize(v);
        var filters = GraphicsSettings.DlssSharpeners;

        var contract = SettingsContractChecks.Contract();
        var spec = ((Dictionary<string,object>)contract["keys"]).Get(key) as Dictionary<string,object>;
        need(spec != null,key + " in the contract");
        var values = ((ArrayList)spec["values"]).Cast<object>().Select(v => v as string).ToArray();
        need(spec.Get("type") as string == "word" && values.SequenceEqual(filters) && filters.SequenceEqual(new[]{"nis","cas"})
            && spec.Get("default") as string == "nis" && !spec.ContainsKey("nullable"),"a word of nis and cas, nis by default, never null");
        need(spec.Get("effect") as string == "live" && GraphicsSettings.Effects[key] == "live" && When(key) == "live","live");
        need(spec.Get("label") as string == "menu.dlss_sharpener" && spec.Get("card") as string == "NVIDIA RTX","its label menu.dlss_sharpener, NVIDIA RTX");
        var texts = new[]{"menu.dlss_sharpener","menu.dlss_sharpener.nis","menu.dlss_sharpener.cas","menu.dlss_sharpener.help","menu.dlss_sharpener.off",
            "search.menu.dlss_sharpener"};
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            var lacks = texts.Where(k => !menu.ContainsKey(k) || String.IsNullOrWhiteSpace(menu[k])).ToList();
            need(lacks.Count == 0,code + ": F10's texts (" + list(lacks) + ")");
            need(menu["menu.dlss_sharpener.nis"] == "NIS" && menu["menu.dlss_sharpener.cas"] == "FidelityFX CAS",code + ": NIS and FidelityFX CAS by their names");
        }

        var cases = ((ArrayList)contract["cases"]).Cast<Dictionary<string,object>>()
            .Where(c => ((Dictionary<string,object>)c["read"]).ContainsKey(key)).ToList();
        need(cases.Select(c => c.Get("name") as string).SequenceEqual(new[]{"dlss sharpener missing","dlss sharpener chosen",
            "dlss sharpener out of its list","dlss sharpener as a number"}),"the contract's four cases");
        foreach (var one in cases) {
            File.WriteAllText(path,Files.Json.Serialize(one["file"]));
            var g = GraphicsSettings.LoadFile(path);
            string want = (string)((Dictionary<string,object>)one["read"])[key];
            var refused = ((ArrayList)one["refused"]).Cast<object>().Select(x => (string)x).ToList();
            need(g.DlssSharpener == want && g.Refused.SequenceEqual(refused),"the contract's case '" + one["name"] + "': reads " + g.DlssSharpener + ", refused "
                + list(g.Refused) + "; the contract says " + want + ", refused " + list(refused));
        }
        foreach (string filter in filters) {
            var g = fileWith(new Dictionary<string,object> { {key,filter} });
            need(g.DlssSharpener == filter && g.Refused.Count == 0,filter + " taken");
        }
        foreach (var loose in new Dictionary<string,string> { {" CAS ","cas"}, {"NIS","nis"}, {"\tcas","cas"} }) {
            var g = fileWith(new Dictionary<string,object> { {key,loose.Key} });
            need(g.DlssSharpener == loose.Value && g.Refused.Count == 0,json(loose.Key) + " taken as " + loose.Value);
        }
        foreach (object v in new object[]{"rcas","fsr","nvidia","none","off","","0","1",1,0,true,null}) {
            var g = fileWith(new Dictionary<string,object> { {key,v} });
            need(g.DlssSharpener == "nis" && g.Refused.SequenceEqual(new[]{key}),json(v) + ": refused and read as nis (" + g.DlssSharpener + ", refused " + list(g.Refused) + ")");
        }

        fileWith(new Dictionary<string,object> { {"future_key",7}, {"upscaler","dlss"} });
        var mine = GraphicsSettings.LoadFile(path);
        mine.DlssSharpener = "cas";
        var f10 = disk(); f10["upscaler"] = "auto"; f10["updated_by"] = "overlay"; Files.WriteAtomic(path,Files.Json.Serialize(f10));
        mine.Save(dir,"launcher");
        need(disk().Get(key) as string == "cas","cas written as the word \"cas\" (" + json(disk().Get(key)) + ")");
        need(disk().Get("upscaler") as string == "auto" && disk().ContainsKey("future_key"),"F10's change and an unknown key kept");
        var back = GraphicsSettings.LoadFile(path);
        need(back.DlssSharpener == "cas" && back.Refused.Count == 0,"read back as written");
        back.DlssSharpener = "nis"; back.Save(dir,"launcher");
        need(disk().Get(key) as string == "nis","nis written as the word \"nis\" (" + json(disk().Get(key)) + ")");
        foreach (string word in new[]{"rcas","CAS",null}) {
            bool thrown = false;
            try { back.DlssSharpener = word; } catch (ArgumentException) { thrown = true; }
            need(thrown && back.DlssSharpener == "nis",json(word) + " never set");
        }
        fileWith(new Dictionary<string,object> { {"frame_rate_cap",60} });
        var other = GraphicsSettings.LoadFile(path); other.Cap = 40; other.Save(dir,"launcher");
        need(!disk().ContainsKey(key),"a save of other keys writes none");
        fileWith(new Dictionary<string,object> { {key,"cas"} });
        other = GraphicsSettings.LoadFile(path); other.Cap = 40; other.Save(dir,"launcher");
        need(disk().Get(key) as string == "cas","F10's filter left as the file says it");
        foreach (string filter in filters)
            need(Presets.Refused(new Dictionary<string,object> { {key,filter} }) == null,"a preset takes " + filter);
        foreach (object v in new object[]{"rcas",1,null,true})
            need(Presets.Refused(new Dictionary<string,object> { {key,v} }) != null,"a preset refuses " + json(v));

        UiContext();
        Motion.Still = true;
        string savedVariable = Environment.GetEnvironmentVariable(SharpenModeVariable);
        try {
            Environment.SetEnvironmentVariable(SharpenModeVariable,null);
            var words = new Dictionary<string,string[]> {
                {"en",new[]{"Sharpening with DLSS","CAS: gentler on edges that are already sharp, fewer halos.","Sharpening is off."}},
                {"fr",new[]{"Nettet\u00E9 avec DLSS","CAS\u00A0: plus doux sur les contours d\u00E9j\u00E0 nets, moins de halos.","La nettet\u00E9 est d\u00E9sactiv\u00E9e."}} };
            foreach (string code in new[]{"en","fr"}) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(Path.Combine(root,"dlss-sharpener-" + code),p,true);
                need(shell.locale.Code == code,code + ": the window in its language");
                string name = shell.M("menu.dlss_sharpener"), help = shell.M("menu.dlss_sharpener.help"), off = shell.M("menu.dlss_sharpener.off");
                need(name == words[code][0] && help == words[code][1] && off == words[code][2],code + ": F10's words (" + name + " | " + help + " | " + off + ")");
                string sharpen = GameMenu.Label(Setting("upscaler_sharpening"),code,false), model = shell.M("panel.dlss_preset");
                Action<GraphicsSettings,int,bool> build = (g,page,nvidia) => {
                    shell.hardware = Hardware.Sample(); shell.demoCapabilities = null;
                    if (!nvidia) { shell.hardware.gpus[0].name = "AMD Radeon RX 7900 XTX"; shell.hardware.gpus[0].vendor = 0x1002; }
                    shell.demoGraphics = g;
                    shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = page;
                    shell.advancedOpen.Add(page); shell.unavailableOpen.Add(page);
                    shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + " " + page + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                };
                Func<string,double,GraphicsSettings> settings = (upscaler,strength) => {
                    var g = GraphicsSettings.Defaults(); g.Upscaler = upscaler; g.Sharpen = strength; return g;
                };
                Func<List<OptRow>> rows = () => Logical(shell.stage).OfType<OptRow>().ToList();
                Func<OptRow> row = () => RowNamed(shell,name);
                Func<string,bool> shown = caption => rows().Any(r => NameOf(r) == caption);
                for (int page = 0; page < GameMenu.Tabs.Length; page++) {
                    if (page == 1) continue;
                    build(settings("dlss",0.5),page,true);
                    need(!shown(name),code + ": the row on page " + page + " too");
                }
                build(settings("dlss",0.5),1,true);
                var all = rows();
                int slider = all.FindIndex(r => NameOf(r) == sharpen), at = all.FindIndex(r => NameOf(r) == name);
                need(all.Count(r => NameOf(r) == name) == 1 && slider >= 0 && at == slider + 1 && all[at].Parent == all[slider].Parent,
                    code + ": once on the Upscaling page, right under the sharpening on its card (" + at + " after " + slider + ")");
                need(RowSays(row(),help) && !RowSays(row(),off) && !shell.RowClock(row()) && !shell.RowTagged(row()),code + ": F10's line, live (no clock, no tag)");
                need(ChoicesOf(row()).Select(ChoiceWords).SequenceEqual(new[]{"NIS","FidelityFX CAS"}),
                    code + ": NIS and FidelityFX CAS (" + String.Join(" | ",ChoicesOf(row()).Select(ChoiceWords)) + ")");
                need(RowOpen(row(),name) && ChoicesOf(row())[0].IsChecked == true && shell.demoGraphics.Field(key) == null,code + ": NIS picked and free, nothing written");
                ChoicesOf(row())[1].IsChecked = true;
                need(shell.demoGraphics.Field(key) as string == "cas" && ChoicesOf(row())[1].IsChecked == true,code + ": FidelityFX CAS written \"cas\", picked once drawn again");
                ChoicesOf(row())[0].IsChecked = true;
                need(shell.demoGraphics.Field(key) as string == "nis" && ChoicesOf(row())[0].IsChecked == true,code + ": NIS written \"nis\", picked once drawn again");
                build(GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"upscaler\":\"dlss\",\"sharpen\":0.4,\"dlss_sharpener\":\"cas\"}"),1,true);
                need(ChoicesOf(row())[1].IsChecked == true && RowOpen(row(),name),code + ": the file's cas picked");
                foreach (string upscaler in new[]{"dlss","auto","fsr","xess","off"}) {
                    foreach (bool nvidia in new[]{true,false}) {
                        build(settings(upscaler,0.5),1,nvidia);
                        bool dlss = upscaler == "dlss" || upscaler == "auto";
                        need(shown(name) == shown(model) && (shown(name) || !(upscaler == "dlss" && nvidia)) && (!shown(name) || dlss),
                            code + " " + upscaler + (nvidia ? " RTX" : " AMD") + ": the row " + (shown(name) ? "shown" : "hidden") + ", the DLSS model " + (shown(model) ? "shown" : "hidden"));
                    }
                }
                build(settings("dlss",0),1,true);
                need(!RowOpen(row(),name) && RowSays(row(),off) && ChoicesOf(row())[0].IsChecked == true,code + ": greyed at off, with its reason");
                build(settings("dlss",0.1),1,true);
                need(RowOpen(row(),name) && !RowSays(row(),off),code + ": free from 1");
                string keyword = code == "fr" ? "accentuation" : "fidelityfx";
                need(shell.M("search.menu.dlss_sharpener").Split(',').Select(w => w.Trim()).Contains(keyword)
                    && !SearchMatches(keyword,new[]{name,help,GameMenu.Tr("en","menu.dlss_sharpener"),GameMenu.Tr("en","menu.dlss_sharpener.help")}),code + ": " + keyword + " among F10's keywords only");
                build(settings("dlss",0.5),1,true);
                shell.settingsSearch.Text = keyword;
                var found = shell.SearchFound();
                shell.settingsSearch.Text = "";
                need(found.Contains(name),code + ": found by " + keyword + " (" + String.Join(" | ",found) + ")");

                string forcedWords = GameMenu.Format(shell.M("menu.status.forced"),SharpenModeVariable);
                foreach (var forced in new Dictionary<string,int> { {"cas",1}, {" NIS ",0}, {"0",0}, {"CAS",1} }) {
                    Environment.SetEnvironmentVariable(SharpenModeVariable,forced.Key);
                    var file = GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"upscaler\":\"dlss\",\"sharpen\":0.5,\"dlss_sharpener\":\"" + (forced.Value == 1 ? "nis" : "cas") + "\"}");
                    build(file,1,true);
                    need(ChoicesOf(row())[forced.Value].IsChecked == true && !RowOpen(row(),name) && RowSays(row(),forcedWords) && !RowSays(row(),off),
                        code + ": " + SharpenModeVariable + "=" + json(forced.Key) + " locks the row at its filter, named");
                    need(file.Field(key) as string == (forced.Value == 1 ? "nis" : "cas"),code + ": " + SharpenModeVariable + "=" + json(forced.Key) + ": the file untouched");
                }
                Environment.SetEnvironmentVariable(SharpenModeVariable,"cas");
                build(settings("dlss",0),1,true);
                need(ChoicesOf(row())[1].IsChecked == true && !RowOpen(row(),name) && RowSays(row(),forcedWords) && RowSays(row(),off),code + ": the variable and the sharpening off, both said");
                foreach (string ignored in new[]{"rcas","1",""}) {
                    Environment.SetEnvironmentVariable(SharpenModeVariable,ignored);
                    build(GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"upscaler\":\"dlss\",\"sharpen\":0.5,\"dlss_sharpener\":\"cas\"}"),1,true);
                    need(RowOpen(row(),name) && ChoicesOf(row())[1].IsChecked == true && !RowSays(row(),forcedWords),code + ": " + SharpenModeVariable + "=" + json(ignored) + " leaves the file's choice, free");
                }
                Environment.SetEnvironmentVariable(SharpenModeVariable,null);
            }
        } finally { Environment.SetEnvironmentVariable(SharpenModeVariable,savedVariable); }
        Console.WriteLine("dlssSharpener: dlss_sharpener as the contract has it (nis, cas; nis by default; live; NVIDIA RTX; F10's texts in " + Locale.Codes.Length + " languages),"
            + " its four cases and every other value read as the engine reads them, written as its word, presets;"
            + " the row right under the sharpening where the DLSS model shows, live, NIS and FidelityFX CAS written, greyed at off, found by F10's keywords;"
            + " locked by " + SharpenModeVariable + "; English and French");
    }
}
}
