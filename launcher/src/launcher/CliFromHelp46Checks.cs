// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class CliFromHelp46Checks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("cliFromHelp46: " + what); }
    sealed class Form {
        internal string Name;
        internal Regex Said;
        internal Func<string,string[]> Args;
        internal string Refusal;
    }
    static readonly Form[] Forms = {
        new Form { Name = "profile save --from", Said = new Regex(@"--from ([^\s\]|)]+)"), Args = w => new[]{"profile","save","x","--from",w}, Refusal = "--from: -" },
        new Form { Name = "settings validate", Said = new Regex(@"\| validate ([^\s\]|)]+)"), Args = w => new[]{"settings","validate",w}, Refusal = "settings validate -:" },
        new Form { Name = "bench --matrix-file", Said = new Regex(@"--matrix-file ([^\s\]|)]+)"), Args = w => new[]{"bench","1","--matrix-file",w}, Refusal = "--matrix-file: -" } };
    internal static void Run() {
        foreach (var form in Forms) {
            foreach (string lang in new[]{"en","fr"}) {
                var said = form.Said.Matches(Cli.Help(lang)).Cast<Match>().Select(m => m.Groups[1].Value).ToList();
                Need(said.Count > 0,lang + ": the help shows " + form.Name);
                foreach (string word in said) {
                    string error;
                    Need(word == "-" && Cli.Parse(form.Args(word),out error) != null,lang + ": the help says " + form.Name + " " + word + ", the parser takes - only");
                }
            }
            string refused;
            Need(Cli.Parse(form.Args("-"),out refused) != null,form.Name + " - accepted: " + refused);
            foreach (string file in new[]{"p.json","C:\\p.json","<file|->","f"})
                Need(Cli.Parse(form.Args(file),out refused) == null && refused != null && refused.StartsWith(form.Refusal,StringComparison.Ordinal),form.Name + " " + file + " refused: " + refused);
        }
        string missing;
        Need(Cli.Parse(new[]{"profile","save","x"},out missing) == null && missing != null && missing.Contains("--from -") && !missing.Contains("file|"),
            "profile save without --from or --set: " + missing);
        Console.WriteLine("cliFromHelp46: profile save --from -, settings validate - and bench --matrix-file - in the English and French help and in the parser's messages, - taken, a file refused");
    }
}
}
