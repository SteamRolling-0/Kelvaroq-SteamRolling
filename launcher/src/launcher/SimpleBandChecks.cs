// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void RequireBand(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("simpleBand: " + detail);
    }

    internal static void SimpleBandChecks(string home) {
        const string flag = "KELVAROQ_F9_BAND";
        string saved = Environment.GetEnvironmentVariable(flag);
        try {
            Environment.SetEnvironmentVariable(flag,null);
            RequireBand(GameMenu.BandEnabled,"choice visible by default");
            BandFileChecks(Path.Combine(home,"band"));
            IndependentPanelChoices(Path.Combine(home,"panel"));
            UiContext();
            Motion.Still = true;
            foreach (string code in Locale.Codes) {
                var menu = GameMenu.Texts(code);
                foreach (string key in new[]{"panel.simple_top_center","panel.help.simple_top_center"})
                    RequireBand(menu.ContainsKey(key) && !String.IsNullOrWhiteSpace(menu[key]),key + " in " + code);
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                shell.hardware = Hardware.Sample();
                shell.current = p.library[0];
                shell.page = "details";
                shell.detailsTab = "settings";
                shell.gamePage = 4;
                Func<CheckBox> control = () => {
                    shell.RenderPage(false);
                    RequireBand(shell.lastPageFailure == null,"panel page in " + code);
                    return Logical(shell.stage).OfType<CheckBox>().SingleOrDefault(c => NameOf(c) == menu["panel.simple_top_center"]);
                };
                Environment.SetEnvironmentVariable(flag,null);
                var check = control();
                RequireBand(check != null && check.IsChecked == false,"default in " + code);
                check.IsChecked = true;
                check.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                RequireBand(control().IsChecked == true && shell.demoCorner == "top-left","preview in " + code);
                Environment.SetEnvironmentVariable(flag,"0");
                RequireBand(control() == null,"hidden in " + code);
                Environment.SetEnvironmentVariable(flag,"1");
                RequireBand(control().IsChecked == true,"preview restored in " + code);
            }
            Console.WriteLine("simpleBand: profile, switch and " + Locale.Codes.Length + " languages OK");
        } finally { Environment.SetEnvironmentVariable(flag,saved); }
    }

    static void IndependentPanelChoices(string home) {
        const string flag = "KELVAROQ_F9_SIMPLE_CLOSE";
        string saved = Environment.GetEnvironmentVariable(flag);
        try {
            Environment.SetEnvironmentVariable(flag,"1");
            Files.WriteAtomic(OverlayKey.PathIn(home),"[overlay]\nsimple_background = false\nsimple_close = true\nsimple_top_center = false\n");
            RequireBand(OverlayKey.SimpleClose(home) && !GameMenu.SimpleTopCenter(home),"close without band");
            OverlayKey.SetField(home,"simple_top_center","true");
            OverlayKey.SetField(home,"simple_close","false");
            RequireBand(!OverlayKey.SimpleClose(home) && GameMenu.SimpleTopCenter(home),"band without close");
            RequireBand(OverlayKey.Field(home,"simple_background") == "false","independent background");
        } finally { Environment.SetEnvironmentVariable(flag,saved); }
    }

    static void BandFileChecks(string home) {
        string path = OverlayKey.PathIn(home);
        const string key = "simple_top_center";
        const string fields = "corner = \"bottom-right\"\nbench_position = \"bottom-center\"\nbench_size = \"full\"\n"
            + "view = \"simple\"\ncycle_key = \"F2\"\nkey = \"Insert\"\nopacity = 55\nscale = 125\n"
            + "simple_close = true\nsimple_background = false\nfuture = 9\n[mouse]\nenabled = false\n[window]\nx = 42\n";
        RequireBand(!GameMenu.SimpleTopCenter(home),"absent file");
        Files.WriteAtomic(path,"[overlay]\n" + fields);
        RequireBand(!GameMenu.SimpleTopCenter(home),"absent field");
        foreach (string value in new[]{"false","invalid","1","\"true\""}) {
            OverlayKey.SetField(home,key,value);
            RequireBand(!GameMenu.SimpleTopCenter(home),"invalid or off");
        }
        Files.WriteAtomic(path,"[overlay]\nsimple_top_center = true\n" + fields);
        RequireBand(GameMenu.SimpleTopCenter(home),"F10 profile");
        Console.WriteLine("F10 " + Convert.ToBase64String(File.ReadAllBytes(path)));
        OverlayKey.SetField(home,"corner","\"top-right\"");
        RequireBand(GameMenu.SimpleTopCenter(home),"preference lost after corner write");
        string moved = fields.Replace("bottom-right","top-right");
        RequireBand(File.ReadAllText(path) == "[overlay]\nsimple_top_center = true\n" + moved,"other fields after corner write");
        Environment.SetEnvironmentVariable("KELVAROQ_F9_BAND","0");
        OverlayKey.SetField(home,"opacity","55");
        RequireBand(!GameMenu.SimpleTopCenter(home) && OverlayKey.Field(home,key) == "true","disabled");
        Environment.SetEnvironmentVariable("KELVAROQ_F9_BAND","1");
        RequireBand(GameMenu.SimpleTopCenter(home) && OverlayKey.LoadCycle(home) == 0x71 && OverlayKey.Load(home) == OverlayKey.Insert,"bindings");
        OverlayKey.SetField(home,key,"false");
        RequireBand(!GameMenu.SimpleTopCenter(home) && File.ReadAllText(path) == "[overlay]\nsimple_top_center = false\n" + moved,"back to corner");
        Console.WriteLine("LAUNCHER " + Convert.ToBase64String(File.ReadAllBytes(path)));
    }
}
}
