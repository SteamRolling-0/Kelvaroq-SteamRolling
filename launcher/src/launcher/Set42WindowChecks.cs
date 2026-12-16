// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    static OptRow RowNamed(Shell s,string name) {
        return Logical(s.sectionHost).OfType<OptRow>().FirstOrDefault(r => NameOf(r) == name || NameOf(r).StartsWith(name + ", ",StringComparison.Ordinal));
    }
    static List<RadioButton> ChoicesOf(OptRow row) { return row == null ? new List<RadioButton>() : Logical(row).OfType<RadioButton>().ToList(); }
    static string ChoiceWords(RadioButton b) { return b.Content as string ?? NameOf(b).Split(',')[0]; }
    static bool RowOpen(OptRow row,string name) { return row != null && Logical(row).OfType<Border>().Any(b => NameOf(b) == name && b.IsEnabled); }
    static bool RowSays(OptRow row,string words) { return row != null && Logical(row).OfType<TextBlock>().Any(t => t.Text == words); }
    bool RowClock(OptRow row) { return row != null && ((Panel)row.Head).Children.OfType<TextBlock>().Any(t => (t.ToolTip as string) == T("whenNext")); }
    bool RowTagged(OptRow row) {
        string next = T("whenNext").ToUpper(locale.Culture);
        return row != null && ((Panel)row.Head).Children.OfType<Border>().Any(b => b.Child is TextBlock && ((TextBlock)b.Child).Text == next && b.Visibility == Visibility.Visible);
    }

    internal static void Set42WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("set42Window: " + what); };
        var styles = new[]{"auto","xbox","playstation","keyboard"};
        need(PromptStyles.SequenceEqual(styles),"the prompts' styles " + String.Join(",",PromptStyles) + ", F10's " + String.Join(",",styles));
        var variables = PerformanceVariables.Values.ToList();
        var kept = variables.Concat(new[]{"KELVAROQ_SIMPLE_BACKGROUND","KELVAROQ_OVERLAY_ADAPTER",LowLatency.OneRowSwitch}).ToDictionary(v => v,v => Environment.GetEnvironmentVariable(v));
        int rows = 0;
        try {
            foreach (string v in kept.Keys) Environment.SetEnvironmentVariable(v,null);
            foreach (string code in new[]{"en","fr"}) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                need(shell.locale.Code == code,code + ": the window in its language");
                Action<int,GraphicsSettings> build = (page,g) => {
                    shell.hardware = Hardware.Sample(); shell.demoCapabilities = null;
                    if (g != null) shell.demoGraphics = g;
                    shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = page;
                    shell.lastPageFailure = null;
                    shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + " " + page + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
                };

                string prompts = shell.M("menu.prompts");
                shell.demoMouse = "[prompts]\nstyle = \"keyboard\"\n";
                build(5,GraphicsSettings.Defaults());
                var options = ChoicesOf(RowNamed(shell,prompts));
                need(options.Select(ChoiceWords).SequenceEqual(styles.Select(s => shell.M("menu.prompts." + s))),code + ": the prompts' choices (" + String.Join(" | ",options.Select(ChoiceWords)) + ")");
                need(options.Count == 4 && options[3].IsChecked == true,code + ": the keyboard's picked from the file");
                foreach (int at in new[]{1,3,0,2,3}) {
                    ChoicesOf(RowNamed(shell,prompts))[at].IsChecked = true;
                    need(GameMenu.SectionField(shell.demoMouse,"prompts","style") == styles[at] && ChoicesOf(RowNamed(shell,prompts))[at].IsChecked == true,
                        code + ": " + styles[at] + " written and read back (" + GameMenu.SectionField(shell.demoMouse,"prompts","style") + ")");
                }

                build(3,GraphicsSettings.Defaults());
                var card = Logical(shell.sectionHost).OfType<StackPanel>().FirstOrDefault(sp => sp.Children.OfType<FrameworkElement>().Any(e => (e.Tag as string) == RowTag
                    && NameOf(e) == shell.M(PerformanceLabels["process_priority"])));
                need(card != null,code + ": the group in Game quality's card");
                var order = card.Children.OfType<FrameworkElement>().Where(e => (e.Tag as string) == RowTag || (e.Tag as string) == KickerTag)
                    .Select(e => (e.Tag as string) == KickerTag ? "#" + ((TextBlock)e).Text : NameOf(e)).ToList();
                var wanted = new[]{"#" + shell.T("performanceGroup").ToUpper(shell.locale.Culture)}.Concat(PerformanceKeys.Select(k => shell.M(PerformanceLabels[k]))).ToList();
                int first = order.IndexOf(wanted[0]);
                need(first > 0 && order.Skip(first).Take(wanted.Count).SequenceEqual(wanted),code + ": the intertitle then the five rows (" + String.Join(" | ",order) + ")");
                foreach (string key in PerformanceKeys) {
                    string name = shell.M(PerformanceLabels[key]);
                    var row = RowNamed(shell,name);
                    need(RowSays(row,shell.M(PerformanceLabels[key] + ".help")),code + " " + key + ": F10's line");
                    need(shell.RowClock(row) == (key != "process_priority"),code + " " + key + ": " + (key == "process_priority" ? "live, no clock" : "the next start's clock"));
                    if (key == "keep_awake") {
                        var sw = Logical(row).OfType<CheckBox>().Single();
                        need(sw.IsChecked == true && sw.IsEnabled,code + ": the screen kept on by default");
                        continue;
                    }
                    var words = shell.PerformanceChoices(key);
                    var picks = ChoicesOf(row);
                    need(picks.Select(ChoiceWords).SequenceEqual(words) && picks[0].IsChecked == true && RowOpen(row,name),code + " " + key + ": its choices, the default picked ("
                        + String.Join(" | ",picks.Select(ChoiceWords)) + ")");
                    rows++;
                }
                need(shell.PerformanceChoices("efficient_cores")[2] == shell.M("off") && shell.PerformanceChoices("pipeline_workers")[0] == shell.M("menu.pipeline_workers.auto")
                    && shell.PerformanceChoices("pipeline_workers").Skip(1).SequenceEqual(new[]{"1","2","4"}),code + ": F10's words for none and automatic");
                Action<string,int> pick = (key,i) => {
                    var row = RowNamed(shell,shell.M(PerformanceLabels[key]));
                    if (key == "keep_awake") {
                        var sw = Logical(row).OfType<CheckBox>().Single();
                        sw.IsChecked = i == 1; sw.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                    } else ChoicesOf(row)[i].IsChecked = true;
                };
                pick("process_priority",1); pick("cpu_placement",1); pick("efficient_cores",2); pick("pipeline_workers",3); pick("keep_awake",0);
                var g1 = shell.demoGraphics;
                need(g1.Field("process_priority") as string == "above_normal" && g1.Field("cpu_placement") as string == "title" && g1.Field("efficient_cores") as string == "off"
                    && g1.Field("pipeline_workers") is int && (int)g1.Field("pipeline_workers") == 4 && Equals(g1.Field("keep_awake"),false),
                    code + ": the choices in their forms (" + String.Join(",",PerformanceKeys.Select(k => Files.Json.Serialize(g1.Field(k)))) + ")");
                foreach (string key in PerformanceKeys)
                    need(PerformanceIndex(shell.demoGraphics,key) == (key == "process_priority" ? 1 : key == "cpu_placement" ? 1 : key == "efficient_cores" ? 2 : key == "pipeline_workers" ? 3 : 0)
                        && (key == "keep_awake" ? Logical(RowNamed(shell,shell.M(PerformanceLabels[key]))).OfType<CheckBox>().Single().IsChecked == false
                            : ChoicesOf(RowNamed(shell,shell.M(PerformanceLabels[key])))[PerformanceIndex(shell.demoGraphics,key)].IsChecked == true),code + " " + key + ": shown as chosen");
                pick("process_priority",0); pick("cpu_placement",0); pick("efficient_cores",0); pick("pipeline_workers",0); pick("keep_awake",1);
                need(PerformanceKeys.All(k => shell.demoGraphics.Field(k) == null),code + ": the defaults, no key");
                build(3,GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"process_priority\":\"above_normal\",\"cpu_placement\":\"free\","
                    + "\"efficient_cores\":\"all\",\"pipeline_workers\":2,\"keep_awake\":false}"));
                need(ChoicesOf(RowNamed(shell,shell.M("menu.priority")))[1].IsChecked == true && ChoicesOf(RowNamed(shell,shell.M("menu.cores")))[2].IsChecked == true
                    && ChoicesOf(RowNamed(shell,shell.M("menu.ecores")))[1].IsChecked == true && ChoicesOf(RowNamed(shell,shell.M("menu.pipeline_workers")))[2].IsChecked == true
                    && Logical(RowNamed(shell,shell.M("menu.keep_awake"))).OfType<CheckBox>().Single().IsChecked == false,code + ": the file's values picked");
                try {
                    var imposed = new Dictionary<string,string> { {"KELVAROQ_PROCESS_PRIORITY","above_normal"}, {"KELVAROQ_CORES","title"}, {"KELVAROQ_ECORE_BACKGROUND","off"},
                        {"KELVAROQ_PIPELINE_WORKERS","1"}, {"KELVAROQ_KEEP_AWAKE","0"} };
                    foreach (var pair in imposed) {
                        foreach (string v in variables) Environment.SetEnvironmentVariable(v,v == pair.Key ? pair.Value : null);
                        build(3,null);
                        foreach (string key in PerformanceKeys) {
                            string name = shell.M(PerformanceLabels[key]);
                            var row = RowNamed(shell,name);
                            bool locked = PerformanceVariables[key] == pair.Key;
                            bool open = key == "keep_awake" ? Logical(row).OfType<CheckBox>().Single().IsEnabled : RowOpen(row,name);
                            need(open == !locked && RowSays(row,GameMenu.Format(shell.M("menu.status.forced"),PerformanceVariables[key])) == locked,
                                code + " " + pair.Key + ": " + key + (locked ? " locked with the variable named" : " free"));
                        }
                    }
                } finally { foreach (string v in variables) Environment.SetEnvironmentVariable(v,null); }

                var wide = GraphicsSettings.Defaults(); wide.SetDisplay("shape","16:9");
                build(0,wide);
                string fillName = shell.M("panel.aspect");
                var fills = ChoicesOf(RowNamed(shell,fillName));
                need(fills.Select(ChoiceWords).SequenceEqual(Enumerable.Range(0,4).Select(i => shell.M("panel.aspects." + i))) && fills[0].IsChecked == true,
                    code + ": the fill's four choices (" + String.Join(" | ",fills.Select(ChoiceWords)) + ")");
                fills[3].IsChecked = true;
                need(shell.demoGraphics.DisplayValue("aspect") as string == "screen" && ChoicesOf(RowNamed(shell,fillName))[3].IsChecked == true,code + ": the screen's shape written and read back");
                ChoicesOf(RowNamed(shell,fillName))[1].IsChecked = true;
                need(shell.demoGraphics.DisplayValue("aspect") as string == "pillarbox",code + ": black bars written");

                var full = GraphicsSettings.FromText("{\"format\":\"kelvaroq-graphics\",\"version\":1,\"display\":{\"mode\":\"fullscreen\"}}");
                build(0,full);
                string modeName = shell.M("panel.display");
                var modes = ChoicesOf(RowNamed(shell,modeName));
                need(modes.Select(ChoiceWords).SequenceEqual(new[]{shell.T("modeBorderless"),shell.T("modeWindowed")}) && modes[0].IsChecked == true,
                    code + ": two modes, fullscreen shown as the borderless window (" + String.Join(" | ",modes.Select(ChoiceWords)) + ")");
                need(shell.demoGraphics == full && full.DisplayValue("mode") as string == "fullscreen",code + ": fullscreen not written by the page");
                modes[1].IsChecked = true;
                need(shell.demoGraphics.DisplayValue("mode") as string == "windowed",code + ": windowed written");
                ChoicesOf(RowNamed(shell,modeName))[0].IsChecked = true;
                need(shell.demoGraphics.DisplayValue("mode") as string == "borderless",code + ": borderless written");

                shell.demoOpacity = 88;
                shell.advancedOpen.Add(4);
                build(4,GraphicsSettings.Defaults());
                var opacity = RowNamed(shell,shell.M("panel.opacity"));
                var slider = opacity == null ? null : Logical(opacity).OfType<Slider>().Single();
                need(slider != null && slider.TickFrequency == 5 && slider.SmallChange == 5 && slider.LargeChange == 10 && slider.IsSnapToTickEnabled && slider.Value == 88,
                    code + ": the opacity by steps of 5, the file's 88 shown");
                slider.Value = 47;
                Pump(() => shell.demoOpacity == 45,3000);
                need(shell.demoOpacity == 45,code + ": 47 written on its step, 45 (" + shell.demoOpacity + ")");
                shell.advancedOpen.Clear();

                Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch,"0");
                string reflexName = GameMenu.Label(Setting("reflex"),code,false);
                foreach (var gpu in new Dictionary<string,int> { {"AMD Radeon RX 9070 XT",0x1002}, {"Intel Arc B580",0x8086}, {"NVIDIA GeForce RTX 4070",0x10de} }) {
                    var g = GraphicsSettings.Defaults(); g.Upscaler = gpu.Value == 0x10de ? "dlss" : "fsr"; g.FrameGeneration = "off"; g.Reflex = "on";
                    shell.demoGraphics = g;
                    shell.hardware = Hardware.Sample();
                    shell.hardware.gpus[0].name = gpu.Key; shell.hardware.gpus[0].vendor = gpu.Value; shell.hardware.gpus[0].device = null;
                    shell.demoCapabilities = null; shell.current = p.library[0]; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 1;
                    shell.lastPageFailure = null; shell.RenderPage(false);
                    need(shell.lastPageFailure == null,code + " " + gpu.Key + ": the page built");
                    var row = RowNamed(shell,reflexName);
                    var levels = ChoicesOf(row);
                    bool nvidia = gpu.Value == 0x10de;
                    need(row != null && levels.Count == 3,code + " " + gpu.Key + ": Reflex's row");
                    need(RowOpen(row,reflexName) == nvidia && levels[nvidia ? 1 : 0].IsChecked == true,code + " " + gpu.Key + (nvidia ? ": the file's On, free" : ": locked at Off, never a choice"));
                    need(nvidia || RowSays(row,shell.Capital(shell.M("panel.not_nvidia"))),code + " " + gpu.Key + ": its reason under it");
                }
                Environment.SetEnvironmentVariable(LowLatency.OneRowSwitch,null);
            }
        } finally { foreach (var pair in kept) Environment.SetEnvironmentVariable(pair.Key,pair.Value); }
        Console.WriteLine("set42Window: the prompts' four styles (the keyboard's), Game quality's Performance group (" + rows / 2 + " rows of choices and the screen's switch, F10's"
            + " words, clocks, forms, defaults as no key, each variable's lock), the fill's four (screen), two display modes with fullscreen as borderless, the opacity by 5,"
            + " Reflex locked with its reason off NVIDIA; English and French");
    }

    internal static void Set42SyncChecks(string root,string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("set42Sync: " + what); };
        Func<string,string> titleIn = name => {
            string folder = Path.Combine(root,"set42-" + name); Directory.CreateDirectory(folder);
            File.WriteAllText(Path.Combine(folder,"MicrosoftGame.config"),
                "<Game><ExecutableList><Executable Name='" + name + ".exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            File.WriteAllText(Path.Combine(folder,name + ".exe"),"a stand-in, not a title");
            return Path.Combine(folder,name + ".exe");
        };
        var p = new Preferences { onboarded = true, language = "en" };
        var shell = ShellIn(home,p);
        var game = shell.AddGame(titleIn("title"));
        var other = shell.AddGame(titleIn("other"));
        string gameHome = shell.TitleHome(game), otherHome = shell.TitleHome(other);
        string path = GraphicsSettings.PathIn(gameHome), overlay = OverlayKey.PathIn(gameHome);
        var homes = new[]{home,gameHome,otherHome};
        need(game != other && homes.All(h => File.Exists(GraphicsSettings.PathIn(h))) && homes.All(h => GraphicsSettings.LanguageIn(h) == "en"),"three settings files, in English");
        Action<string> built = what => need(shell.lastPageFailure == null,what + ": the page built" + (shell.lastPageFailure == null ? "" : " (" + shell.lastPageFailure.Message + ")"));
        Action<Action<Dictionary<string,object>>> f10 = change => {
            var fields = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
            change(fields); fields["updated_by"] = "overlay";
            Files.WriteAtomic(path,Files.Json.Serialize(fields));
        };
        shell.current = game; shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 3;
        shell.lastPageFailure = null; shell.RenderPage(false);
        built("Game quality");
        shell.SharedChanged();

        f10(fields => fields["language"] = "fr");
        string f10Text = File.ReadAllText(path); DateTime f10Time = File.GetLastWriteTimeUtc(path);
        shell.SharedChanged();
        need(shell.prefs.language == "fr" && shell.locale.Code == "fr","F10's French taken by the window (" + shell.prefs.language + ")");
        need(GraphicsSettings.LanguageIn(home) == "fr" && GraphicsSettings.LanguageIn(otherHome) == "fr","written into the launcher's and the other game's settings ("
            + String.Join(",",homes.Select(h => GraphicsSettings.LanguageIn(h))) + ")");
        need(File.ReadAllText(path) == f10Text && File.GetLastWriteTimeUtc(path) == f10Time,"F10's file not written again");
        var texts = homes.Select(h => File.ReadAllText(GraphicsSettings.PathIn(h))).ToList();
        var times = homes.Select(h => File.GetLastWriteTimeUtc(GraphicsSettings.PathIn(h))).ToList();
        shell.SharedChanged(); shell.SharedChanged();
        need(homes.Select(h => File.ReadAllText(GraphicsSettings.PathIn(h))).SequenceEqual(texts) && homes.Select(h => File.GetLastWriteTimeUtc(GraphicsSettings.PathIn(h))).SequenceEqual(times),
            "read again: nothing written (no loop)");

        shell.page = "details"; shell.detailsTab = "settings"; shell.gamePage = 3; shell.current = game;
        shell.playing = true; shell.playGame = game;
        shell.TakeLaunched(gameHome);
        shell.lastPageFailure = null; shell.RenderPage(false);
        built("Game quality during the game");
        string cores = shell.M("menu.cores"), priority = shell.M("menu.priority"), ecores = shell.M("menu.ecores"), dlc = shell.M("menu.dlc.all"), workers = shell.M("menu.pipeline_workers");
        need(RowNamed(shell,cores) != null && RowNamed(shell,dlc) != null,"the rows of the game's page");
        need(!shell.RowTagged(RowNamed(shell,cores)) && !shell.RowTagged(RowNamed(shell,priority)) && !shell.RowTagged(RowNamed(shell,dlc)),"the game started: no tag");
        f10(fields => { fields["cpu_placement"] = "free"; fields["process_priority"] = "above_normal"; });
        string pad = File.Exists(overlay) ? File.ReadAllText(overlay) : null;
        Files.WriteAtomic(overlay,GameMenu.WithSectionField(pad,"dlc","enabled","false"));
        shell.SharedChanged();
        built("read again during the game");
        need(shell.RowTagged(RowNamed(shell,cores)) && shell.RowTagged(RowNamed(shell,dlc)),"F10's cores and add-ons: Next launch");
        need(!shell.RowTagged(RowNamed(shell,priority)) && !shell.RowTagged(RowNamed(shell,ecores)),"the priority (now) and the efficient cores (unchanged): no tag");
        need(ChoicesOf(RowNamed(shell,cores))[2].IsChecked == true,"F10's choice shown");
        f10(fields => fields["cpu_placement"] = "fast");
        shell.SharedChanged();
        need(!shell.RowTagged(RowNamed(shell,cores)) && shell.RowTagged(RowNamed(shell,dlc)),"the cores back to the start's: no tag; the add-ons' stays");
        ChoicesOf(RowNamed(shell,workers))[1].IsChecked = true;
        need(shell.RowTagged(RowNamed(shell,workers)) && GraphicsSettings.LoadFile(path).PipelineWorkers == 1,"a change made here during the game: tagged");
        shell.playing = false; shell.playGame = null; shell.ClearPendingNext(); shell.RefreshSection();
        need(!shell.RowTagged(RowNamed(shell,dlc)) && !shell.RowTagged(RowNamed(shell,workers)) && shell.launchedNext == null,"the game over: no tag");

        ChoicesOf(RowNamed(shell,cores))[1].IsChecked = true;
        ChoicesOf(RowNamed(shell,ecores))[2].IsChecked = true;
        var sw = Logical(RowNamed(shell,shell.M("menu.keep_awake"))).OfType<CheckBox>().Single();
        sw.IsChecked = false; sw.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
        var disk = Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(path));
        need(disk.Get("cpu_placement") as string == "title" && disk.Get("efficient_cores") as string == "off" && disk.Get("pipeline_workers") is int && (int)disk["pipeline_workers"] == 1
            && Equals(disk.Get("keep_awake"),false) && disk.Get("process_priority") as string == "above_normal" && disk.Get("language") as string == "fr",
            "the game's file: the rows' forms, F10's priority and language kept (" + File.ReadAllText(path) + ")");
        Console.WriteLine("set42Sync: F10's language taken and written into every game's settings without a loop; during a game F10's changes of the next start tagged"
            + " Next launch (the processor's cores, the add-ons), not the live priority, untagged once back, cleared at the game's end; the rows on the real file");
    }
}
}
