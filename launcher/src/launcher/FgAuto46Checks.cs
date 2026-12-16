// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void FgAuto46Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("fgAuto46: " + what); };
        string variableBefore = Environment.GetEnvironmentVariable(FgAutoReset.Switch);
        try {
            Environment.SetEnvironmentVariable(FgAutoReset.Switch,null);

            var defaults = GraphicsSettings.Defaults();
            need(defaults.Field(FgAuto.Field) == null && !FgAuto.On(defaults),"D1 off without the key");
            var ps5 = BuiltInPresets.Ps5ProPreset();
            need(Equals(ps5.Settings.Get(FgAuto.Field),false) && ps5.Settings.Get("frame_generation") as string == "2x"
                && ps5.Settings.Get("frame_generator") as string == "dlss","D2 PS5 Pro: DLSS x2 without its automatic mode");

            string home = Path.Combine(root,"fgauto46");
            if (Directory.Exists(home)) Directory.Delete(home,true);
            Directory.CreateDirectory(home);
            Func<string,string> fileOf = exe => Path.Combine(home,"games",TitleKey(new GameEntry { path = exe }),GraphicsSettings.FileName);
            Action<string,Dictionary<string,object>> write = (file,fields) => {
                Directory.CreateDirectory(Path.GetDirectoryName(file));
                File.WriteAllText(file,Files.Json.Serialize(fields));
            };
            Func<bool?,bool,Dictionary<string,object>> doc = (auto,block) => {
                var d = new Dictionary<string,object> { {"format",GraphicsSettings.Format}, {"version",GraphicsSettings.Version}, {"language","en"},
                    {"frame_generation","2x"}, {"upscaler","dlss"} };
                if (auto.HasValue) d[FgAuto.Field] = auto.Value;
                if (block) d["recommended"] = new Dictionary<string,object> { {FgAuto.Field,true}, {"dlss_mode","performance"} };
                return d;
            };
            Func<string,Dictionary<string,object>> read = file => Files.Json.Deserialize<Dictionary<string,object>>(File.ReadAllText(file));
            string own = GraphicsSettings.PathIn(home), on = Path.Combine(home,"on","game.exe"), off = Path.Combine(home,"off","game2.exe"),
                none = Path.Combine(home,"none","game3.exe"), missing = Path.Combine(home,"missing","game4.exe");
            write(own,doc(true,true));
            write(fileOf(on),doc(true,true));
            write(fileOf(off),doc(false,false));
            write(fileOf(none),doc(null,false));
            byte[] offBytes = File.ReadAllBytes(fileOf(off)), noneBytes = File.ReadAllBytes(fileOf(none));
            var p = new Preferences { onboarded = true, language = "en" };
            foreach (string exe in new[]{ on, off, none, missing }) p.library.Add(new GameEntry { path = exe });
            bool changed;

            Environment.SetEnvironmentVariable(FgAutoReset.Switch,"0");
            int reset = FgAutoReset.Run(home,p,out changed);
            need(reset == 0 && !changed && !p.fgAutoReset && p.fgAutoPending == null && Equals(read(fileOf(on)).Get(FgAuto.Field),true),
                "M4 KELVAROQ_FG_AUTO_RESET=0: nothing written, nothing marked");
            Environment.SetEnvironmentVariable(FgAutoReset.Switch,null);

            using (new FileStream(fileOf(on),FileMode.Open,FileAccess.ReadWrite,FileShare.None)) {
                reset = FgAutoReset.Run(home,p,out changed);
            }
            need(reset == 1 && changed && p.fgAutoReset && p.fgAutoPending != null && p.fgAutoPending.Count == 1
                && String.Equals(p.fgAutoPending[0],fileOf(on),StringComparison.OrdinalIgnoreCase),"M3 the held file kept for the next start (" + reset + ")");
            var ownNow = read(own);
            need(Equals(ownNow.Get(FgAuto.Field),false) && !((Dictionary<string,object>)ownNow.Get("recommended")).ContainsKey(FgAuto.Field)
                && ((Dictionary<string,object>)ownNow.Get("recommended")).Get("dlss_mode") as string == "performance" && ownNow.Get("frame_generation") as string == "2x",
                "M1 the launcher's own file: false, the recommended block without it, the rest kept");
            need(File.ReadAllBytes(fileOf(off)).SequenceEqual(offBytes) && File.ReadAllBytes(fileOf(none)).SequenceEqual(noneBytes) && !File.Exists(fileOf(missing)),
                "M1 a file already off or without the key: byte for byte as it was; no file made");
            reset = FgAutoReset.Run(home,p,out changed);
            var onNow = read(fileOf(on));
            need(reset == 1 && changed && p.fgAutoReset && p.fgAutoPending == null && Equals(onNow.Get(FgAuto.Field),false)
                && !((Dictionary<string,object>)onNow.Get("recommended")).ContainsKey(FgAuto.Field),"M3 the held file reset at the next start");

            var player = GraphicsSettings.LoadFile(fileOf(on));
            FgAuto.Set(player,true);
            player.Save(Path.GetDirectoryName(fileOf(on)),"launcher");
            string later = Path.Combine(home,"later","game5.exe");
            write(fileOf(later),doc(true,false));
            p.library.Add(new GameEntry { path = later });
            for (int start = 0; start < 2; start++) {
                reset = FgAutoReset.Run(home,p,out changed);
                need(reset == 0 && !changed && Equals(read(fileOf(on)).Get(FgAuto.Field),true) && Equals(read(fileOf(later)).Get(FgAuto.Field),true),
                    "M2 the player's choice kept at start " + (start + 2) + " (" + read(fileOf(on)).Get(FgAuto.Field) + ")");
            }
            need(FgAuto.On(GraphicsSettings.LoadFile(fileOf(on))),"M2 read back on");

            var q = new Preferences { onboarded = true, language = "en" };
            q.library.Add(new GameEntry { path = later });
            reset = FgAutoReset.Run(home,q,out changed);
            need(reset >= 1 && changed && q.fgAutoReset && Equals(read(fileOf(later)).Get(FgAuto.Field),false),"M4 the switch unset: the reset made");

            string window = Path.Combine(root,"fgauto46-window");
            if (Directory.Exists(window)) Directory.Delete(window,true);
            Directory.CreateDirectory(window);
            write(GraphicsSettings.PathIn(window),doc(true,true));
            var w = new Preferences { onboarded = true, language = "en" };
            new Shell(window,w,false);
            need(w.fgAutoReset && w.fgAutoPending == null && Equals(read(GraphicsSettings.PathIn(window)).Get(FgAuto.Field),false),"M5 the start resets and marks");
        } finally { Environment.SetEnvironmentVariable(FgAutoReset.Switch,variableBefore); }
        Console.WriteLine("fgAuto46: off without the key; PS5 Pro x2 without it; reset once in the launcher's file and each game's (true to false, the recommended block"
            + " without it, the others byte for byte), a held file tried again, KELVAROQ_FG_AUTO_RESET=0 nothing; the player's choice and a later game kept;"
            + " the window's start resets and marks");
    }
}
}
