// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;

namespace Kelvaroq {
internal sealed partial class Shell {
    internal const string TrademarkNoticeEn = "Use of the Kelvaroq name, logo or visual identity is not permitted. The GPL-3.0 grants no trademark rights to them (section 7(e)).";
    internal static readonly string[] FormerNames = new[] { "fgryynee", "zbba nv", "ernyzbba", "zbba-znex", "zbba-ybtb", "k.pbz" }.Select(n => Rot13(n)).ToArray();
    static string Rot13(string text) {
        var result = new System.Text.StringBuilder(text.Length);
        foreach (char c in text) result.Append(c >= 'a' && c <= 'z' ? (char)('a' + (c - 'a' + 13) % 26) : c);
        return result.ToString();
    }
    static int IndexOfBytes(byte[] data,byte[] part) {
        for (int i = 0; i + part.Length <= data.Length; i++) {
            int j = 0;
            while (j < part.Length && data[i + j] == part[j]) j++;
            if (j == part.Length) return i;
        }
        return -1;
    }
    internal static string FormerNameInFile(string path) {
        byte[] data = File.ReadAllBytes(path);
        for (int i = 0; i < data.Length; i++) if (data[i] >= 'A' && data[i] <= 'Z') data[i] = (byte)(data[i] + 32);
        return FormerNames.FirstOrDefault(n => IndexOfBytes(data,System.Text.Encoding.ASCII.GetBytes(n)) >= 0 || IndexOfBytes(data,System.Text.Encoding.Unicode.GetBytes(n)) >= 0);
    }
    internal static bool AllowedAddress(string url) {
        Uri uri;
        if (String.IsNullOrEmpty(url) || !Uri.TryCreate(url,UriKind.Absolute,out uri) || uri.Scheme != Uri.UriSchemeHttps || uri.UserInfo.Length > 0) return false;
        return (uri.Host == "kelvaroq.eu" || uri.Host == "fluxer.gg") && uri.IsDefaultPort;
    }
    static string FormerNameIn(string text) {
        if (text == null) return null;
        return FormerNames.FirstOrDefault(n => text.IndexOf(n,StringComparison.OrdinalIgnoreCase) >= 0);
    }

    internal static void AboutClean46Checks() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("aboutClean46: " + what); };
        string en = new Locale("en","en").T("trademarkNotice");
        need(en == TrademarkNoticeEn,"en: the notice word for word (" + en + ")");
        foreach (string code in Locale.Codes) {
            var l = new Locale(code,code);
            need(l.Code == code,code + ": loaded as " + l.Code);
            string notice = l.Strings.ContainsKey("trademarkNotice") ? l.Strings["trademarkNotice"] : "";
            need(notice.Contains("Kelvaroq") && notice.Contains("GPL-3.0") && notice.Contains("7(e)") && (code == "en" || notice != en),code + ": the notice " + notice);
            string steamRolling = l.T("steamRollingCredit");
            need(steamRolling.Contains("SteamRolling"),code + ": the SteamRolling credit " + steamRolling);
            string statement = l.T("licencesStatement");
            need(statement.Contains("NOTICE") && statement.Contains("THIRD_PARTY.md"),code + ": the licenses' line " + statement);
            foreach (var pair in l.Strings) need(FormerNameIn(pair.Value) == null,code + ": " + pair.Key + " names " + FormerNameIn(pair.Value));
            foreach (var pair in GameMenu.Texts(code)) need(FormerNameIn(pair.Value) == null,code + ": menu " + pair.Key + " names " + FormerNameIn(pair.Value));
        }
        var assembly = Assembly.GetExecutingAssembly();
        foreach (string name in assembly.GetManifestResourceNames().Where(n => n.EndsWith(".json",StringComparison.OrdinalIgnoreCase))) {
            using (var reader = new StreamReader(assembly.GetManifestResourceStream(name))) {
                string text = reader.ReadToEnd();
                need(FormerNameIn(text) == null,"the resource " + name + " names " + FormerNameIn(text));
            }
        }
        var kept = typeof(Brand).GetFields(BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic)
            .Where(f => f.IsLiteral && f.FieldType == typeof(string)).ToList();
        foreach (var field in kept) need(AllowedAddress((string)field.GetRawConstantValue()),"Brand." + field.Name + " = " + field.GetRawConstantValue());
        need(kept.Count >= 2,"Brand keeps the website and Fluxer");
        string program = assembly.Location;
        string named = File.Exists(program) ? FormerNameInFile(program) : "nothing, the file is missing";
        need(named == null,"the executable " + program + " names " + named);
        Console.WriteLine("aboutClean46: the trademark notice in " + Locale.Codes.Length + " languages (English word for word), the licenses' line naming NOTICE and THIRD_PARTY.md, no former maker in any text, Brand's " + kept.Count + " addresses on kelvaroq.eu or Fluxer, no former maker in the executable (ASCII or UTF-16)");
    }

    internal static void AboutClean46WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("aboutClean46: " + what); };
        var created = new List<string>();
        foreach (string name in LicenceFiles) {
            string path = Path.Combine(Product.Base,name);
            if (!File.Exists(path)) { File.WriteAllText(path,name + "\r\n"); created.Add(path); }
        }
        var opened = new List<string>();
        OpenProbe = url => opened.Add(url);
        LicenceProbe = path => opened.Add(path);
        int clicked = 0;
        try {
            foreach (string code in Locale.Codes) {
                var shell = ShellIn(home,new Preferences { onboarded = true, language = code });
                shell.lastPageFailure = null;
                var about = new StackPanel();
                shell.BuildSection("about",about);
                need(shell.lastPageFailure == null && about.Children.Count > 0,code + ": About built" + (shell.lastPageFailure == null ? "" : ": " + shell.lastPageFailure.Message));
                var words = LogicalTexts(about).Where(t => t != null).ToList();
                need(words.Contains(shell.T("trademarkNotice")),code + ": the trademark notice shown");
                need(words.Contains(shell.T("steamRollingCredit")),code + ": the SteamRolling credit shown");
                need(code != "en" || words.Contains(TrademarkNoticeEn),"en: the notice shown word for word");
                foreach (string said in words) need(FormerNameIn(said) == null,code + ": About says " + said);
                var buttons = LogicalAll<Button>(about).ToList();
                foreach (var b in buttons) {
                    string name = NameOf(b);
                    need(FormerNameIn(name) == null && FormerNameIn(b.ToolTip as string) == null,code + ": a button " + name);
                    need(name != "Git" && name != shell.T("reportIssue"),code + ": no forge's button (" + name + ")");
                    if (name == shell.T("tourReplay")) continue;
                    opened.Clear();
                    b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                    clicked++;
                    foreach (string target in opened)
                        need(AllowedAddress(target) || LicenceFiles.Any(f => target == Path.Combine(Product.Base,f)),code + ": " + name + " opens " + target);
                }
                foreach (string file in LicenceFiles) {
                    string label = file == "LICENSE.txt" ? "LICENSE" : file;
                    var b = buttons.FirstOrDefault(x => NameOf(x) == label);
                    need(b != null,code + ": the " + label + " button");
                    opened.Clear();
                    b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                    need(opened.Count == 1 && opened[0] == Path.Combine(Product.Base,file),code + ": " + label + " opens " + String.Join(",",opened));
                }
                foreach (string community in new[]{ shell.T("fluxerCommunity"), "kelvaroq.eu" }) {
                    var b = buttons.FirstOrDefault(x => NameOf(x) == community);
                    need(b != null,code + ": the " + community + " button");
                    opened.Clear();
                    b.RaiseEvent(new RoutedEventArgs(ButtonBase.ClickEvent));
                    need(opened.Count == 1 && (opened[0] == Brand.Fluxer || opened[0] == Brand.Site),code + ": " + community + " opens " + String.Join(",",opened));
                }
            }
        } finally {
            OpenProbe = null;
            LicenceProbe = null;
            foreach (string path in created) { try { File.Delete(path); } catch (IOException) {} catch (UnauthorizedAccessException) {} }
        }
        Console.WriteLine("aboutClean46 (window): About in " + Locale.Codes.Length + " languages with the trademark notice and no former maker, " + clicked
            + " buttons clicked, each opening kelvaroq.eu, Fluxer or the package's LICENSE, NOTICE or THIRD_PARTY.md");
    }
}
}
