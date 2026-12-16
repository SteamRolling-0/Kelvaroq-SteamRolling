// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void SettingsUxChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("settingsUx: " + what); };
        Action<Button> click = b => b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
        int rows = 0;
        foreach (string code in new[]{ "fr", "en" }) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            try {
                need(shell.locale.Code == code,code + ": the window runs in " + shell.locale.Code);
                Func<string,StackPanel> built = name => {
                    shell.lastPageFailure = null;
                    var panel = new StackPanel();
                    shell.BuildSection(name,panel);
                    need(shell.lastPageFailure == null && panel.Children.Count > 0,code + ": " + name + " built" + (shell.lastPageFailure == null ? "" : ": " + shell.lastPageFailure.Message));
                    return panel;
                };
                Func<DependencyObject,string,Button> fold = (panel,count) => Logical(panel).OfType<Button>()
                    .SingleOrDefault(b => NameOf(b).StartsWith(shell.M("menu.advanced") + ", " + count,StringComparison.Ordinal));

                var sections = shell.Sections();
                need(!sections.Contains("mods") && !sections.Contains("privacy") && sections[0] == "general" && sections[sections.Count - 1] == "about",
                    code + ": the tabs " + String.Join(",",sections));

                shell.page = "settings"; shell.section = "general"; shell.current = null; shell.settingsOpen.Clear();
                shell.RenderPage(false);
                var words = LogicalTexts(shell.sectionHost).ToList();
                need(words.Contains(shell.T("consoleNewGames")) && !words.Contains(shell.T("streamBudget")) && !words.Contains(shell.T("cardBudget")),
                    code + ": General's budgets in sight, not behind Advanced");
                var line = fold(shell.sectionHost,"2");
                need(line != null,code + ": General's Advanced line, its two rows");
                click(line);
                words = LogicalTexts(shell.sectionHost).ToList();
                need(shell.settingsOpen.Contains(MemoryFold) && words.Contains(shell.T("streamBudget")) && words.Contains(shell.T("cardBudget")),code + ": Advanced opened, its budgets");
                click(fold(shell.sectionHost,"2"));
                need(!shell.settingsOpen.Contains(MemoryFold) && !LogicalTexts(shell.sectionHost).Contains(shell.T("streamBudget")),code + ": Advanced closed again");

                if (sections.Contains("diagnostics")) {
                    var diagnostics = built("diagnostics");
                    var lines = LogicalTexts(diagnostics).ToList();
                    need(!lines.Contains(shell.T("reportIssue")) && lines.Contains(shell.T("reportUnavailable"))
                        && Logical(diagnostics).OfType<Button>().Count(b => NameOf(b) == shell.T("exportDiagnostics")) == 1
                        && lines.Count(t => t == shell.T("exportDiagnostics")) <= 2,code + ": one row for the report, kept on this PC");
                    need(!lines.Contains(shell.T("cardDiagnostics")) && !lines.Contains(shell.T("mipTiming")) && fold(diagnostics,"2") != null,code + ": the traces behind Advanced");
                }

                shell.SettingsPage();
                foreach (string key in new[]{ "streamBudget", "mipTiming" }) {
                    if (key == "mipTiming" && !sections.Contains("diagnostics")) continue;
                    shell.settingsSearch.Text = shell.T(key);
                    need(shell.SearchFound().Contains(shell.T(key)),code + ": the search finds " + key + " (" + String.Join(" | ",shell.SearchFound()) + ")");
                }
                shell.settingsSearch.Text = "";

                var storage = built("storage");
                var titles = LogicalTexts(storage).ToList();
                int warm = titles.IndexOf(shell.T("warmup")), caches = titles.IndexOf(shell.T("shadersCache")), disk = titles.IndexOf(shell.T("diskUse")),
                    folders = titles.IndexOf(shell.T("storageFolders"));
                need(warm >= 0 && caches > warm && disk > caches && folders > disk && !titles.Contains(shell.T("storage")),
                    code + ": Storage's cards in their order (" + warm + "," + caches + "," + disk + "," + folders + ")");
                need(Logical(storage).OfType<Button>().Count(b => NameOf(b) == shell.T("diskMove")) == 1 && Logical(storage).OfType<Button>().Count(b => NameOf(b) == shell.T("move")) <= 1
                    && Logical(storage).OfType<Button>().Count(b => NameOf(b) == shell.T("prepareNow")) == 1,code + ": the cache's move once, Prepare now at the card's foot");

                foreach (string name in sections.Where(s => s != "about" && s != "agents")) {
                    foreach (var card in Logical(built(name)).OfType<FrameworkElement>().Where(e => (e.Tag as string) == Columns.Card)) {
                        var texts = Logical(card).OfType<TextBlock>().ToList();
                        var title = texts.FirstOrDefault(t => t.FontSize == 17 && t.FontFamily == shell.Display);
                        if (title == null) continue;
                        foreach (var caption in texts.Where(t => t.FontSize == 14 && t.FontWeight == FontWeights.SemiBold)) {
                            rows++;
                            need(caption.Text != title.Text,code + ": " + name + "'s card « " + title.Text + " » has a row of the same name");
                        }
                    }
                }
            } finally { shell.Close(); }
        }

        var en = new Locale("en","en");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            need(l.Strings.ContainsKey("storageFolders") && l.T("storageFolders").Trim().Length > 0,code + ": storageFolders");
            if (code != "en") need(l.T("storageFolders") != en.T("storageFolders"),code + ": storageFolders in English");
            need(l.T("warmMode") != l.T("warmup"),code + ": a row named as its card");
            foreach (string gone in new[]{ "noticesTitle", "newsOpen", "prepareNowHint", "sessionAutoSendHint", "modsMovedTitle", "section_mods",
                    "section_privacy", "testerCard", "myData", "sentData", "sentDataHint", "sessionAutoSend", "updateNotices", "updateNoticesHint" })
                need(!l.Strings.ContainsKey(gone),code + ": " + gone + " left");
        }
        Console.WriteLine("settingsUx: no Privacy tab nor send's switch; "
            + "Advanced closed, opened, found; one report row; Storage in order; " + rows + " rows, none named as its card; 9 languages");
    }
}
}
