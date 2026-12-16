// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Suggest38Checks(string root) {
        UiContext();
        var failed = new List<string>();
        Action<string,Action> part = (name,run) => { try { run(); } catch (Exception e) { failed.Add(name + ": " + e.Message); } };
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException(what); };
        string home = Path.Combine(root,"suggest38"); Directory.CreateDirectory(home);

        part("S1 file",() => {
            need(Precompile.SharedIn("{\"total\":89089,\"shared\":21480}") == 21480,"a count read");
            need(Precompile.SharedIn("{\"total\":89089,\"shared\":0}") == null,"S = 0: nothing shown");
            need(Precompile.SharedIn("{\"total\":100,\"shared\":101}") == null,"S over T refused");
            need(Precompile.SharedIn("{\"total\":100,\"shared\":100}") == 100,"S = T allowed");
            need(Precompile.SharedIn("{\"total\":-5,\"shared\":3}") == null && Precompile.SharedIn("{\"total\":100,\"shared\":-3}") == null,"negative counts refused");
            need(Precompile.SharedIn("{\"shared\":3}") == null && Precompile.SharedIn("{\"total\":\"9\",\"shared\":\"3\"}") == null,"a field missing or not a number");
            need(Precompile.SharedIn("{ damaged") == null && Precompile.SharedIn("") == null && Precompile.SharedIn("[1,2]") == null,"unreadable");
            string engine = Path.Combine(home,"engine"), manifest = Path.Combine(engine,"manifest");
            Directory.CreateDirectory(manifest);
            need(Precompile.SharedCount(engine,"series-x") == null,"no file: nothing");
            File.WriteAllText(Path.Combine(manifest,"pipelines-series-x.json"),"{\"total\":1000,\"shared\":250}");
            need(Precompile.SharedCount(engine,"series-x") == 250 && Precompile.SharedCount(engine,null) == 250,"the console's own file (Series X by default)");
            need(Precompile.SharedCount(engine,"series-s") == null,"the other console's file is not this one's");
            File.WriteAllText(Path.Combine(manifest,"pipelines-series-s.json"),"{\"total\":10,\"shared\":50}");
            need(Precompile.SharedCount(engine,"series-s") == null,"S over T in the file");
            File.WriteAllText(Path.Combine(manifest,"pipelines-series-s.json"),"{\"total\":1000,\"shared\":250" + new string(' ',5000) + "}");
            need(Precompile.SharedCount(engine,"series-s") == null,"a file past its bound");
            string was = Environment.GetEnvironmentVariable(Precompile.SharedVariable);
            try {
                Environment.SetEnvironmentVariable(Precompile.SharedVariable,"0");
                need(Precompile.SharedCount(engine,"series-x") == null,"switched off");
            } finally { Environment.SetEnvironmentVariable(Precompile.SharedVariable,was); }
        });
        part("S1 page",() => {
            var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },true);
            var g = new GameEntry { title = "Stand-in", manifestTotal = 89089, manifestShared = 21480 };
            string text = shell.Discovered(g);
            need(text != null && text.StartsWith(shell.T("manifestFound","89,089")) && text.Contains("\n" + shell.T("manifestShared","21,480")),"the line under the total: " + text);
            g.manifestShared = 0;
            need(shell.Discovered(g) == shell.T("manifestFound","89,089"),"S = 0: no line");
            foreach (string code in Locale.Codes) {
                string said = new Locale(code).T("manifestShared","AAA");
                need(said.Contains("AAA") && said != "manifestShared" && (code == "en" || said != new Locale("en").T("manifestShared","AAA")),code + ": the words");
            }
        });

        if (failed.Count > 0) throw new InvalidOperationException("suggest38: " + String.Join(" | ",failed));
        Console.WriteLine("suggest38: S1 the shared pipelines' count (file, bounds, page, 7 languages)");
    }
}
}
