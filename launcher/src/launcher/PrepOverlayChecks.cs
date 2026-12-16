// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void CheckPrepOverlay(bool condition,string detail) {
        if (!condition) throw new InvalidOperationException("prepOverlay: " + detail);
    }

    internal static void PrepOverlayChecks(string home) {
        string saved = Environment.GetEnvironmentVariable(PrepOverlay.Variable);
        try {
            Environment.SetEnvironmentVariable(PrepOverlay.Variable,null);
            string folder = Path.Combine(home,"overlay");
            CheckPrepOverlay(PrepOverlay.Read(folder) == 0,"default badge");
            const string tail = "shader_badge = false\nfuture = 9\n[window]\nprep_overlay = \"fullscreen\"\n";
            string path = OverlayKey.PathIn(folder);
            Files.WriteAtomic(path,"[overlay]\n" + tail);
            CheckPrepOverlay(PrepOverlay.Read(folder) == 0,"other section");
            foreach (string value in new[]{"\"pause\"","\"Fullscreen\"","fullscreen","\"fullscreen","0",""}) {
                OverlayKey.SetField(folder,PrepOverlay.Field,value);
                CheckPrepOverlay(PrepOverlay.Read(folder) == 0,"invalid mode");
            }
            foreach (int i in new[]{1,0}) {
                OverlayKey.SetField(folder,PrepOverlay.Field,PrepOverlay.Value(i));
                string expected = i == 1 ? "\"fullscreen\"" : "\"badge\"";
                CheckPrepOverlay(PrepOverlay.Read(folder) == i,"round trip");
                CheckPrepOverlay(File.ReadAllText(path) == "[overlay]\nprep_overlay = " + expected + "\n" + tail,"profile");
            }
            Console.WriteLine("prep-file " + Convert.ToBase64String(File.ReadAllBytes(path)));
            bool refused = false;
            try { PrepOverlay.Value(2); } catch (ArgumentOutOfRangeException) { refused = true; }
            CheckPrepOverlay(refused,"invalid index");
            UiContext();
            Motion.Still = true;
            foreach (string code in Locale.Codes) {
                var menu = GameMenu.Texts(code);
                foreach (string key in new[]{"panel.prep_overlay","panel.prep_overlay.badge","panel.prep_overlay.fullscreen","panel.help.prep_overlay"})
                    CheckPrepOverlay(menu.ContainsKey(key) && !String.IsNullOrWhiteSpace(menu[key]),key + " in " + code);
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                shell.hardware = Hardware.Sample();
                shell.current = p.library[0];
                shell.page = "details";
                shell.detailsTab = "settings";
                shell.gamePage = 4;
                Func<string,int,bool,RadioButton[]> controls = (mode,choice,locked) => {
                    Environment.SetEnvironmentVariable(PrepOverlay.Variable,mode);
                    shell.RenderPage(false);
                    CheckPrepOverlay(shell.lastPageFailure == null,"panel " + code);
                    var row = Logical(shell.stage).OfType<OptRow>().Single(r => NameOf(r) == menu["panel.prep_overlay"]);
                    var buttons = Logical(row).OfType<RadioButton>().ToArray();
                    CheckPrepOverlay(buttons.Length == 2 && buttons[choice].IsChecked == true,"choice " + code);
                    CheckPrepOverlay(buttons.All(b => b.IsEnabled != locked),"lock " + code);
                    return buttons;
                };
                controls(null,0,false)[1].IsChecked = true;
                controls("badge",0,true);
                controls("pause",1,false)[0].IsChecked = true;
                controls(" fullscreen ",1,true);
                controls(null,0,false);
            }
            Console.WriteLine("prepOverlay OK");
        } finally { Environment.SetEnvironmentVariable(PrepOverlay.Variable,saved); }
    }
}
}
