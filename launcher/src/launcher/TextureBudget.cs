// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    const string TextureBudgetShot = "details-settings-texture-budget";
    const string TextureBudgetVariable = "KELVAROQ_TEXTURE_BUDGET";

    void TextureBudgetRow(Panel card,GraphicsSettings g,bool edit) {
        var words = GraphicsSettings.TextureBudgets;
        string forced = Environment.GetEnvironmentVariable(TextureBudgetVariable);
        string selected = forced == null ? g.TextureBudget : forced.Trim().ToLowerInvariant();
        int at = Math.Max(0,Array.IndexOf(words,selected));
        string label = M("panel.texture_budget");
        string help = M("panel.help.texture_budget");
        var locked = forced == null ? null : LockNote(GameMenu.Format(M("menu.status.forced"),TextureBudgetVariable));
        searchKeyNext = "texture_budget";
        Opt(card,label,When("texture_budget"),help,Segmented(label,words.Select(w => M("texture_budget." + w)).ToArray(),at,
            i => { g.TextureBudget = words[i]; SaveGraphics(g); },edit && forced == null),Below(locked));
    }

    internal static void TextureBudgetChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,why) => { if (!ok) throw new InvalidOperationException("textureBudget: " + why); };
        string saved = Environment.GetEnvironmentVariable(TextureBudgetVariable);
        try {
            Environment.SetEnvironmentVariable(TextureBudgetVariable,null);
            foreach (string code in new[]{"fr","en"}) {
                var prefs = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,prefs,true);
                shell.hardware = Hardware.Sample();
                shell.hardware.gpus[0].vram = 8L << 30;
                shell.demoGraphics = GraphicsSettings.Defaults();
                shell.current = prefs.library[0];
                shell.page = "details";
                shell.detailsTab = "settings";
                shell.gamePage = 0;
                shell.RenderPage(false);
                Func<OptRow> row = () => Logical(shell.stage).OfType<OptRow>().Single(r => NameOf(r) == shell.M("panel.texture_budget"));
                Func<RadioButton[]> choices = () => Logical(row()).OfType<RadioButton>().ToArray();
                Func<string[]> texts = () => Logical(row()).OfType<TextBlock>().Select(t => t.Text).ToArray();
                need(choices()[0].IsChecked == true && shell.demoGraphics.Field("texture_budget") == null,code + " game selected");
                foreach (int i in new[]{1,2,0}) {
                    choices()[i].IsChecked = true;
                    need(shell.demoGraphics.TextureBudget == GraphicsSettings.TextureBudgets[i],code + " choice " + i);
                }
                shell.RenderPage(false);
                string[] small = texts();
                shell.hardware.gpus[0].vram = 12L << 30;
                shell.RenderPage(false);
                need(texts().SequenceEqual(small),code + " the row differs between 8 and 12 GB: " + string.Join(" | ",small) + " / " + string.Join(" | ",texts()));
                string help = shell.M("panel.help.texture_budget");
                need(code == "fr" ? help.Contains("tiers de la mémoire vidéo") && !help.Contains("saccade")
                                  : help.Contains("a third of video memory") && !help.Contains("stutter"),code + " help: " + help);
                Environment.SetEnvironmentVariable(TextureBudgetVariable,"reduced");
                shell.RenderPage(false);
                need(choices()[1].IsChecked == true && !choices()[1].IsEnabled,code + " environment override");
                Environment.SetEnvironmentVariable(TextureBudgetVariable,null);
            }
        } finally { Environment.SetEnvironmentVariable(TextureBudgetVariable,saved); }
    }
}
}
