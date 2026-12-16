// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    void DrawHdrToneShot() {
        page = "details"; detailsTab = "settings"; gamePage = 0;
        advancedOpen.Add(gamePage);
        demoGraphics = GraphicsSettings.Defaults();
        demoGraphics.SetHdr("auto");
        Draw();
        var rows = LogicalAll<OptRow>(root).ToList();
        var paper = rows.Single(r => NameOf(r) == M("menu.hdr_paper_white"));
        var black = rows.Single(r => NameOf(r) == M("menu.hdr_black"));
        ScrollToShow(black);
        foreach (var row in new[]{paper,black}) {
            var bounds = row.TransformToAncestor(root).TransformBounds(new Rect(row.RenderSize));
            if (bounds.Width <= 0 || bounds.Height <= 0 || !new Rect(view).Contains(bounds))
                throw new InvalidOperationException("HDR row outside the capture: " + NameOf(row));
        }
    }

    internal static void HdrTone39Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("hdrTone39: " + what); };
        string dir = Path.Combine(root,"hdrTone39"); Directory.CreateDirectory(dir);
        string path = GraphicsSettings.PathIn(dir);
        Func<object,GraphicsSettings> fileWith = display => {
            File.WriteAllText(path,Files.Json.Serialize(new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",1}, {"display",display} }));
            return GraphicsSettings.LoadFile(path);
        };

        byte[] bytes;
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("graphics-contract.json")) {
            need(stream != null,"the contract is embedded");
            using (var copy = new MemoryStream()) { stream.CopyTo(copy); bytes = copy.ToArray(); }
        }
        string sha = String.Concat(SHA256.Create().ComputeHash(bytes).Select(b => b.ToString("x2")));
        var keys = (Dictionary<string,object>)SettingsContractChecks.Contract()["keys"];
        need(VideoContractMatches(sha,keys),"the contract copy is the engine's, byte for byte (" + sha + ")");
        var paperSpec = (Dictionary<string,object>)keys["display.hdr_paper_white"];
        var blackSpec = (Dictionary<string,object>)keys["display.hdr_black"];
        need(Convert.ToInt32(paperSpec["default"]) == 200 && (string)paperSpec["effect"] == "next_start" && (string)paperSpec["label"] == "menu.hdr_paper_white","display.hdr_paper_white: default 200 (the console's), next start, menu.hdr_paper_white");
        need(Convert.ToInt32(blackSpec["default"]) == 0 && (string)blackSpec["effect"] == "next_start" && (string)blackSpec["label"] == "menu.hdr_black","display.hdr_black: default 0 (the screen's), next start, menu.hdr_black");
        need(GraphicsSettings.HdrPaperWhites.SequenceEqual(new[]{80,100,150,200,250,300,400}) && GraphicsSettings.HdrBlacks.SequenceEqual(new[]{0,1,10,50,100,500,1000}),"the lists are the contract's");

        var fresh = GraphicsSettings.Defaults();
        need(fresh.DisplayHdrPaperWhite == 200 && fresh.DisplayHdrBlack == 0,"the defaults are 200 and 0");
        var silent = fileWith(new Dictionary<string,object> { {"mode","windowed"} });
        need(silent.DisplayHdrPaperWhite == 200 && silent.DisplayHdrBlack == 0 && silent.Refused.Count == 0,"a file without them reads the defaults, refuses nothing");

        foreach (int nits in GraphicsSettings.HdrPaperWhites) {
            var g = fileWith(new Dictionary<string,object> { {"hdr_paper_white",nits} });
            need(g.Refused.Count == 0 && g.DisplayHdrPaperWhite == nits,"accepted: hdr_paper_white " + nits);
        }
        foreach (int units in GraphicsSettings.HdrBlacks) {
            var g = fileWith(new Dictionary<string,object> { {"hdr_black",units} });
            need(g.Refused.Count == 0 && g.DisplayHdrBlack == units,"accepted: hdr_black " + units);
        }
        foreach (object bad in new object[]{0,79,120,500,-200,200.5,"200",true,null}) {
            var g = fileWith(new Dictionary<string,object> { {"hdr_paper_white",bad} });
            need(g.Refused.Contains("display.hdr_paper_white") && g.DisplayHdrPaperWhite == 200,"refused: hdr_paper_white " + (bad ?? "null"));
        }
        foreach (object bad in new object[]{2,20000,-1,0.5,"10",true,null}) {
            var g = fileWith(new Dictionary<string,object> { {"hdr_black",bad} });
            need(g.Refused.Contains("display.hdr_black") && g.DisplayHdrBlack == 0,"refused: hdr_black " + (bad ?? "null"));
        }

        var mine = fileWith(new Dictionary<string,object> { {"mode","windowed"}, {"future_key",7} });
        mine.SetHdrPaperWhite(300); mine.SetHdrBlack(100);
        mine.Save(dir,"launcher");
        var back = GraphicsSettings.Load(dir);
        need(back.DisplayHdrPaperWhite == 300 && back.DisplayHdrBlack == 100 && (string)back.DisplayValue("mode") == "windowed","the choices written and read back, the others kept");
        string saved = File.ReadAllText(path);
        need(saved.Contains("\"hdr_paper_white\"") && saved.Contains("\"hdr_black\"") && saved.Contains("future_key"),"the file holds both keys and the unknown one: " + saved);
        back.SetHdrPaperWhite(200); back.SetHdrBlack(0);
        back.Save(dir,"launcher");
        var cleared = GraphicsSettings.Load(dir);
        need(cleared.DisplayHdrPaperWhite == 200 && cleared.DisplayHdrBlack == 0 && cleared.DisplayValue("hdr_paper_white") == null && cleared.DisplayValue("hdr_black") == null,"back to the console's values: no key written");
        need(File.ReadAllText(path).Contains("future_key"),"the unknown key stays after the choices go back to the defaults");

        need(HdrBlackNits(1) == "0.0001" && HdrBlackNits(10) == "0.001" && HdrBlackNits(50) == "0.005" && HdrBlackNits(100) == "0.01" && HdrBlackNits(1000) == "0.1","the black levels in nits");

        foreach (string code in Locale.Codes) {
            var shell = new Shell(dir,new Preferences { onboarded = true, language = code },true);
            string paper = GameMenu.Tr(code,"menu.hdr_paper_white"), black = GameMenu.Tr(code,"menu.hdr_black");
            Func<string,IList<string>> rows = hdr => {
                var card = new StackPanel();
                shell.HdrRows(card,fileWith(new Dictionary<string,object> { {"hdr",hdr} }),true);
                if (hdr != "off") {
                    Func<string,string> selected = label => (string)LogicalAll<ComboBox>(card).Single(c => NameOf(c) == label).SelectedItem;
                    string screen = GameMenu.Tr(code,"menu.hdr_peak.screen");
                    string white = GameMenu.Format(GameMenu.Tr(code,"menu.hdr_peak.nits"),"200");
                    need(selected(paper) == white && selected(black) == screen,
                        code + ": " + hdr + " shows the console white and the screen black");
                }
                return LogicalTexts(card).ToList();
            };
            foreach (string key in new[]{"menu.hdr_paper_white","menu.hdr_paper_white.help","menu.hdr_black","menu.hdr_black.help"})
                need(!String.IsNullOrWhiteSpace(GameMenu.Text(code,key)) && GameMenu.Text(code,key) != key,code + ": the text " + key);
            foreach (string row in new[]{"menu.hdr_paper_white","menu.hdr_black"})
                need(!GameMenu.Text(code,row + ".help").ToLowerInvariant().Contains(GameMenu.Text(code,row).ToLowerInvariant()),code + ": the help of " + row + " does not say the label again");
            var off = rows("off"); var auto = rows("auto");
            need(!off.Contains(paper) && !off.Contains(black),code + ": Off shows neither row: " + String.Join(" | ",off));
            need(auto.Contains(paper) && auto.Contains(black),code + ": Automatic shows both rows: " + String.Join(" | ",auto));
            need(rows("on").Contains(paper) && rows("on").Contains(black),code + ": On shows both rows");
        }
        Console.WriteLine("hdrTone39: display.hdr_paper_white and display.hdr_black read, written and refused as the engine does, the console's defaults writing nothing, the rows hidden in Off, in 7 languages");
    }
}
}
