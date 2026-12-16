// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void PrepNoticeChecks(string root,string home) {
        const string S = "prepNotice";
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(S + ": " + what); };
        var titles = new[]{ Path.Combine(root,"title-notice-a"), Path.Combine(root,"title-notice-b") };
        foreach (string t in titles) {
            Directory.CreateDirectory(t);
            File.WriteAllText(Path.Combine(t,"MicrosoftGame.config"),
                "<Game><ExecutableList><Executable Name='title.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            File.WriteAllText(Path.Combine(t,"title.exe"),"a stand-in, not a title");
        }
        string saved = Environment.GetEnvironmentVariable("KELVAROQ_PREP_UPDATE_NOTICE");
        string switches = EngineSwitches.PathIn(Engine.Folder);
        string earlier = File.Exists(switches) ? File.ReadAllText(switches) : null;
        Environment.SetEnvironmentVariable("KELVAROQ_PREP_UPDATE_NOTICE",null);
        try {
            string key = Product.Build().cache_digest;
            need(key == "cache-key-2","the stand-in package's key: " + (key ?? "none"));
            Func<string,Hardware> machine = driver => new Hardware { gpus = new[]{ new Gpu { name = "NVIDIA Quadro RTX 4000", vendor = 0x10DE, fl12 = true, driver = driver } } };
            foreach (string code in Locale.Codes) {
                var p = new Preferences { onboarded = true, language = code, prepLevel = "essential" };
                var shell = ShellIn(home,p);
                var g = shell.AddGame(Path.Combine(titles[0],"title.exe"));
                var h = shell.AddGame(Path.Combine(titles[1],"title.exe"));
                foreach (var x in new[]{ g, h }) { x.shaders = "ready"; x.shaderBuild = "engine-b"; x.shaderCache = key; x.shaderDriver = "566.36"; x.pipelines = 1000; x.prepared = 1000; }
                Func<List<string>> lines = () => PageLines(shell);
                string engine = shell.T("shadersStaleEngine"), driver = shell.T("shadersStaleDriver");
                need(engine.Length > 0 && driver.Length > 0 && engine != driver,code + ": the two lines' words");
                need(lines().Count == 0 && g.staleBy == null,code + ": prepared under this key and driver: no line");
                g.shaderCache = "cache-key-1";
                var stale = shell.Outdated(null);
                need(stale.Count == 1 && stale[0] == g && g.staleBy == "engine" && h.staleBy == null,code + ": the game made stale carries the mark");
                need(lines().SequenceEqual(new[]{ engine }),code + ": the engine's line (" + String.Join(" | ",lines()) + ")");
                var driverStale = shell.Outdated(machine("572.16"));
                need(driverStale.Count == 1 && driverStale[0] == h && h.staleBy == "driver",code + ": the other game made stale by the driver");
                need(lines().OrderBy(x => x,StringComparer.Ordinal).SequenceEqual(new[]{ engine, driver }.OrderBy(x => x,StringComparer.Ordinal)),code + ": both lines");
                g.shaders = "ready"; g.shaderCache = key;
                need(lines().SequenceEqual(new[]{ driver }) && g.staleBy == null,code + ": done: the engine's line and mark gone (" + String.Join(" | ",lines()) + ")");
                h.shaders = "ready";
                need(lines().Count == 0 && h.staleBy == null,code + ": every preparation done: no line");
                p.prepLevel = "complete";
                h.staleBy = "driver"; h.fullChecked = true; h.fullLeft = 96602;
                need(lines().SequenceEqual(new[]{ driver }),code + ": Complete's rest still to make: the line stays");
                h.fullLeft = 0;
                need(lines().Count == 0 && h.staleBy == null,code + ": the rest made: the line leaves");
            }
            {
                var p = new Preferences { onboarded = true, language = "en", prepLevel = "essential" };
                var shell = ShellIn(home,p);
                var g = shell.AddGame(Path.Combine(titles[0],"title.exe"));
                g.shaders = "needed"; g.staleBy = "engine";
                var on = PageLines(shell);
                need(on.Count == 1 && on[0] == shell.T("shadersStaleEngine"),"the page shows the line (" + String.Join(" | ",on) + ")");
                Environment.SetEnvironmentVariable("KELVAROQ_PREP_UPDATE_NOTICE","0");
                need(!PrepUpdateNotice && PageLines(shell).Count == 0 && g.staleBy == "engine","the environment's 0: no line, the mark kept");
                Environment.SetEnvironmentVariable("KELVAROQ_PREP_UPDATE_NOTICE","1");
                need(PrepUpdateNotice && PageLines(shell).Count == 1,"1: the line again");
                Environment.SetEnvironmentVariable("KELVAROQ_PREP_UPDATE_NOTICE",null);
                Directory.CreateDirectory(Engine.Folder);
                File.WriteAllText(switches,"KELVAROQ_PREP_UPDATE_NOTICE=0\n");
                need(!PrepUpdateNotice && PageLines(shell).Count == 0,"the package's file: no line");
                Environment.SetEnvironmentVariable("KELVAROQ_PREP_UPDATE_NOTICE","1");
                need(PrepUpdateNotice && PageLines(shell).Count == 1,"the environment first");
            }
        } finally {
            Environment.SetEnvironmentVariable("KELVAROQ_PREP_UPDATE_NOTICE",saved);
            if (earlier == null) { try { File.Delete(switches); } catch (IOException) {} } else File.WriteAllText(switches,earlier);
        }
        Console.WriteLine("prepNotice: the Warm-up page says a new engine key or a new driver started the preparation again, one line each, gone with the preparation, off with KELVAROQ_PREP_UPDATE_NOTICE=0, nine languages");
    }
    static List<string> PageLines(Shell shell) {
        shell.page = "warmup";
        var page = shell.WarmupPage();
        var shaded = new[]{ shell.T("shadersStaleEngine"), shell.T("shadersStaleDriver") };
        return LogicalAll<TextBlock>(page).Select(t => t.Text).Where(t => shaded.Contains(t)).ToList();
    }
}
}
