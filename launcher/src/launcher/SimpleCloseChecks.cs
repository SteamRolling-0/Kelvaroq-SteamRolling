using System;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void SimpleCloseChecks(string home) {
        UiContext();
        const string flag = "KELVAROQ_F9_SIMPLE_CLOSE";
        string before = Environment.GetEnvironmentVariable(flag);
        bool motion = Motion.Still;
        try {
            Motion.Still = true;
            Environment.SetEnvironmentVariable(flag,null);
            RequireSimpleClose(OverlayKey.SimpleCloseEnabled,"choice visible by default");
            SimpleCloseFile(home);
            foreach (string code in Locale.Codes) {
                var prefs = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,prefs,true);
                shell.hardware = Hardware.Sample();
                shell.current = prefs.library[0];
                shell.page = "details";
                shell.detailsTab = "settings";
                shell.gamePage = 4;
                shell.demoCycle = 0x71;
                string label = shell.M("panel.simple_close");
                foreach (string key in new[]{"panel.simple_close","panel.help.simple_close","panel.help.direct_cycle"})
                    RequireSimpleClose(!String.IsNullOrWhiteSpace(shell.M(key)) && shell.M(key) != key,code + " " + key);
                Func<CheckBox> choice = () => Logical(shell.stage).OfType<CheckBox>().SingleOrDefault(c => NameOf(c) == label);
                Action draw = () => {
                    shell.RenderPage(false);
                    RequireSimpleClose(shell.lastPageFailure == null,code + " panel page");
                };
                Environment.SetEnvironmentVariable(flag,null);
                draw();
                var toggle = choice();
                RequireSimpleClose(toggle != null && toggle.IsChecked == false,code + " unchecked");
                toggle.IsChecked = true;
                toggle.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent));
                RequireSimpleClose(shell.demoSimpleClose && choice().IsChecked == true,code + " click");
                RequireSimpleClose(LogicalTexts(shell.stage).Contains(shell.M("panel.help.direct_cycle"))
                    && LogicalTexts(shell.stage).Contains("F2"),code + " direct hint and binding");
                shell.demoView = "advanced";
                draw();
                RequireSimpleClose(choice().IsChecked == true && LogicalTexts(shell.stage).Contains(shell.M("panel.help.cycle_key")),
                    code + " advanced first");
                shell.demoView = "simple";
                Environment.SetEnvironmentVariable(flag,"0");
                draw();
                RequireSimpleClose(choice() == null && LogicalTexts(shell.stage).Contains(shell.M("panel.help.cycle_key")),
                    code + " rollback");
            }
        } finally {
            Motion.Still = motion;
            Environment.SetEnvironmentVariable(flag,before);
        }
        Console.WriteLine("simpleClose: profile round trip, binding, switch and " + Locale.Codes.Length + " languages OK");
    }

    static void RequireSimpleClose(bool ok,string what) {
        if (!ok) throw new InvalidOperationException("simpleClose: " + what);
    }

    static void SimpleCloseFile(string home) {
        string path = OverlayKey.PathIn(home);
        foreach (string value in new[]{"false","invalid","1","\"true\""}) {
            File.WriteAllText(path,"[overlay]\nsimple_close = " + value + "\n");
            RequireSimpleClose(!OverlayKey.SimpleClose(home),"expected off for " + value);
        }
        File.WriteAllText(path,"[window]\nsimple_close = true\n");
        RequireSimpleClose(!OverlayKey.SimpleClose(home),"missing field");
        const string f10 = "[overlay]\nsimple_close = true\nview = \"simple\"\ncycle_key = \"F2\"\nkey = \"Insert\"\n"
            + "opacity = 55\nsimple_background = false\nfuture = 9\n[mouse]\nenabled = false\n[window]\nx = 42\n";
        File.WriteAllText(path,f10);
        RequireSimpleClose(OverlayKey.SimpleClose(home) && OverlayKey.LoadCycle(home) == 0x71
            && OverlayKey.Load(home) == OverlayKey.Insert,"read F10");
        OverlayKey.SetField(home,"view","\"advanced\"");
        RequireSimpleClose(OverlayKey.SimpleClose(home),"preference lost after view write");
        OverlayKey.SetField(home,"view","\"simple\"");
        OverlayKey.SetField(home,"simple_close","false");
        string returned = File.ReadAllText(path);
        RequireSimpleClose(!OverlayKey.SimpleClose(home) && returned == f10.Replace("simple_close = true","simple_close = false"),
            "launcher write changed another field");
        Console.WriteLine("F10 " + Convert.ToBase64String(Encoding.UTF8.GetBytes(f10)));
        Console.WriteLine("LAUNCHER " + Convert.ToBase64String(Encoding.UTF8.GetBytes(returned)));
        OverlayKey.SetField(home,"simple_close","true");
        Environment.SetEnvironmentVariable("KELVAROQ_F9_SIMPLE_CLOSE","0");
        RequireSimpleClose(!OverlayKey.SimpleClose(home),"disabled read");
        OverlayKey.SaveCycle(home,0x72);
        RequireSimpleClose(File.ReadAllText(path) == f10.Replace("F2","F3"),"disabled write");
        Environment.SetEnvironmentVariable("KELVAROQ_F9_SIMPLE_CLOSE","1");
        RequireSimpleClose(OverlayKey.SimpleClose(home),"restore");
    }
}
}
