// SPDX-License-Identifier: GPL-3.0-or-later

using System;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    RadioButton[] PromptOptions() {
        var track = Logical(sectionHost).OfType<Border>().Single(b => NameOf(b) == M("menu.prompts"));
        return Logical(track).OfType<RadioButton>().ToArray();
    }

    void SharedPromptChecks(Action<bool,string> need) {
        string path = OverlayKey.PathIn(SettingsHome);
        const string other = "[mouse]\nenabled = true\n";
        Files.WriteAtomic(path,other);
        gamePage = 5;
        RefreshSection();
        need(PromptOptions()[0].IsChecked == true && File.ReadAllText(path) == other,"default prompts");

        foreach (string style in new[]{"xbox","auto","unknown","PlayStation"}) {
            string text = other + "[prompts]\nstyle = \"" + style + "\" # keep\n";
            Files.WriteAtomic(path,text);
            DateTime stamp = File.GetLastWriteTimeUtc(path);
            SharedChanged();
            var options = PromptOptions();
            int selected = style == "xbox" ? 1 : style == "PlayStation" ? 2 : 0;
            need(options.Count(o => o.IsChecked == true) == 1 && options[selected].IsChecked == true,
                "F10 prompt style " + style);
            need(File.ReadAllText(path) == text && File.GetLastWriteTimeUtc(path) == stamp,"prompt refresh is read only");
        }

        PromptOptions()[0].IsChecked = true;
        need(GameMenu.SectionField(File.ReadAllText(path),"prompts","style") == "auto","automatic prompt style saved");
        need(PromptOptions()[0].IsChecked == true && File.ReadAllText(path) == other + "[prompts]\nstyle = \"auto\" # keep\n",
            "automatic prompt style preserves other fields");

        foreach (string code in Locale.Codes) {
            var p = new Preferences { onboarded = true, language = code };
            var view = new Shell(home,p,true);
            view.hardware = Hardware.Sample();
            view.current = p.library[0]; view.page = "details"; view.detailsTab = "settings"; view.gamePage = 5;
            view.demoGraphics = GraphicsSettings.Defaults();
            view.demoMouse = other;
            view.RenderPage(false);
            var options = view.PromptOptions();
            string label = GameMenu.Text(code,"menu.prompts.auto");
            need(view.locale.Code == code && !String.IsNullOrEmpty(label) && options[0].Content as string == label
                && options[0].IsEnabled && options[0].IsChecked == true,"automatic prompt label " + code);
            options[1].IsChecked = true;
            need(GameMenu.SectionField(view.demoMouse,"prompts","style") == "xbox","fixed prompts " + code);
            view.PromptOptions()[0].IsChecked = true;
            need(GameMenu.SectionField(view.demoMouse,"prompts","style") == "auto","automatic prompts " + code);
        }
        Console.WriteLine("sharedSync: automatic prompt round trip in " + Locale.Codes.Length + " languages");
    }
}
}
