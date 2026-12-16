// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Warp42KeysChecks(string root,string home) {
        const string S = "warp42Keys";
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(S + ": " + what); };
        Func<IEnumerable,string> words = values => String.Join(",",values.Cast<object>().Select(v => Convert.ToString(v,CultureInfo.InvariantCulture)));
        string dir = Path.Combine(root,"warp42-keys"); Directory.CreateDirectory(dir);
        string path = GraphicsSettings.PathIn(dir);
        Func<Dictionary<string,object>,GraphicsSettings> fileWith = fields => {
            var all = new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version} };
            foreach (var pair in fields) all[pair.Key] = pair.Value;
            File.WriteAllText(path,Files.Json.Serialize(all));
            return GraphicsSettings.LoadFile(path);
        };
        Func<Dictionary<string,object>> disk = () => Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
        var warp = new[]{"frame_warp","frame_warp_reach","frame_warp_edges"};

        var contract = SettingsContractChecks.Contract();
        var keys = (Dictionary<string,object>)contract["keys"];
        need(FrameWarpKeys.SequenceEqual(warp),"the three keys in F10's order");
        foreach (string key in warp) {
            var spec = keys.Get(key) as Dictionary<string,object>;
            need(spec != null,key + " in the contract");
            need(spec.Get("effect") as string == "live" && GraphicsSettings.Effects[key] == "live" && When(key) == "live",key + ": live");
            need(spec.Get("label") as string == FrameWarpLabels[key],key + ": its label " + FrameWarpLabels[key]);
        }
        var on = (Dictionary<string,object>)keys["frame_warp"];
        need(on.Get("type") as string == "bool" && Equals(on.Get("default"),false) && !on.ContainsKey("values") && on.Get("card") as string == "NVIDIA RTX",
            "frame_warp: a switch, off by default, for NVIDIA RTX cards");
        var reach = (Dictionary<string,object>)keys["frame_warp_reach"];
        need(reach.Get("type") as string == "integer" && words((ArrayList)reach["values"]) == words(GraphicsSettings.FrameWarpReaches)
            && words(GraphicsSettings.FrameWarpReaches) == "10,15,19,25,30,40" && Convert.ToInt32(reach["default"]) == GraphicsSettings.FrameWarpReachDefault
            && GraphicsSettings.FrameWarpReachDefault == 19 && reach.Get("unit") as string == "0.1 degree",
            "frame_warp_reach: " + words((ArrayList)reach["values"]) + " in tenths of a degree, 19 by default");
        var edges = (Dictionary<string,object>)keys["frame_warp_edges"];
        need(edges.Get("type") as string == "word" && words((ArrayList)edges["values"]) == words(GraphicsSettings.FrameWarpEdgeFills)
            && words(GraphicsSettings.FrameWarpEdgeFills) == "mirror,stretch" && edges.Get("default") as string == GraphicsSettings.FrameWarpEdgeFills[0],
            "frame_warp_edges: mirror, stretch, mirror by default");
        var cases = ((ArrayList)contract["cases"]).Cast<Dictionary<string,object>>().Select(c => c.Get("name") as string).ToList();
        need(new[]{"frame warp missing","frame warp chosen","frame warp out of its lists"}.All(cases.Contains),"the contract's three cases");
        var menuKeys = new List<string> { "menu.frame_warp", "menu.frame_warp.help", "menu.frame_warp_reach", "menu.frame_warp_reach.help", "menu.frame_warp_edges",
            "menu.frame_warp_edges.help", "search.menu.frame_warp", "search.menu.frame_warp_reach", "search.menu.frame_warp_edges" };
        menuKeys.AddRange(GraphicsSettings.FrameWarpEdgeFills.Select(w => "menu.frame_warp_edges." + w));
        foreach (string code in Locale.Codes) {
            var menu = GameMenu.Texts(code);
            var lacks = menuKeys.Where(k => !menu.ContainsKey(k) || String.IsNullOrWhiteSpace(menu[k])).ToList();
            need(lacks.Count == 0,code + ": F10's texts (" + String.Join(",",lacks) + ")");
        }

        var none = fileWith(new Dictionary<string,object>());
        need(!none.FrameWarp && none.FrameWarpReach == 19 && none.FrameWarpEdges == "mirror" && none.Refused.Count == 0,"no key: off, 19, mirror, nothing refused");
        foreach (int tenths in GraphicsSettings.FrameWarpReaches) {
            var g = fileWith(new Dictionary<string,object> { {"frame_warp_reach",tenths} });
            need(g.Refused.Count == 0 && g.FrameWarpReach == tenths,"frame_warp_reach = " + tenths + " taken");
        }
        foreach (string word in GraphicsSettings.FrameWarpEdgeFills) {
            var g = fileWith(new Dictionary<string,object> { {"frame_warp_edges",word} });
            need(g.Refused.Count == 0 && g.FrameWarpEdges == word,"frame_warp_edges = " + word + " taken");
        }
        var loose = fileWith(new Dictionary<string,object> { {"frame_warp",true}, {"frame_warp_edges"," Stretch "} });
        need(loose.Refused.Count == 0 && loose.FrameWarp && loose.FrameWarpEdges == "stretch","true, another case and spaces around a word: taken");
        foreach (var bad in new Dictionary<string,object[]> {
                {"frame_warp",new object[]{"yes","true",0,1,null}}, {"frame_warp_reach",new object[]{0,5,12,20,45,50,-1,1.9,"19",true,null}},
                {"frame_warp_edges",new object[]{"clamp","",1,true,null}} })
            foreach (object v in bad.Value) {
                var g = fileWith(new Dictionary<string,object> { {bad.Key,v} });
                object read = bad.Key == "frame_warp" ? (object)g.FrameWarp : bad.Key == "frame_warp_reach" ? (object)g.FrameWarpReach : g.FrameWarpEdges;
                object kept = bad.Key == "frame_warp" ? (object)false : bad.Key == "frame_warp_reach" ? (object)19 : "mirror";
                need(g.Refused.SequenceEqual(new[]{bad.Key}) && Equals(read,kept),
                    bad.Key + " = " + (v == null ? "null" : Files.Json.Serialize(v)) + ": refused, read at the default (" + String.Join(",",g.Refused) + ")");
            }

        fileWith(new Dictionary<string,object> { {"future_key",7}, {"upscaler","fsr"} });
        var mine = GraphicsSettings.LoadFile(path);
        mine.FrameWarp = true; mine.FrameWarpReach = 30; mine.FrameWarpEdges = "stretch";
        var f10 = disk(); f10["upscaler"] = "xess"; f10["updated_by"] = "overlay"; Files.WriteAtomic(path,Files.Json.Serialize(f10));
        mine.Save(dir,"launcher");
        var saved = disk();
        need(Equals(saved.Get("frame_warp"),true) && saved.Get("frame_warp_reach") is int && (int)saved["frame_warp_reach"] == 30 && saved.Get("frame_warp_edges") as string == "stretch",
            "true, a whole number and a word written (" + Files.Json.Serialize(saved.Get("frame_warp")) + "," + Files.Json.Serialize(saved.Get("frame_warp_reach")) + "," + Files.Json.Serialize(saved.Get("frame_warp_edges")) + ")");
        need(saved.Get("upscaler") as string == "xess" && saved.ContainsKey("future_key"),"F10's change and an unknown key kept");
        var back = GraphicsSettings.LoadFile(path);
        need(back.FrameWarp && back.FrameWarpReach == 30 && back.FrameWarpEdges == "stretch" && back.Refused.Count == 0,"read back as written");
        back.FrameWarp = false; back.FrameWarpReach = 19; back.FrameWarpEdges = "mirror"; back.Save(dir,"launcher");
        need(warp.All(k => !disk().ContainsKey(k)) && disk().Get("upscaler") as string == "xess","the defaults: no key (" + String.Join(",",warp.Where(disk().ContainsKey)) + ")");
        fileWith(new Dictionary<string,object> { {"frame_rate_cap",60} });
        var other = GraphicsSettings.LoadFile(path); other.Cap = 40; other.Save(dir,"launcher");
        need(warp.All(k => !disk().ContainsKey(k)),"a save of other keys writes none of the three");
        fileWith(new Dictionary<string,object> { {"frame_warp",true}, {"frame_warp_reach",25} });
        other = GraphicsSettings.LoadFile(path); other.Cap = 40; other.Save(dir,"launcher");
        need(Equals(disk().Get("frame_warp"),true) && (int)disk()["frame_warp_reach"] == 25 && !disk().ContainsKey("frame_warp_edges"),"F10's values left as the file says them");
        foreach (var taken in new Dictionary<string,object[]> {
                {"frame_warp",new object[]{true,false}}, {"frame_warp_reach",GraphicsSettings.FrameWarpReaches.Cast<object>().ToArray()},
                {"frame_warp_edges",GraphicsSettings.FrameWarpEdgeFills} }) {
            foreach (object v in taken.Value) need(Presets.Refused(new Dictionary<string,object> { {taken.Key,v} }) == null,"a preset takes " + taken.Key + " = " + Convert.ToString(v,CultureInfo.InvariantCulture));
        }
        need(Presets.Refused(new Dictionary<string,object> { {"frame_warp","yes"} }) != null && Presets.Refused(new Dictionary<string,object> { {"frame_warp_reach",20} }) != null
            && Presets.Refused(new Dictionary<string,object> { {"frame_warp_edges","clamp"} }) != null,"a preset refuses a value out of the lists");

        UiContext();
        Motion.Still = true;
        foreach (string code in new[]{"en","fr"}) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            need(shell.locale.Code == code,code + ": the window in its language");
            Action<GraphicsSettings,string,int> build = (g,card,vendor) => {
                shell.hardware = Hardware.Sample(); shell.demoCapabilities = null;
                shell.hardware.gpus[0].name = card; shell.hardware.gpus[0].vendor = vendor; shell.hardware.gpus[0].device = null;
                shell.demoGraphics = g;
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                shell.lastPageFailure = null;
                shell.RenderPage(false);
                need(shell.lastPageFailure == null,code + " " + card + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
            };
            string switchName = shell.M("menu.frame_warp"), reachName = shell.M("menu.frame_warp_reach"), edgesName = shell.M("menu.frame_warp_edges");
            Func<OptRow> switchRow = () => RowNamed(shell,switchName);
            Func<CheckBox> toggle = () => Logical(switchRow()).OfType<CheckBox>().Single();
            Func<string,string[]> choiceWords = name => ChoicesOf(RowNamed(shell,name)).Select(ChoiceWords).ToArray();
            string nvidia = "NVIDIA GeForce RTX 4070";
            build(GraphicsSettings.Defaults(),nvidia,0x10de);
            need(switchRow() != null && RowNamed(shell,reachName) != null && RowNamed(shell,edgesName) != null,code + ": the three rows");
            need(RowSays(switchRow(),shell.M("menu.frame_warp.help")) && !shell.RowClock(switchRow()) && !shell.RowTagged(switchRow()),code + ": F10's line, live (no clock)");
            need(RowSays(RowNamed(shell,reachName),shell.M("menu.frame_warp_reach.help")) && RowSays(RowNamed(shell,edgesName),shell.M("menu.frame_warp_edges.help")),code + ": the lines of the reach and the edges");
            need(toggle().IsEnabled && toggle().IsChecked == false,code + ": the switch free and off by default");
            need(!RowOpen(RowNamed(shell,reachName),reachName) && !RowOpen(RowNamed(shell,edgesName),edgesName),code + ": the reach and the edges greyed while it is off");
            string[] degrees = GraphicsSettings.FrameWarpReaches.Select(t => (t / 10.0).ToString("0.0",shell.locale.Culture) + "\u00B0").ToArray();
            need(choiceWords(reachName).SequenceEqual(degrees) && degrees[0] == (code == "fr" ? "1,0\u00B0" : "1.0\u00B0") && degrees[2] == (code == "fr" ? "1,9\u00B0" : "1.9\u00B0"),
                code + ": the reach's choices in degrees (" + String.Join(" | ",choiceWords(reachName)) + ")");
            need(choiceWords(edgesName).SequenceEqual(new[]{shell.M("menu.frame_warp_edges.mirror"),shell.M("menu.frame_warp_edges.stretch")}),code + ": the edges' two choices");
            need(ChoicesOf(RowNamed(shell,reachName))[2].IsChecked == true && ChoicesOf(RowNamed(shell,edgesName))[0].IsChecked == true,code + ": 1.9 and mirror picked by default");
            need(shell.demoGraphics.Field("frame_warp") == null && shell.demoGraphics.Field("frame_warp_reach") == null,code + ": nothing written by showing the page");
            toggle().IsChecked = true; toggle().RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            need(Equals(shell.demoGraphics.Field("frame_warp"),true),code + ": the switch written true");
            need(toggle().IsChecked == true && RowOpen(RowNamed(shell,reachName),reachName) && RowOpen(RowNamed(shell,edgesName),edgesName),code + ": the reach and the edges open once it is on");
            ChoicesOf(RowNamed(shell,reachName))[4].IsChecked = true;
            need(shell.demoGraphics.Field("frame_warp_reach") is int && (int)shell.demoGraphics.Field("frame_warp_reach") == 30 && ChoicesOf(RowNamed(shell,reachName))[4].IsChecked == true,code + ": 3.0 written 30");
            ChoicesOf(RowNamed(shell,edgesName))[1].IsChecked = true;
            need(shell.demoGraphics.Field("frame_warp_edges") as string == "stretch" && ChoicesOf(RowNamed(shell,edgesName))[1].IsChecked == true,code + ": stretched written");
            ChoicesOf(RowNamed(shell,reachName))[2].IsChecked = true; ChoicesOf(RowNamed(shell,edgesName))[0].IsChecked = true;
            need(shell.demoGraphics.Field("frame_warp_reach") == null && shell.demoGraphics.Field("frame_warp_edges") == null,code + ": 1.9 and mirror back to no key");
            toggle().IsChecked = false; toggle().RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
            need(shell.demoGraphics.Field("frame_warp") == null && !RowOpen(RowNamed(shell,reachName),reachName),code + ": off again: no key, the two greyed");
            build(GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"frame_warp\":true,\"frame_warp_reach\":15,\"frame_warp_edges\":\"stretch\"}"),nvidia,0x10de);
            need(toggle().IsChecked == true && ChoicesOf(RowNamed(shell,reachName))[1].IsChecked == true && ChoicesOf(RowNamed(shell,edgesName))[1].IsChecked == true
                && RowOpen(RowNamed(shell,reachName),reachName),code + ": the file's values picked");

            foreach (var card in new Dictionary<string,int> { {"AMD Radeon RX 9070 XT",0x1002}, {"Intel Arc B580",0x8086} }) {
                var file = GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"frame_warp\":true,\"frame_warp_reach\":30}");
                build(file,card.Key,card.Value);
                need(switchRow() != null && !toggle().IsEnabled && toggle().IsChecked == false,code + " " + card.Key + ": the switch locked at Off, whatever the file says");
                need(RowSays(switchRow(),shell.Capital(shell.M("panel.not_nvidia"))),code + " " + card.Key + ": its reason under it");
                need(!RowOpen(RowNamed(shell,reachName),reachName) && !RowOpen(RowNamed(shell,edgesName),edgesName),code + " " + card.Key + ": the reach and the edges greyed");
                need(Equals(file.Field("frame_warp"),true) && Equals(file.Field("frame_warp_reach"),30),code + " " + card.Key + ": the file left as it is");
            }
        }
        Console.WriteLine("warp42Keys: frame_warp, frame_warp_reach and frame_warp_edges as the contract has them (lists, defaults, live, F10's texts in 7 languages, its three cases), read and refused as the engine reads them,"
            + " written in their forms with each default as no key and nothing written in passing, presets; the three rows (off by default, the reach and the edges greyed until it is on, degrees and words,"
            + " each choice written); locked at Off with its reason off an NVIDIA card; English and French");
    }
}
}
