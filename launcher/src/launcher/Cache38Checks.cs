// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Windows.Controls;
using System.Windows.Automation;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static void Cache38Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("cache38: " + what); };
        string home = Path.Combine(root,"cache38"); Directory.CreateDirectory(home);
        string was = Environment.GetEnvironmentVariable(CacheChoiceVariable), storage = Environment.GetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE");
        try {
            Environment.SetEnvironmentVariable(CacheChoiceVariable,null); Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE",null);
            var p = new Preferences { onboarded = true, language = "en" };
            need(CacheChoiceOffered(p),"offered with an empty library");
            p.library.Add(new GameEntry { title = "Stand-in", shaders = "never" });
            need(CacheChoiceOffered(p),"offered with a game not prepared");
            p.library[0].prepared = 12;
            need(!CacheChoiceOffered(p),"not once pipelines were made");
            p.library[0].prepared = 0; p.library[0].shaders = "ready";
            need(!CacheChoiceOffered(p),"not once a game is ready");
            p.library[0].shaders = "never";
            Environment.SetEnvironmentVariable(CacheChoiceVariable,"0");
            need(!CacheChoiceOffered(p),"switched off");
            Environment.SetEnvironmentVariable(CacheChoiceVariable,null); Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE","0");
            need(!CacheChoiceOffered(p),"the launcher keeps the cache where it is without KELVAROQ_LAUNCHER_STORAGE");
            Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE",null);

            var shell = new Shell(home,new Preferences { onboarded = true, language = "en" },true);
            shell.prefs.library.Clear();
            shell.page = "setup"; shell.setupStep = SetupIndex("shaders"); shell.RenderPage(false);
            var texts = LogicalTexts(shell.stage).ToList();
            need(texts.Contains(shell.T("setupCacheTitle")) && texts.Contains(shell.T("setupCacheHint")),"the card on the setup's last step: " + String.Join(" | ",texts.Take(14)));
            need(LogicalAll<Button>(shell.stage).Any(b => AutomationProperties.GetName(b) == shell.T("move") || (b.Content as string) == shell.T("move") || LogicalTexts(b).Contains(shell.T("move"))),"its Move button");
            Environment.SetEnvironmentVariable(CacheChoiceVariable,"0");
            shell.RenderPage(false);
            need(!LogicalTexts(shell.stage).Contains(shell.T("setupCacheTitle")),"switched off: no card");
            Environment.SetEnvironmentVariable(CacheChoiceVariable,null);
            foreach (string code in Locale.Codes) {
                var l = new Locale(code); var en = new Locale("en");
                foreach (string key in new[]{"setupCacheTitle","setupCacheHint"})
                    need(l.T(key) != key && l.T(key).Length > 0 && (code == "en" || l.T(key) != en.T(key)),code + ": " + key);
            }
        } finally {
            Environment.SetEnvironmentVariable(CacheChoiceVariable,was); Environment.SetEnvironmentVariable("KELVAROQ_LAUNCHER_STORAGE",storage);
        }
        Console.WriteLine("cache38: the setup offers the cache's folder before the first Preparation, not after it, switchable, in 7 languages");
    }
}
}
