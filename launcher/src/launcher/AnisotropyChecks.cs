// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void AnisotropyChecks(string root,string home) {
        const string S = "aniso", key = "anisotropic_filtering";
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(S + ": " + what); };
        Func<IEnumerable<string>,string> list = words => words.Any() ? String.Join(",",words) : "none";
        string dir = Path.Combine(root,"aniso"); Directory.CreateDirectory(dir);
        string path = GraphicsSettings.PathIn(dir);
        Func<Dictionary<string,object>,GraphicsSettings> fileWith = fields => {
            var all = new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version} };
            foreach (var pair in fields) all[pair.Key] = pair.Value;
            File.WriteAllText(path,Files.Json.Serialize(all));
            return GraphicsSettings.LoadFile(path);
        };
        Func<Dictionary<string,object>> disk = () => Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
        Func<object,string> json = v => v == null ? "null" : Files.Json.Serialize(v);
        var levels = GraphicsSettings.Anisotropies;

        var contract = SettingsContractChecks.Contract();
        var spec = ((Dictionary<string,object>)contract["keys"]).Get(key) as Dictionary<string,object>;
        need(spec != null,key + " in the contract");
        var values = ((ArrayList)spec["values"]).Cast<object>().Select(v => v as string).ToArray();
        need(spec.Get("type") as string == "word" && values.SequenceEqual(levels) && levels.SequenceEqual(new[]{"auto","2","4","8","16"})
            && spec.Get("default") as string == "auto" && !spec.ContainsKey("nullable"),"a word of auto, 2, 4, 8, 16, auto by default, never null");
        need(spec.Get("effect") as string == "live" && GraphicsSettings.Effects[key] == "live" && When(key) == "live","live");
        need(spec.Get("label") as string == "menu.anisotropy","its label menu.anisotropy");
        var texts = new[]{"menu.anisotropy","menu.anisotropy.help","menu.anisotropy.auto","search.menu.anisotropy"};
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            var lacks = texts.Where(k => !menu.ContainsKey(k) || String.IsNullOrWhiteSpace(menu[k])).ToList();
            need(lacks.Count == 0,code + ": F10's texts (" + list(lacks) + ")");
        }

        var cases = ((ArrayList)contract["cases"]).Cast<Dictionary<string,object>>()
            .Where(c => ((Dictionary<string,object>)c["read"]).ContainsKey(key)).ToList();
        need(cases.Select(c => c.Get("name") as string).SequenceEqual(new[]{"anisotropic filtering missing","anisotropic filtering chosen",
            "anisotropic filtering out of its list","anisotropic filtering as a number"}),"the contract's four cases");
        foreach (var one in cases) {
            File.WriteAllText(path,Files.Json.Serialize(one["file"]));
            var g = GraphicsSettings.LoadFile(path);
            string want = (string)((Dictionary<string,object>)one["read"])[key];
            var refused = ((ArrayList)one["refused"]).Cast<object>().Select(x => (string)x).ToList();
            need(g.Anisotropy == want && g.Refused.SequenceEqual(refused),"the contract's case '" + one["name"] + "': reads " + g.Anisotropy + ", refused "
                + list(g.Refused) + "; the contract says " + want + ", refused " + list(refused));
        }
        foreach (string level in levels) {
            var g = fileWith(new Dictionary<string,object> { {key,level} });
            need(g.Anisotropy == level && g.Refused.Count == 0,level + " taken");
        }
        foreach (var loose in new Dictionary<string,string> { {" 8 ","8"}, {"AUTO","auto"}, {"\t2","2"} }) {
            var g = fileWith(new Dictionary<string,object> { {key,loose.Key} });
            need(g.Anisotropy == loose.Value && g.Refused.Count == 0,json(loose.Key) + " taken as " + loose.Value);
        }
        foreach (object v in new object[]{"32","1","0","8x","x16","16.0","",8,16,0,true,null}) {
            var g = fileWith(new Dictionary<string,object> { {key,v} });
            need(g.Anisotropy == "auto" && g.Refused.SequenceEqual(new[]{key}),json(v) + ": refused and read as auto (" + g.Anisotropy + ", refused " + list(g.Refused) + ")");
        }

        fileWith(new Dictionary<string,object> { {"future_key",7}, {"upscaler","fsr"} });
        var mine = GraphicsSettings.LoadFile(path);
        mine.Anisotropy = "16";
        var f10 = disk(); f10["upscaler"] = "xess"; f10["updated_by"] = "overlay"; Files.WriteAtomic(path,Files.Json.Serialize(f10));
        mine.Save(dir,"launcher");
        need(disk().Get(key) as string == "16","16 written as the word \"16\" (" + json(disk().Get(key)) + ")");
        need(disk().Get("upscaler") as string == "xess" && disk().ContainsKey("future_key"),"F10's change and an unknown key kept");
        var back = GraphicsSettings.LoadFile(path);
        need(back.Anisotropy == "16" && back.Refused.Count == 0,"read back as written");
        foreach (string level in levels.Skip(1)) {
            back.Anisotropy = level; back.Save(dir,"launcher");
            need(disk().Get(key) as string == level,level + " written as its word (" + json(disk().Get(key)) + ")");
        }
        back.Anisotropy = "auto"; back.Save(dir,"launcher");
        need(!disk().ContainsKey(key) && disk().Get("upscaler") as string == "xess","auto: no key (" + json(disk().Get(key)) + ")");
        fileWith(new Dictionary<string,object> { {"frame_rate_cap",60} });
        var other = GraphicsSettings.LoadFile(path); other.Cap = 40; other.Save(dir,"launcher");
        need(!disk().ContainsKey(key),"a save of other keys writes none");
        fileWith(new Dictionary<string,object> { {key,"4"} });
        other = GraphicsSettings.LoadFile(path); other.Cap = 40; other.Save(dir,"launcher");
        need(disk().Get(key) as string == "4","F10's level left as the file says it");
        foreach (string level in levels)
            need(Presets.Refused(new Dictionary<string,object> { {key,level} }) == null,"a preset takes " + level);
        foreach (object v in new object[]{"32",8,null,true})
            need(Presets.Refused(new Dictionary<string,object> { {key,v} }) != null,"a preset refuses " + json(v));

        UiContext();
        Motion.Still = true;
        string savedVariable = Environment.GetEnvironmentVariable(AnisotropyVariable);
        try {
            Environment.SetEnvironmentVariable(AnisotropyVariable,null);
            var words = new Dictionary<string,string[]> {
                {"en",new[]{"Anisotropic filtering","Sharper surfaces at an angle; a little more work for the card.","Auto"}},
                {"fr",new[]{"Filtrage anisotrope","Surfaces plus nettes de biais\u00A0; un peu plus de travail pour la carte.","Auto"}} };
            foreach (string code in new[]{"en","fr"}) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(Path.Combine(root,"aniso-" + code),p,true);
                need(shell.locale.Code == code,code + ": the window in its language");
                string name = shell.M("menu.anisotropy"), help = shell.M("menu.anisotropy.help");
                need(name == words[code][0] && help == words[code][1] && shell.M("menu.anisotropy.auto") == words[code][2],code + ": F10's words (" + name + " | " + help + ")");
                Action<GraphicsSettings,int> build = (g,page) => {
                    shell.hardware = Hardware.Sample();
                    shell.demoGraphics = g;
                    shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = page;
                    shell.advancedOpen.Add(page); shell.unavailableOpen.Add(page);
                    shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + " " + page + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                };
                Func<List<OptRow>> rows = () => Logical(shell.stage).OfType<OptRow>().ToList();
                Func<OptRow> row = () => RowNamed(shell,name);
                for (int page = 1; page < GameMenu.Tabs.Length; page++) {
                    build(GraphicsSettings.Defaults(),page);
                    need(rows().All(r => NameOf(r) != name),code + ": the row on page " + page + " too");
                }
                build(GraphicsSettings.Defaults(),0);
                var all = rows();
                int budget = all.FindIndex(r => NameOf(r) == shell.M("panel.texture_budget")), at = all.FindIndex(r => NameOf(r) == name);
                need(all.Count(r => NameOf(r) == name) == 1 && budget >= 0 && at == budget + 1 && all[at].Parent == all[budget].Parent,
                    code + ": once on the Picture page, right under the texture budget on its card (" + at + " after " + budget + ")");
                need(RowSays(row(),help) && !shell.RowClock(row()) && !shell.RowTagged(row()),code + ": F10's line, live (no clock, no tag)");
                need(ChoicesOf(row()).Select(ChoiceWords).SequenceEqual(new[]{words[code][2],"2\u00D7","4\u00D7","8\u00D7","16\u00D7"}),
                    code + ": Auto, 2x, 4x, 8x, 16x (" + String.Join(" | ",ChoicesOf(row()).Select(ChoiceWords)) + ")");
                need(RowOpen(row(),name) && ChoicesOf(row())[0].IsChecked == true && shell.demoGraphics.Field(key) == null,code + ": Auto picked and free, nothing written");
                for (int i = levels.Length - 1; i >= 0; i--) {
                    ChoicesOf(row())[i].IsChecked = true;
                    object written = shell.demoGraphics.Field(key);
                    need(i == 0 ? written == null : written as string == levels[i],code + ": " + levels[i] + " written as " + json(written));
                    need(ChoicesOf(row())[i].IsChecked == true,code + ": " + levels[i] + " picked once drawn again");
                }
                build(GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"anisotropic_filtering\":\"8\"}"),0);
                need(ChoicesOf(row())[3].IsChecked == true,code + ": the file's 8 picked");
                string keyword = code == "fr" ? "nettet\u00E9" : "sharpness";
                need(shell.M("search.menu.anisotropy").Split(',').Select(w => w.Trim()).Contains(keyword)
                    && !SearchMatches(keyword,new[]{name,help,GameMenu.Tr("en","menu.anisotropy"),GameMenu.Tr("en","menu.anisotropy.help")}),code + ": " + keyword + " among F10's keywords only");
                shell.settingsSearch.Text = keyword;
                var found = shell.SearchFound();
                shell.settingsSearch.Text = "";
                need(found.Contains(name),code + ": found by " + keyword + " (" + String.Join(" | ",found) + ")");

                foreach (var forced in new Dictionary<string,int> { {"16",4}, {" 2 ",1}, {"0",0}, {"AUTO",0} }) {
                    Environment.SetEnvironmentVariable(AnisotropyVariable,forced.Key);
                    var file = GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"anisotropic_filtering\":\"8\"}");
                    build(file,0);
                    need(ChoicesOf(row())[forced.Value].IsChecked == true && !RowOpen(row(),name)
                        && RowSays(row(),GameMenu.Format(shell.M("menu.status.forced"),AnisotropyVariable)),code + ": " + AnisotropyVariable + "=" + json(forced.Key) + " locks the row at its level, named");
                    need(file.Field(key) as string == "8",code + ": " + AnisotropyVariable + "=" + json(forced.Key) + ": the file untouched");
                }
                foreach (string ignored in new[]{"32","x8",""}) {
                    Environment.SetEnvironmentVariable(AnisotropyVariable,ignored);
                    build(GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"anisotropic_filtering\":\"8\"}"),0);
                    need(RowOpen(row(),name) && ChoicesOf(row())[3].IsChecked == true,code + ": " + AnisotropyVariable + "=" + json(ignored) + " leaves the file's choice, free");
                }
                Environment.SetEnvironmentVariable(AnisotropyVariable,null);
            }
        } finally { Environment.SetEnvironmentVariable(AnisotropyVariable,savedVariable); }
        Console.WriteLine("aniso: anisotropic_filtering as the contract has it (auto, 2, 4, 8, 16; auto by default; live; F10's texts in " + Locale.Codes.Length + " languages),"
            + " its four cases and every other value read as the engine reads them, written as its word with auto as no key, presets;"
            + " the row once on the Picture page under the texture budget, live, Auto to 16x written, found by F10's keywords; locked by " + AnisotropyVariable + "; English and French");
    }
}
}
