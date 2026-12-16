// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static bool VideoContractMatches(string sha, Dictionary<string,object> keys) {
        const string videoSha = "bfba6ae8f2f422a7cf512103cf5cc83fbb2bed4ac3d42978f76e3b9c5dbce825";
        var budget = (Dictionary<string,object>)keys["vram_limit_mb"];
        return (sha == videoSha || sha == HdrContractSha)
            && (string)budget.Get("wide_switch") == "KELVAROQ_VRAM_WIDE_LIMITS";
    }

    internal static void VideoBudgetChecks(string root,string home,Preferences prefs) {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("vramWide: " + what); };
        const string key = "KELVAROQ_VRAM_WIDE_LIMITS";
        string before = Environment.GetEnvironmentVariable(key);
        try {
            Environment.SetEnvironmentVariable(key,null);
            need(VideoBudget.Wide,"default");
            foreach (int gib in new[]{8,12,16,20,24,32}) {
                int[] list = VideoBudget.Steps(gib * 1024);
                var expected = new[]{0}.Concat(Enumerable.Range(4,gib - 3).Where(n => n <= 16 || n % 2 == 0).Select(n => n * 1024));
                need(list.SequenceEqual(expected),"steps " + gib);
                need(list.All(n => VideoBudget.Accepts(n)),"profile " + gib);
            }
            var gpu = new Gpu { vram = (24L << 30) - 1, budget = 18L << 30 };
            need(VideoBudget.Capacity(gpu) == 24575 && VideoBudget.Steps(VideoBudget.Capacity(gpu)).Last() == 22528,"dedicated bytes");
            need(VideoBudget.Steps(VideoBudget.Capacity(null)).SequenceEqual(new[]{0}),"unknown card");
            int value;
            foreach (string bad in new[]{null,"","  ","0","2047","24577","20 GiB","2.5","2048.0","-2048","+2048","2 048","4294967296"})
                need(!VideoBudget.TryMib(bad,24576,out value),"refuse " + bad);
            need(!VideoBudget.TryMib("2048",0,out value) && !VideoBudget.TryMib("2048",2047,out value),"small card");
            foreach (int mib in new[]{2048,2049,20480,21017,24576}) {
                need(VideoBudget.TryMib(" " + mib + " ",24576,out value) && value == mib,"input " + mib);
                var g = GraphicsSettings.Defaults();
                g.VramLimit = mib;
                string dir = Path.Combine(root,"video-" + mib);
                Directory.CreateDirectory(dir);
                g.Save(dir,"launcher");
                var loaded = GraphicsSettings.Load(dir);
                need(loaded.VramLimit == mib && !loaded.Refused.Contains("vram_limit_mb"),"title " + mib);
                need(Presets.Refused(new Dictionary<string,object> { {"vram_limit_mb",mib} }) == null,"preset " + mib);
                prefs.cardBudget = mib;
                prefs.Write(home);
                need(Preferences.Load(home).cardBudget == mib,"global " + mib);
                if (mib == 20480)
                    Console.WriteLine("video-file " + Convert.ToBase64String(File.ReadAllBytes(GraphicsSettings.PathIn(dir))));
            }
            foreach (object bad in new object[]{-1,2047,"8192",2048.5,2147483648L}) {
                var g = GraphicsSettings.Defaults();
                g.SetField("vram_limit_mb",bad);
                need(g.VramLimit == 0 && Presets.Refused(new Dictionary<string,object> { {"vram_limit_mb",bad} }) != null,"invalid profile");
            }
            need(AdapterSettings.Limit(20480,8192) == 20480 && AdapterSettings.Limit(0,8192) == 8192,"priority");
            UiContext();
            Motion.Still = true;
            foreach (string code in Locale.Codes) {
                var p = new Preferences { onboarded = true, language = code };
                var shell = new Shell(home,p,true);
                shell.hardware = Hardware.Sample();
                shell.hardware.gpus[0].vram = 24L << 30;
                var panel = new StackPanel();
                int saved = 0;
                shell.VideoBudgetRow(panel,"VRAM","next",null,0,true,mib => saved = mib);
                var field = LogicalAll<TextBox>(panel).Single();
                var button = LogicalAll<Button>(panel).Single();
                need(shell.locale.Code == code,code + " language");
                string message = shell.T("cardBudgetRange","24576");
                need(message.Contains("24576") && message.Contains("2048"),code + " translation");
                field.Text = "24577";
                button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                need(saved == 0 && LogicalAll<TextBlock>(panel).Any(t => t.Text == message && t.Visibility == Visibility.Visible),code + " refusal");
                field.Text = "21017";
                button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                need(saved == 21017,code + " exact");
                var picker = LogicalAll<ComboBox>(panel).Single();
                picker.SelectedIndex = picker.Items.IndexOf(shell.BudgetText(20480));
                need(saved == 20480,code + " step");
                picker.SelectedIndex = 0;
                need(saved == 0,code + " automatic");
                p.cardBudget = 20480;
                var title = new StackPanel();
                shell.VideoLimitRow(title,GraphicsSettings.Defaults(),true);
                var locked = LogicalAll<ComboBox>(title).Single();
                need(!locked.IsEnabled && (string)locked.SelectedItem == shell.BudgetText(20480)
                    && !LogicalAll<TextBox>(title).Any(),code + " global");
            }
            Environment.SetEnvironmentVariable(key,"0");
            need(!VideoBudget.Wide && !VideoBudget.Accepts(20480) && !VideoBudget.Accepts(4500)
                && GameMenu.Limits.All(n => VideoBudget.Accepts(n)),"legacy");
            need(GraphicsSettings.Load(Path.Combine(root,"video-20480")).VramLimit == 0 && Preferences.Load(home).cardBudget == 0,"legacy read");
        } finally { Environment.SetEnvironmentVariable(key,before); }
        Console.WriteLine("vramWide OK");
    }
}
}
