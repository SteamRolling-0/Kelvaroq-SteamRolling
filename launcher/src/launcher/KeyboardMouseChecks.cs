// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void KeyboardMouseChecks(string home) {
        UiContext();
        Motion.Still = true;
        const string variable = "KELVAROQ_KBM_IGNORE";
        string before = Environment.GetEnvironmentVariable(variable);
        try {
            Environment.SetEnvironmentVariable(variable,null);
            foreach (string code in Locale.Codes) {
                CheckKeyboardMousePage(home,code);
            }
            Console.WriteLine("kbmIgnore: controls, profile, shortcuts and overrides in " + Locale.Codes.Length + " languages");
        } finally {
            Environment.SetEnvironmentVariable(variable,before);
        }
    }

    static void CheckKeyboardMousePage(string home,string code) {
        Action<bool,string> need = (ok,reason) => {
            if (!ok) throw new InvalidOperationException("kbmIgnore: " + code + ": " + reason);
        };
        var texts = GameMenu.Texts(code);
        foreach (string key in new[]{"menu.kbm","menu.kbm.active","menu.kbm.pad","menu.kbm.help","search.menu.kbm"})
            need(texts.ContainsKey(key) && !String.IsNullOrWhiteSpace(texts[key]),key);

        var p = new Preferences { onboarded = true, language = code };
        var shell = new Shell(home,p,true);
        shell.hardware = Hardware.Sample();
        shell.current = p.library[0];
        shell.page = "details";
        shell.detailsTab = "settings";
        shell.gamePage = 5;
        shell.advancedOpen.Clear();
        shell.demoGraphics = GraphicsSettings.Defaults();
        const string file = "[overlay]\ncycle_key = \"F3\"\n[pad]\nA = \"B\"\nB = \"A\"\nmenu_open = \"guide\"\n[mouse]\nenabled = false\n";
        shell.demoMouse = file;
        Func<RadioButton[]> build = () => {
            shell.RenderPage(false);
            need(shell.lastPageFailure == null && shell.locale.Code == code,"controls page");
            var parts = Logical(shell.sectionHost).ToList();
            var track = parts.OfType<Border>().SingleOrDefault(b => NameOf(b) == texts["menu.kbm"]);
            need(track != null,"missing row");
            var options = Logical(track).OfType<RadioButton>().ToArray();
            need(options.Select(o => o.Content as string).SequenceEqual(new[]{texts["menu.kbm.active"],texts["menu.kbm.pad"]}),"choice order");
            need(options.Count(o => o.IsChecked == true) == 1,"selection");
            return options;
        };
        var row = build();
        need(row[0].IsChecked == true && row[1].IsEnabled,"active by default");
        need(SearchMatches("controller",shell.SearchTexts(texts["menu.kbm"],null,null)),"search");
        row[1].IsChecked = true;
        string saved = shell.demoMouse;
        need(GameMenu.SectionField(saved,"pad","ignore_kbm") == "true","missing [pad] ignore_kbm");
        need(GameMenu.SectionField(saved,"mouse","enabled") == "false" && GameMenu.SectionField(saved,"overlay","cycle_key") == "F3","mouse and panel key");
        need(GameMenu.ReadPadMenuOpen(saved) == 1 && GameMenu.ReadPad(saved).SequenceEqual(GameMenu.ReadPad(file)),"pad settings");
        shell.demoMouse = GameMenu.WithLayout(GameMenu.WithPad(saved,GameMenu.ReadPad(file)),1);
        row = build();
        need(row[1].IsChecked == true,"choice after remapping");
        row[0].IsChecked = true;
        need(GameMenu.SectionField(shell.demoMouse,"pad","ignore_kbm") == "false","active written");

        shell.demoMouse = saved;
        need(build()[1].IsChecked == true,"live reload");
        const string variable = "KELVAROQ_KBM_IGNORE";
        Environment.SetEnvironmentVariable(variable,"0");
        row = build();
        need(row[0].IsChecked == true && !row[1].IsEnabled && shell.demoMouse == saved,"forced active");
        shell.demoMouse = file;
        Environment.SetEnvironmentVariable(variable,"1");
        row = build();
        need(row[1].IsChecked == true && !row[0].IsEnabled && shell.demoMouse == file,"forced ignore");
        Environment.SetEnvironmentVariable(variable,"invalid");
        row = build();
        need(row[0].IsChecked == true && row[1].IsEnabled,"invalid override");
        Environment.SetEnvironmentVariable(variable,null);
    }
}
}
