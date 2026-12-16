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
    internal static void GameFolder43Checks(string root) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("gameFolder43: " + what); };
        string was = Environment.GetEnvironmentVariable(GameFolder.Switch);
        var engines = EngineRunningProbe;
        try {
            Environment.SetEnvironmentVariable(GameFolder.Switch,null);
            need(GameFolder.Enabled,"on by default");
            Environment.SetEnvironmentVariable(GameFolder.Switch,"1");
            need(GameFolder.Enabled,"on at 1");
            Environment.SetEnvironmentVariable(GameFolder.Switch,"0");
            need(!GameFolder.Enabled,"off at 0");
            Environment.SetEnvironmentVariable(GameFolder.Switch,null);

            string top = Directory.CreateDirectory(Path.Combine(root,"gameFolder43")).FullName;
            string games = Path.Combine(top,"Games"), store = Path.Combine(games,"Stand In Game"), content = Path.Combine(store,"Content");
            Directory.CreateDirectory(Path.Combine(content,"bin","deep")); Directory.CreateDirectory(Path.Combine(content,"Assets"));
            string exe = Path.Combine(content,"stand_in_master.exe");
            File.WriteAllText(Path.Combine(content,GameFolder.Manifest),"<Game><Identity Name='Studio.StandIn'/><ExecutableList>"
                + "<Executable Name='stand_in_master.exe' TargetDeviceFamily='Scarlett'/><Executable Name='stand_in_one.exe' TargetDeviceFamily='XboxOne'/>"
                + "</ExecutableList><ShellVisuals DefaultDisplayName='stand_in_master'/></Game>");
            foreach (string name in new[]{"stand_in_master.exe","stand_in_one.exe","helper.exe"}) File.WriteAllBytes(Path.Combine(content,name),new byte[0]);
            Func<string,string,string> copy = (folder,declared) => {
                Directory.CreateDirectory(folder);
                File.WriteAllText(Path.Combine(folder,GameFolder.Manifest),"<Game><ExecutableList><Executable Name='" + declared + "' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
                string file = Path.Combine(folder,declared);
                Directory.CreateDirectory(Path.GetDirectoryName(file));
                File.WriteAllBytes(file,new byte[0]);
                return file;
            };
            string unpacked = Path.Combine(top,"Unpacked","Stand In Copy");
            string unpackedExe = copy(Path.Combine(unpacked,"Stand In Copy"),"stand_in_master.exe");
            string shelf = Path.Combine(top,"Shelf");
            copy(Path.Combine(shelf,"One"),"one.exe"); copy(Path.Combine(shelf,"Two"),"two.exe");
            string above = Path.Combine(top,"Above"), twin = Path.Combine(above,"Twin");
            Directory.CreateDirectory(twin);
            File.WriteAllText(Path.Combine(twin,GameFolder.Manifest),"<Game><ExecutableList><Executable Name='a.exe' TargetDeviceFamily='Scarlett'/>"
                + "<Executable Name='b.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            File.WriteAllBytes(Path.Combine(twin,"a.exe"),new byte[0]); File.WriteAllBytes(Path.Combine(twin,"b.exe"),new byte[0]);
            string loose = Directory.CreateDirectory(Path.Combine(top,"Loose")).FullName, looseExe = Path.Combine(loose,"stand_in_master.exe");
            File.WriteAllBytes(looseExe,new byte[0]);
            string partial = Directory.CreateDirectory(Path.Combine(top,"Partial")).FullName;
            File.WriteAllText(Path.Combine(partial,GameFolder.Manifest),"<Game><ExecutableList><Executable Name='bin\\stand_in_master.exe' TargetDeviceFamily='Scarlett'/></ExecutableList></Game>");
            string empty = Directory.CreateDirectory(Path.Combine(top,"Empty")).FullName;
            string gone = Path.Combine(top,"Gone","stand_in_master.exe");
            Func<Func<Installation>,Problem> refusal = act => {
                try { act(); } catch (Problem e) { return e; }
                return null;
            };
            Func<Func<Installation>,string> refused = act => { var e = refusal(act); return e == null ? "accepted" : e.Message; };

            foreach (string mode in new[]{"1","0"}) {
                Environment.SetEnvironmentVariable(GameFolder.Switch,mode == "1" ? null : "0");
                bool on = mode == "1";
                string at = " (" + GameFolder.Switch + "=" + mode + ")";
                foreach (string stale in new[]{looseExe,gone}) {
                    var p = new Preferences { executable = stale };
                    bool changed = Kelvaroq.Library.Migrate(p);
                    if (on) need(changed && p.library.Count == 0 && p.executable == null,"a stale executable of earlier settings made an entry: " + stale + at);
                    else need(changed && p.library.Count == 1 && p.library[0].Title == "stand_in_master","test.42 made its entry, named after the executable" + at);
                }
                var q = new Preferences { executable = exe };
                need(Kelvaroq.Library.Migrate(q) && q.library.Count == 1 && Files.Names.Equals(q.library[0].path,exe) && !Kelvaroq.Library.Migrate(q),
                    "a recognized executable of earlier settings, once" + at);
                need(q.library[0].Title == (on ? "Stand In Game" : "stand_in_master"),"its title: " + q.library[0].Title + at);
                var r = new Preferences();
                var known = new GameEntry { path = exe, title = "Stand In Game" };
                var ghost = new GameEntry { path = looseExe };
                var played = new GameEntry { path = gone, lastPlayed = new DateTime(2026,12,14,0,0,0,DateTimeKind.Utc).Ticks, playSeconds = 600 };
                var other = new GameEntry { path = Path.Combine(top,"Elsewhere","other.exe") };
                r.library.AddRange(new[]{known,ghost,played,other});
                bool tidied = Kelvaroq.Library.Migrate(r);
                if (on) need(tidied && r.library.SequenceEqual(new[]{known,played,other}),"the entry named after the executable beside the recognized one" + at);
                else need(!tidied && r.library.Count == 4,"test.42 kept them" + at);
            }
            Environment.SetEnvironmentVariable(GameFolder.Switch,null);

            foreach (string mode in new[]{"1","0"}) {
                Environment.SetEnvironmentVariable(GameFolder.Switch,mode == "1" ? null : "0");
                bool on = mode == "1";
                string at = " (" + GameFolder.Switch + "=" + mode + ")";
                foreach (string designated in new[]{store,content,Path.Combine(content,"bin","deep"),exe})
                    need(Files.Names.Equals(Installation.Select(designated).Image,exe),"designated as " + designated + at);
                foreach (string other in new[]{Path.Combine(content,"helper.exe"),Path.Combine(content,"stand_in_one.exe")})
                    need(refused(() => Installation.Select(other)) == "wrongExe","another executable of the copy: " + other + at);
                if (on) {
                    need(Files.Names.Equals(Installation.Select(games).Image,exe),"the games folder above the copy" + at);
                    need(Files.Names.Equals(Installation.Select(Path.GetDirectoryName(unpacked)).Image,unpackedExe)
                        && Files.Names.Equals(Installation.Select(unpacked).Image,unpackedExe),"an extraction's folders around the copy" + at);
                    var two = refusal(() => Installation.Select(above));
                    need(two != null && two.Message == "ambiguous" && two.Args.Length == 1 && Files.Names.Equals((string)two.Args[0],twin),
                        "two executables below: the folder that declares them, for the picker" + at);
                } else {
                    need(refused(() => Installation.Select(games)) == "noManifest" && refused(() => Installation.Select(unpacked)) == "noManifest","test.42 looked up only" + at);
                }
                need(refused(() => Installation.Select(shelf)) == (on ? "severalGames" : "noManifest"),"two games below" + at);
                need(refused(() => Installation.Select(looseExe)) == (on ? "exeAlone" : "noManifest"),"the executable alone" + at);
                var missing = refusal(() => Installation.Select(partial));
                need(missing != null && missing.Message == (on ? "exeMissingNamed" : "exeMissing")
                    && (!on || (missing.Args.Length == 1 && (string)missing.Args[0] == "bin\\stand_in_master.exe")),"the declared executable missing" + at);
                need(refused(() => Installation.Select(empty)) == "noManifest","an empty folder" + at);
                need(refused(() => Installation.Select(gone)) == (on ? "copyMoved" : "selectExe"),"a copy moved" + at);
                need(GamePackage.Read(content).Title == (on ? "Stand In Game" : "stand_in_master") && (Installation.Select(exe).DisplayName == null) == on,
                    "the declared name only the executable's" + at);
                need(new GameEntry { path = exe }.Title == (on ? "Stand In Game" : "stand_in_master"),"an entry without its title" + at);
                need(new GameEntry { path = @"Q:\stand_in_master.exe" }.Title == (on ? "Q:" : "stand_in_master"),"an entry at a drive's root" + at);
            }
            Environment.SetEnvironmentVariable(GameFolder.Switch,null);

            var english = new Locale("en");
            string[] keys = {"copyUnrecognized","exeAlone","exeMissingNamed","severalGames","copyMoved"};
            foreach (string code in Locale.Codes) {
                var words = new Locale(code);
                foreach (string key in keys)
                    need(words.Strings.ContainsKey(key) && words.T(key,"x").Trim().Length > 0 && (code == "en" || words.T(key,"x") != english.T(key,"x")),code + ": " + key);
                need(words.T("copyUnrecognized").Length <= 32,code + ": a state's label");
                need(words.Error(new Problem("exeMissingNamed","bin\\stand_in_master.exe")).Contains("bin\\stand_in_master.exe"),code + ": the missing executable named");
                need(words.T("exeAlone").Contains("MicrosoftGame.Config") && words.T("exeMissingNamed","x").Contains("MicrosoftGame.Config"),code + ": the manifest named");
            }

            EngineRunningProbe = () => false;
            foreach (string code in new[]{"en","fr"}) {
                string home = Directory.CreateDirectory(Path.Combine(top,"home-" + code)).FullName;
                var p = new Preferences { onboarded = true, language = code, data = Path.Combine(top,"data-" + code), cache = Path.Combine(top,"cache-" + code) };
                var g = new GameEntry { path = exe, title = "Stand In Game" };
                var moved = new GameEntry { path = gone, title = "Moved Stand-in", lastPlayed = new DateTime(2026,12,14,0,0,0,DateTimeKind.Utc).Ticks, playSeconds = 600 };
                p.library.AddRange(new[]{g,moved});
                var shell = ShellIn(home,p);
                need(shell.CheckCopy(g) == null && shell.CheckCopy(moved) is Problem && ((Problem)shell.CheckCopy(moved)).Message == "copyMoved",code + ": the copies looked at");
                need(shell.ShaderLabel(moved) == shell.T("copyUnrecognized") && shell.ShaderLabel(g) == shell.T("neverWarmed"),code + ": the states' words");
                shell.page = "warmup"; shell.RenderPage(false);
                var texts = LogicalTexts(shell.stage).Where(t => t != null).ToList();
                need(texts.Any(t => t.StartsWith(shell.T("copyUnrecognized"),StringComparison.Ordinal)) && texts.Contains(shell.T("copyMoved")),
                    code + ": the moved copy's row says so and why: " + String.Join(" | ",texts.Take(30)));
                var buttons = LogicalAll<Button>(shell.stage).Select(b => AutomationProperties.GetName(b)).ToList();
                need(buttons.Contains(shell.T("chooseFolder") + " " + moved.Title) && !buttons.Contains(shell.T("warmUp") + " " + moved.Title)
                    && buttons.Contains(shell.T("warmUp") + " " + g.Title),code + ": the folder's choice in place of Warm up: " + String.Join(" | ",buttons));
                shell.StartWarmup(moved);
                var said = LogicalTexts(shell.toastHost).Where(t => t != null).ToList();
                need(shell.warmGame == null && !shell.warmQueue.Contains(moved) && said.Contains(shell.T("copyUnrecognized"))
                    && said.Any(t => t.Contains(shell.T("copyMoved"))) && !said.Contains(shell.T("warmupFailedTitle")),code + ": Warm up refused with why: " + String.Join(" | ",said));
                var lone = new Preferences { onboarded = true, language = code, data = p.data + "-again", cache = p.cache + "-again" };
                var back = new GameEntry { path = gone, title = "Moved Stand-in", lastPlayed = moved.lastPlayed, playSeconds = 600 };
                lone.library.Add(back);
                var again = ShellIn(Directory.CreateDirectory(Path.Combine(home,"again")).FullName,lone);
                again.CheckCopy(back);
                need(again.AddGame(store) == back && lone.library.Count == 1 && Files.Names.Equals(back.path,exe) && back.title == "Stand In Game"
                    && back.playSeconds == 600 && again.CheckCopy(back) == null && again.ShaderLabel(back) == again.T("neverWarmed"),code + ": the entry whose copy moved takes it again");
                var spare = new Preferences { onboarded = true, language = code, data = p.data + "-spare", cache = p.cache + "-spare" };
                var kept = new GameEntry { path = exe, title = "Stand In Game" };
                var named = new GameEntry { path = looseExe, title = "stand_in_master" };
                spare.library.AddRange(new[]{kept,named});
                var tidy = ShellIn(Directory.CreateDirectory(Path.Combine(home,"spare")).FullName,spare);
                need(spare.library.Count == 2 && tidy.AddGame(content) == kept && spare.library.SequenceEqual(new[]{kept}),code + ": the unused entry named after the executable went");
            }

            Environment.SetEnvironmentVariable(GameFolder.Switch,"0");
            {
                string home = Directory.CreateDirectory(Path.Combine(top,"home-off")).FullName;
                var p = new Preferences { onboarded = true, language = "en", data = Path.Combine(top,"data-off"), cache = Path.Combine(top,"cache-off") };
                var moved = new GameEntry { path = gone, title = "Moved Stand-in" };
                p.library.Add(moved);
                var shell = ShellIn(home,p);
                need(shell.CheckCopy(moved) == null && shell.ShaderLabel(moved) == shell.T("neverWarmed"),"off: no state of the copy");
                shell.page = "warmup"; shell.RenderPage(false);
                var buttons = LogicalAll<Button>(shell.stage).Select(b => AutomationProperties.GetName(b)).ToList();
                need(buttons.Contains(shell.T("warmUp") + " " + moved.Title) && !buttons.Contains(shell.T("chooseFolder") + " " + moved.Title),"off: Warm up as in test.42");
            }
        } finally {
            Environment.SetEnvironmentVariable(GameFolder.Switch,was);
            EngineRunningProbe = engines;
        }
        Console.WriteLine("gameFolder43: entries only for copies recognized, the copy from its folder, a subfolder, a folder above, its executable; what is missing said in 9 languages; the window's rows, Warm up and the copy chosen again; 0 gives test.42");
    }
}
}
