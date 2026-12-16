// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static readonly Dictionary<string,string> UnsetTextureBudget = new Dictionary<string,string> {
        {"en","Adaptive"}, {"fr","Adaptatif"}, {"es","Adaptativo"}, {"de","Adaptiv"}, {"it","Adattivo"}, {"pt-BR","Adaptativo"},
        {"ru","Адаптивный"}, {"pl","Adaptacyjne"}, {"zh-CN","自适应"} };
    static readonly Dictionary<string,string> GameTextureBudget = new Dictionary<string,string> {
        {"en","Game"}, {"fr","Jeu"}, {"es","Juego"}, {"de","Spiel"}, {"it","Gioco"}, {"pt-BR","Jogo"}, {"ru","Игра"}, {"pl","Gra"}, {"zh-CN","游戏"} };

    internal static void TextureBudgetLabelChecks(string home) {
        Action<bool,string> need = (ok,why) => { if (!ok) throw new InvalidOperationException("textureBudgetLabel46: " + why); };
        var words = GraphicsSettings.TextureBudgets;
        need(words.Length == 3 && words[0] == "game" && words[1] == "reduced" && words[2] == "auto","the choices: " + String.Join(", ",words));
        string folder = Directory.CreateDirectory(Path.Combine(home,"texture-budget-label")).FullName, file = GraphicsSettings.PathIn(folder);
        var g = GraphicsSettings.Defaults();
        g.TextureBudget = "reduced";
        g.Save(folder,"launcher");
        g = GraphicsSettings.LoadFile(file);
        need(g.Field("texture_budget") as string == "reduced","reduced written");
        g.TextureBudget = words[0];
        need(g.Field("texture_budget") == null,"the first choice leaves no key");
        g.Save(folder,"launcher");
        var raw = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
        need(!raw.ContainsKey("texture_budget") && GraphicsSettings.LoadFile(file).Field("texture_budget") == null,"graphics.json without texture_budget after the first choice");

        foreach (string code in InterfaceLanguages.Bundled) {
            string label;
            GameMenu.Texts(code).TryGetValue("texture_budget." + words[0],out label);
            need(label == UnsetTextureBudget[code],code + ": the choice without a key reads « " + label + " », not the engine's automatic mode");
            need(label != GameTextureBudget[code],code + ": the choice without a key named as the game's own budget");
            need(label != GameMenu.Tr(code,"texture_budget." + words[1]) && label != GameMenu.Tr(code,"texture_budget." + words[2]),code + ": the same label as a written choice");
        }

        UiContext();
        Motion.Still = true;
        string saved = Environment.GetEnvironmentVariable(TextureBudgetVariable);
        try {
            Environment.SetEnvironmentVariable(TextureBudgetVariable,null);
            foreach (string code in new[]{"fr","en"}) {
                var prefs = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,prefs,true);
                shell.hardware = Hardware.Sample();
                shell.demoGraphics = GraphicsSettings.Defaults();
                shell.current = prefs.library[0];
                shell.page = "details";
                shell.detailsTab = "settings";
                shell.gamePage = 0;
                shell.RenderPage(false);
                Func<RadioButton[]> choices = () => Logical(Logical(shell.stage).OfType<OptRow>().Single(r => NameOf(r) == shell.M("panel.texture_budget"))).OfType<RadioButton>().ToArray();
                need(choices().Length == 3 && choices()[0].Content as string == UnsetTextureBudget[code] && choices()[0].IsChecked == true,
                    code + ": the row's first choice « " + choices()[0].Content + " », selected without a key");
                choices()[1].IsChecked = true;
                need(shell.demoGraphics.Field("texture_budget") as string == "reduced",code + ": Reduced written");
                choices()[0].IsChecked = true;
                need(shell.demoGraphics.Field("texture_budget") == null,code + ": the first choice leaves no key");
            }
        } finally { Environment.SetEnvironmentVariable(TextureBudgetVariable,saved); }
        Console.WriteLine("textureBudgetLabel46: the choice without a key named as the engine's automatic mode in the nine languages and in the row, never the game's own budget; no key written");
    }
}
}
