// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows.Automation;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void RtChoiceChecks(string root) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("rtChoice: " + what); };
        const long G = 1L << 30;
        Func<string,int,long,int,Gpu> card = (name,vendor,vram,dxr) => new Gpu { name = name, vendor = vendor, vram = vram * G, fl12 = true, uma = false,
            sm66 = true, mesh = true, bindless = true, root11 = true, upload_heap = true, dxr = dxr, probed = true };
        Func<Gpu,long,Hardware> pc = (g,ram) => new Hardware { gpus = new[]{ g }, physical = 8, logical = 16, ram = ram * G, available_ram = ram * G / 2 };
        var rtx = pc(card("NVIDIA GeForce RTX 4070",0x10de,12,11),32);
        var noDxr = pc(card("AMD Radeon RX 5700 XT",0x1002,8,0),16);

        foreach (var h in new[]{ rtx, pc(card("NVIDIA GeForce RTX 3050",0x10de,8,11),16), pc(card("NVIDIA GeForce RTX 2060",0x10de,6,11),16),
                pc(card("AMD Radeon RX 6600",0x1002,8,11),16) }) {
            var t = Tuning.For(h,false);
            var g = GraphicsSettings.Defaults();
            if (t != null) g.Recommend(t);
            need(t != null && t.RayTracing && g.RayTracingMode == "dxr",h.Preferred.name + " (" + (t == null ? "no table" : t.Tier) + "): ray tracing on by default");
        }
        var without = Tuning.For(noDxr,false);
        need(without != null && !without.RayTracing && GraphicsSettings.RayTracingFor(without) == "off","without DXR 1.1: off by default");

        foreach (string code in new[]{ "en", "fr", "ru" }) {
            string home = Path.Combine(root,"rtchoice-" + code);
            Directory.CreateDirectory(home);
            Func<string,string> standIn = exe => {
                string folder = Path.Combine(root,"rtchoice-" + code + "-" + Path.GetFileNameWithoutExtension(exe));
                Directory.CreateDirectory(folder);
                File.WriteAllText(Path.Combine(folder,"MicrosoftGame.config"),
                    "<Game><ExecutableList><Executable Name='" + exe + "' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
                File.WriteAllText(Path.Combine(folder,exe),"a stand-in, not a title");
                return Path.Combine(folder,exe);
            };
            var p = new Preferences { onboarded = true, language = code };
            var shell = ShellIn(home,p);
            shell.hardware = rtx;
            var game = shell.AddGame(standIn("title.exe"));
            Func<Shell,GameEntry,List<RadioButton>> choices = (s,entry) => {
                s.lastPageFailure = null;
                s.current = entry; s.page = "details"; s.detailsTab = "settings"; s.gamePage = 2;
                s.RenderPage(false);
                need(s.lastPageFailure == null,code + ": the ray tracing page built" + (s.lastPageFailure == null ? "" : ": " + s.lastPageFailure.Message));
                var tracks = Logical(s.stage).OfType<Border>().Where(b => NameOf(b) == s.T("rayTracing") && b.Child is WrapPanel).ToList();
                need(tracks.Count == 1 && tracks[0].IsEnabled,code + ": one ray tracing row, editable (" + tracks.Count + ")");
                var list = ((WrapPanel)tracks[0].Child).Children.OfType<RadioButton>().ToList();
                need(list.Count == 2 && (string)list[0].Content == s.T("on") && (string)list[1].Content == s.T("off"),code + ": On and Off");
                return list;
            };
            Func<Shell,int> notes = s => Logical(s.stage).OfType<TextBlock>().Count(b => b.Text == s.T("rtNoDxrWarning"));

            var rows = choices(shell,game);
            string own = shell.TitleHome(game);
            need(GraphicsSettings.Load(own).RayTracingMode == "dxr",code + ": a new game's settings on a DXR 1.1 card are on (" + GraphicsSettings.Load(own).RayTracingMode + ")");
            need(rows.All(r => r.IsEnabled) && rows[0].IsChecked == true,code + ": On chosen, both choices free");
            need(notes(shell) == 0,code + ": no note on a DXR 1.1 card");

            rows[1].IsChecked = true;
            need(GraphicsSettings.Load(own).RayTracingMode == "off",code + ": Off written to the game's graphics.json (" + GraphicsSettings.Load(own).RayTracingMode + ")");
            rows = choices(shell,game);
            need(rows[1].IsChecked == true && rows.All(r => r.IsEnabled),code + ": Off shown, On still free");
            var shared = GraphicsSettings.Load(home);
            shared.RayTracingMode = "off"; shared.Language = code;
            shared.Save(home,"launcher");

            p.lastVersion = "0.3.0";
            var next = new Shell(home,p,false);
            next.hardware = rtx;
            next.SettleForHardware(rtx);
            var tuned = next.Tuned;
            foreach (string where in new[]{ own, home }) {
                var g = GraphicsSettings.Load(where);
                string which = where == home ? "the launcher's" : "the game's";
                need(tuned != null && g.HasRecommended(tuned),code + ": the next start settled " + which + " recommended settings");
                need(g.RayTracingMode == "off",code + ": " + which + " Off kept by the next start (" + g.RayTracingMode + ")");
            }
            rows = choices(next,game);
            need(rows[1].IsChecked == true && rows.All(r => r.IsEnabled),code + ": after the next start, Off shown and On free");
            var bench = next.RayTracingOptions(new BenchConfig { RayTracing = "dxr" });
            need(bench.Count == 2 && bench[1].Label == next.T("off") && bench[0].Lock == null && bench[1].Lock == null,code + ": the benchmark's On and Off free on a DXR 1.1 card");

            next.hardware = noDxr;
            var other = next.AddGame(standIn("other.exe"));
            rows = choices(next,other);
            string otherOwn = next.TitleHome(other);
            need(GraphicsSettings.Load(otherOwn).RayTracingMode == "off",code + ": a new game's settings without DXR 1.1 are off (" + GraphicsSettings.Load(otherOwn).RayTracingMode + ")");
            need(rows[1].IsChecked == true && rows[1].IsEnabled && !rows[0].IsEnabled,code + ": without DXR 1.1, Off chosen and On locked");
            need((rows[0].ToolTip as string) == next.T("rtNoDxr") && AutomationProperties.GetHelpText(rows[0]) == next.T("rtNoDxr"),code + ": On's reason without DXR 1.1");
            need(notes(next) == 1,code + ": the note under the row without DXR 1.1 (" + notes(next) + ")");
            bench = next.RayTracingOptions(new BenchConfig { RayTracing = "dxr" });
            need(bench[0].Lock == next.T("rtNoDxr") && bench[1].Lock == null,code + ": the benchmark's On locked, Off free without DXR 1.1");
            var carried = GraphicsSettings.Load(own);
            carried.RayTracingMode = "dxr";
            carried.Save(own,"launcher");
            rows = choices(next,game);
            need(rows[0].IsChecked == true && rows[1].IsEnabled && notes(next) == 1,code + ": a file that says on without DXR 1.1: shown, Off free, the note");
            rows[1].IsChecked = true;
            rows = choices(next,game);
            need(GraphicsSettings.Load(own).RayTracingMode == "off" && rows[1].IsChecked == true && !rows[0].IsEnabled,code + ": set right to Off, On locked again");
        }

        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            need(!l.Strings.ContainsKey("rtOffLocked") && !l.Strings.ContainsKey("rtOffLockedRow"),code + ": the texts of the lock on Off gone");
            need(l.T("rtNoDxr").Length > 0 && l.T("rtNoDxrWarning").Contains("DXR 1.1"),code + ": the reason and the note");
        }
        Console.WriteLine("rtChoice: on by default on every DXR 1.1 card, Off free and kept by the next start, the benchmark's Off free; without DXR 1.1 off by default, On locked with its reason and the note");
    }
}
}
