// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal static readonly Regex HiddenInTexts = new Regex("vi" + "rage|git" + "hub",RegexOptions.IgnoreCase | RegexOptions.Compiled);
    internal static void ToolName38Checks(string root) {
        UiContext();
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("toolName38: " + what); };
        foreach (string code in Locale.Codes) {
            var l = new Locale(code);
            var hits = l.Strings.Where(p => HiddenInTexts.IsMatch(p.Value)).Select(p => p.Key).ToList();
            need(hits.Count == 0,code + ": " + String.Join(",",hits));
            string credit = l.T("benchCredit");
            need(credit.Contains("enzo_frnt") && credit.Contains("MIT") && credit.Contains("Kelvaroq") && (code == "en" || credit != new Locale("en").T("benchCredit")),code + ": the credit " + credit);
            foreach (string key in new[]{"benchBy","benchByCamera","benchByRoute"})
                need(l.T(key,3).StartsWith(credit),code + ": " + key + " starts with the credit");
            need(!l.Strings.ContainsKey("benchViragePage"),code + ": no page of the tool");
            foreach (string key in new[]{"benchButton","benchTitle","benchModName"}) need(l.T(key).Length > 0 && !l.T(key).Contains("("),code + ": " + key + " " + l.T(key));
        }
        foreach (string lang in new[]{"en","fr"}) need(!HiddenInTexts.IsMatch(Cli.Help(lang)),lang + ": the command line's help");
        var p2 = new Preferences { onboarded = true, language = "en" };
        var shell = new Shell(Path.Combine(root,"toolname38"),p2,true);
        shell.page = "settings"; shell.section = "about"; shell.RenderPage(false);
        var texts = LogicalTexts(shell.stage).ToList();
        need(texts.Contains(shell.T("benchCredit")),"the credit on the About page");
        need(!texts.Any(t => HiddenInTexts.IsMatch(t)),"nothing of the tool's name or of github on the About page");
        string head = shell.BenchSummaryHead(false,null);
        need(head.StartsWith("Kelvaroq ") && !HiddenInTexts.IsMatch(head),"the copied summary's first line: " + head);
        Console.WriteLine("toolName38: the tool's name and the word github in no language file, no help text and no About page; the author's credit in 7 languages");
    }
}
}
