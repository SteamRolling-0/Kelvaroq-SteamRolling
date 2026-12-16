// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void SettingsDocChecks(string home) {
        const string S = "settingsDoc";
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(S + ": " + what); };
        string docs = GuideFolder();
        need(docs != null,"docs\\settings.md and docs\\settings.fr.md found beside the program or in the tree");
        var keys = ((Dictionary<string,object>)SettingsContractChecks.Contract()["keys"]).Keys.ToList();
        need(keys.Count > 30,"the contract's keys");
        foreach (string name in new[]{"settings.md","settings.fr.md"}) {
            string page = File.ReadAllText(Path.Combine(docs,name));
            need(page.StartsWith("# ",StringComparison.Ordinal),name + " starts with its title");
            var lacking = keys.Where(k => page.IndexOf("`" + k + "`",StringComparison.Ordinal) < 0).ToList();
            need(lacking.Count == 0,name + " lacks " + String.Join(", ",lacking));
        }
        string package = Path.Combine(home,"settingsDoc-package"), inside = Path.Combine(package,"docs");
        Directory.CreateDirectory(inside);
        need(Mods.Guide(package,"en","settings") == null && Mods.Guide(null,"fr","settings") == null,"none in a build folder");
        File.WriteAllText(Path.Combine(inside,"settings.md"),"# Kelvaroq settings files\n");
        need(Mods.Guide(package,"fr","settings") == Path.Combine(inside,"settings.md") && Mods.Guide(package,"en","settings") == Path.Combine(inside,"settings.md"),"English when the French is missing");
        File.WriteAllText(Path.Combine(inside,"settings.fr.md"),"# Fichiers de réglages de Kelvaroq\n");
        need(Mods.Guide(package,"fr","settings") == Path.Combine(inside,"settings.fr.md") && Mods.Guide(package,"de","settings") == Path.Combine(inside,"settings.md"),"French in French");
        need(Mods.Guide(package,"en") == null,"the mods guide is another file");
        UiContext();
        var probe = OpenProbe;
        try {
            string en = new Locale("en").T("settingsGuide");
            foreach (string code in Locale.Codes) {
                var l = new Locale(code);
                need(l.T("settingsGuide").Length > 0 && (code == "en" || l.T("settingsGuide") != en),code + ": the link's words");
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                shell.hardware = Hardware.Sample();
                shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings";
                var menu = shell.PresetsMenu(GraphicsSettings.Defaults(),true,new List<Presets.Preset>());
                var lines = Logical(menu).OfType<Button>().ToList();
                var names = lines.Select(NameOf).ToList();
                int import = names.IndexOf(shell.T("presetImport")), guide = names.IndexOf(shell.T("settingsGuide"));
                need(import >= 0 && guide == import + 1 && names.Count(x => x == shell.T("settingsGuide")) == 1,code + ": the link right after Import… (" + String.Join(" | ",names) + ")");
                string opened = null;
                OpenProbe = target => opened = target;
                lines[guide].RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                need(opened == @"docs\settings.md",code + ": a click opens the guide (" + opened + ")");
            }
        } finally { OpenProbe = probe; }
        Console.WriteLine("settingsDoc: every key of the contract in both pages of the guide, the guide found like the mods guide, its link after Import… in nine languages, a click opens it");
    }
    internal static string GuideFolder() {
        var starts = new List<string> { Product.Base, Environment.CurrentDirectory };
        foreach (string start in starts) {
            for (var dir = start == null ? null : new DirectoryInfo(start); dir != null; dir = dir.Parent) {
                string docs = Path.Combine(dir.FullName,"docs");
                if (File.Exists(Path.Combine(docs,"settings.md")) && File.Exists(Path.Combine(docs,"settings.fr.md"))) return docs;
            }
        }
        return null;
    }
}
}
