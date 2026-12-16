// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    GraphicsSettings ChangesOf(GameEntry g) {
        var s = GraphicsFor(g);
        var t = Tuned;
        if (!demo && t != null && !s.ReadOnly && !s.HasRecommended(t)) s.SetRecommended(t);
        return s;
    }
    void ChangedRow(Panel card,GameEntry g) {
        var s = ChangesOf(g);
        int n = SettingsChanged.Count(s,SettingsChanged.HeldFor(g,s));
        StackPanel below = null;
        foreach (string warning in SettingsWarnings(s)) {
            if (below == null) below = new StackPanel();
            var line = Text(warning,12.5,P("Amber")); line.Margin = new Thickness(0,6,0,0);
            below.Children.Add(line);
        }
        var button = Btn(T("settingsDefaults"),delegate { AskDefaults(g); },"Button",Icons.Of("rotate-ccw"));
        button.IsEnabled = DefaultsOffered(g,s,n);
        Row(card,T("settingsChanged",n.ToString(locale.Culture)),null,button,below);
    }
    FrameworkElement ChangedBlock(GameEntry g) {
        var s = ChangesOf(g);
        int n = SettingsChanged.Count(s,SettingsChanged.HeldFor(g,s));
        var block = new StackPanel { Margin = new Thickness(0,18,0,0) };
        block.Children.Add(Text(T("settingsChanged",n.ToString(locale.Culture)),12.5,P("Muted"),500));
        var words = new TextBlock { Text = T("settingsDefaults"), TextWrapping = TextWrapping.Wrap };
        var button = new Button { Style = S("Ghost"), Content = words, Foreground = P("AccentLine"), FontSize = 12.5, Padding = new Thickness(0), MinHeight = 24,
            HorizontalAlignment = HorizontalAlignment.Left, HorizontalContentAlignment = HorizontalAlignment.Left, Margin = new Thickness(0,6,0,0) };
        AutomationProperties.SetName(button,T("settingsDefaults"));
        button.Click += delegate { Guard(delegate { AskDefaults(g); }); };
        button.IsEnabled = DefaultsOffered(g,s,n);
        block.Children.Add(button);
        return block;
    }
    bool DefaultsOffered(GameEntry g,GraphicsSettings s,int n) { return n > 0 && !s.ReadOnly && !working && !(playing && playGame == g); }
    List<string> SettingsWarnings(GraphicsSettings s) {
        var list = new List<string>();
        long over = AdapterSettings.Enabled && prefs.cardBudget > 0 ? 0 : SettingsChanged.VramLimitOver(s,SettingsGpu);
        if (over > 0) list.Add(T("vramLimitOver",Size(over << 20),M("menu.hint.default")));
        if (SettingsChanged.AliasOffWarned(s,hardware == null ? null : hardware.ram)) list.Add(T("aliasOffWarn",M("panel.alias_shares.0"),Requirements.CommitNowRamGiB));
        return list;
    }
    void AskDefaults(GameEntry g) {
        Ask(T("settingsDefaults"),T("settingsDefaultsBody"),T("settingsDefaultsYes"),delegate { ResetDefaults(g); });
    }
    void ResetDefaults(GameEntry g) {
        var s = ChangesOf(g);
        if (s.ReadOnly) return;
        var held = SettingsChanged.HeldFor(g,s);
        var names = SettingsChanged.Of(s,held).Select(c => c.Name).ToList();
        SettingsChanged.Reset(s,held);
        SaveFor(g,s);
        if (!demo && Diagnostics.Enabled) Diagnostics.LauncherLog(home,"Game settings: back to the defaults, " + names.Count + " setting(s): " + String.Join(", ",names));
        RefreshSection();
    }

    internal static void SettingsChangedWindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("settingsChanged (window): " + what); };
        var click = new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent);
        int pages = 0;
        foreach (string code in new[]{"en","fr","ru"}) {
            var p = new Preferences { onboarded = true, language = code };
            var shell = new Shell(home,p,true);
            need(shell.locale.Code == code,code + ": the page runs in " + shell.locale.Code);
            shell.hardware = Hardware.Sample();
            shell.hardware.ram = (16L << 30) - (300L << 20);
            shell.hardware.gpus[0].vram = 12L << 30; shell.hardware.gpus[0].budget = 11293L << 20;
            var game = p.library[0];
            Func<GraphicsSettings> tester = () => {
                var g = GraphicsSettings.Defaults();
                g.SetField("vram_limit_mb",12288); g.SetField("alias_share","off"); g.Reflex = "boost"; g.SetTitleChoice("directional_shadow_quality","medium");
                g.Language = code; g.ConsoleRequest = "series-s";
                return g;
            };
            string vramWarn = shell.T("vramLimitOver",shell.Size(11293L << 20),shell.M("menu.hint.default"));
            string aliasWarn = shell.T("aliasOffWarn",shell.M("panel.alias_shares.0"),Requirements.CommitNowRamGiB);
            Func<string,int> shown = text => Logical(shell.stage).OfType<TextBlock>().Count(t => t.Text == text);
            Func<Button> button = () => Logical(shell.stage).OfType<Button>().FirstOrDefault(b => NameOf(b) == shell.T("settingsDefaults"));
            Func<string,Button> inAsk = name => {
                var shade = shell.overlay.Children.OfType<Grid>().LastOrDefault();
                return shade == null ? null : Logical(shade).OfType<Button>().FirstOrDefault(b => NameOf(b) == name);
            };
            Action draw = delegate {
                shell.lastPageFailure = null;
                shell.RenderPage(false);
                pages++;
                need(shell.lastPageFailure == null,code + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
            };
            shell.demoGraphics = tester();
            shell.current = game; shell.page = "details"; shell.detailsTab = "overview";
            draw();
            int n = SettingsChanged.Count(shell.demoGraphics);
            need(n == 4,code + ": tester's four settings (" + n + ")");
            need(shown(shell.T("settingsChanged","4")) == 1,code + ": the line says 4");
            need(button() != null && button().IsEnabled,code + ": the button on");
            need(shown(vramWarn) == 1 && shown(aliasWarn) == 1,code + ": both warnings, once (" + shown(vramWarn) + ", " + shown(aliasWarn) + ")");
            int before = shell.overlay.Children.Count;
            button().RaiseEvent(click);
            need(shell.overlay.Children.Count == before + 1 && inAsk(shell.T("settingsDefaultsYes")) != null,code + ": the button asks");
            need(SettingsChanged.Count(shell.demoGraphics) == 4 && Convert.ToInt32(shell.demoGraphics.Field("vram_limit_mb")) == 12288,code + ": nothing changed while asked");
            inAsk(shell.T("cancel")).RaiseEvent(click);
            need(shell.overlay.Children.Count == before && SettingsChanged.Count(shell.demoGraphics) == 4,code + ": Cancel changes nothing");
            button().RaiseEvent(click);
            inAsk(shell.T("settingsDefaultsYes")).RaiseEvent(click);
            pages++;
            var after = shell.demoGraphics;
            need(shell.overlay.Children.Count == before && SettingsChanged.Count(after) == 0,code + ": confirmed, every setting at its default (" + SettingsChanged.Count(after) + ")");
            need(after.Field("vram_limit_mb") == null && after.Field("alias_share") == null && after.Reflex == "on" && after.TitleChoice("directional_shadow_quality",new[]{"medium"}) == null,
                code + ": the four put back");
            need(after.Language == code && after.ConsoleRequest == "series-s",code + ": the language and the console asked kept");
            need(shown(shell.T("settingsChanged","0")) == 1 && button() != null && !button().IsEnabled,code + ": the line at 0, the button greyed");
            need(shown(vramWarn) == 0 && shown(aliasWarn) == 0,code + ": the warnings gone");
            shell.hardware.ram = 32L << 30;
            var within = tester(); within.SetField("vram_limit_mb",8192); shell.demoGraphics = within;
            draw();
            need(shown(vramWarn) == 0 && shown(aliasWarn) == 0 && shown(shell.T("settingsChanged","4")) == 1,code + ": no warning where none applies");
            var cut = tester(); MfgUnlocker.Set(cut,false); shell.demoGraphics = cut;
            game.mfgFallback = new MfgFallback { at = "2026-12-09T17:20:00Z", code = 1, cause = "before_world" };
            draw();
            need(shown(shell.T("settingsChanged","4")) == 1,code + ": the launcher's cut not counted");
            button().RaiseEvent(click); inAsk(shell.T("settingsDefaultsYes")).RaiseEvent(click); pages++;
            need(Equals(shell.demoGraphics.Field(MfgUnlocker.Field),false) && game.mfgFallback != null && shown(shell.T("settingsChanged","0")) == 1,
                code + ": the launcher's cut kept off by the reset, its mark kept");
            game.mfgFallback = null;
            var mine = tester(); MfgUnlocker.Set(mine,false); shell.demoGraphics = mine;
            draw();
            need(shown(shell.T("settingsChanged","5")) == 1,code + ": the player's cut counted");
            button().RaiseEvent(click); inAsk(shell.T("settingsDefaultsYes")).RaiseEvent(click); pages++;
            need(shell.demoGraphics.Field(MfgUnlocker.Field) == null && MfgUnlocker.On(shell.demoGraphics) && shown(shell.T("settingsChanged","0")) == 1,
                code + ": the player's cut put back on");
            shell.demoGraphics = tester(); shell.detailsTab = "settings"; shell.gamePage = 0;
            draw();
            var columns = shell.sectionHost.Child as Panel;
            var grid = columns == null ? null : columns as Grid ?? columns.Children.OfType<Grid>().FirstOrDefault();
            need(grid != null && grid.Children.Count == 2 && ((Panel)grid.Children[0]).Children.OfType<RadioButton>().Count() == GameMenu.Tabs.Length,code + ": the nine categories beside the page");
            need(Logical(grid.Children[0]).OfType<TextBlock>().Count(t => t.Text == shell.T("settingsChanged","4")) == 1,code + ": the line under the categories");
            need(button() != null && button().IsEnabled && Logical(grid.Children[0]).Contains(button()),code + ": its button there");
            button().RaiseEvent(click);
            need(SettingsChanged.Count(shell.demoGraphics) == 4,code + ": asked there too, nothing changed");
            inAsk(shell.T("settingsDefaultsYes")).RaiseEvent(click);
            pages++;
            need(SettingsChanged.Count(shell.demoGraphics) == 0 && shown(shell.T("settingsChanged","0")) == 1 && !button().IsEnabled,code + ": reset there, the line at 0");
        }
        Console.WriteLine("settingsChanged (window): tester's case on the overview, 4 settings said with both warnings, asked before anything changes (Cancel changes nothing), then all at"
            + " their defaults, the language and the console asked kept, the line at 0 and the button greyed; MFG Unlocker kept off by the launcher after a crash left off, the player's own cut"
            + " put back on; the same under the settings' categories; en, fr, ru; " + pages + " pages drawn");
    }
}
}
