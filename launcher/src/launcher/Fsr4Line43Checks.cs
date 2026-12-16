// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Controls;

namespace Kelvaroq {
internal static class Fsr4Line43Checks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("fsr4Line43: " + what); }
    static Gpu Card(string name,int vendor) { return new Gpu { name = name, vendor = vendor }; }
    internal static Dictionary<string,object> AmdCaps(string served,bool offered,string reasonId,int gib = 16) {
        var caps = Demo.GameCaps("amd",gib * 1024,served);
        Demo.SetFsr4(caps,offered,served,reasonId);
        return caps;
    }
    static string Keys(Reason r) { return r == null ? "nothing" : String.Join(",",r.Keys); }

    internal static void Run() {
        string before = Environment.GetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch);
        try {
            Environment.SetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch,null);
            Need(ConfigReasons.Fsr4LineOn,"on by default");
            Environment.SetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch,"1");
            Need(ConfigReasons.Fsr4LineOn,"on at 1");
            Environment.SetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch,"0");
            Need(!ConfigReasons.Fsr4LineOn,"off at 0");

            foreach (string four in new[]{"4.1.2","4","4.0.2"," 4.1.2 "}) Need(ConfigReasons.ServesFsr4(four),four + " is FSR 4");
            foreach (string other in new[]{null,"","3.1.6","3.1.4","2.3.4","unknown","FSR 4.1.2"}) Need(!ConfigReasons.ServesFsr4(other),"\"" + other + "\" is not FSR 4");

            var rx7900 = Card("AMD Radeon RX 7900 XTX",0x1002);
            var rx6600 = Card("AMD Radeon RX 6600",0x1002);
            var rx5700 = Card("AMD Radeon RX 5700 XT",0x1002);
            var rx9070 = Card("AMD Radeon RX 9070 XT",0x1002); rx9070.driver = "32.0.32029.2010";
            var rtx = Card("NVIDIA GeForce RTX 4070",0x10de);
            foreach (string mode in new[]{"1","0"}) {
                Environment.SetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch,mode == "1" ? null : "0");
                bool on = mode == "1";
                string at = " (KELVAROQ_FSR4_LINE=" + mode + ")";
                Need(ConfigReasons.FsrNoteShown(rx7900,"4.1.2") == !on,"RX 7900 XTX under FSR 4.1.2: the line " + (on ? "left" : "said") + at);
                Need(ConfigReasons.FsrNoteShown(rx7900,null) && ConfigReasons.FsrNoteShown(rx7900,"3.1.6"),"RX 7900 XTX before any game or under FSR 3.1.6: the line" + at);
                Need(!ConfigReasons.FsrNoteShown(rtx,null) && !ConfigReasons.FsrNoteShown(rtx,"3.1.6") && !ConfigReasons.FsrNoteShown(null,null),"never off a Radeon" + at);
                Need(ConfigReasons.FsrNoteShown(rx6600) && !ConfigReasons.FsrNoteShown(rtx),"the line's card, as test.42 had it" + at);
                Need(ConfigReasons.Fsr4(rx7900,AmdCaps("4.1.2",true,null),"fsr") == null,"RX 7900 XTX offered FSR 4.1.2: nothing" + at);
                Need(Keys(ConfigReasons.Fsr4(rx7900,AmdCaps("3.1.6",false,"not_offered"),"fsr")) == "fsr4Here","RX 7900 XTX not offered: the configuration" + at);
                string six = Keys(ConfigReasons.Fsr4(rx6600,AmdCaps("3.1.6",false,"not_offered"),"fsr"));
                Need(six == (on ? "fsr4Here" : "fsr4Card"),"RX 6600 not offered: " + six + at);
                string sixOld = Keys(ConfigReasons.Fsr4(rx6600,Demo.GameCaps("amd",8192,"3.1.4"),"fsr"));
                Need(sixOld == (on ? "fsr4Here" : "fsr4Card"),"RX 6600, FSR 3.1.4 from an engine before the word: " + sixOld + at);
                Need(Keys(ConfigReasons.Fsr4(rx5700,AmdCaps("3.1.6",false,"not_offered"),"fsr")) == "fsr4Card","RX 5700 XT: the card" + at);
                Need(Keys(ConfigReasons.Fsr4(rx9070,AmdCaps("3.1.6",false,"not_offered"),"fsr")) == "fsr4Driver","RX 9070 XT: the driver" + at);
            }

            string english = new Locale("en","en").T("fsr4Rule");
            Need(english == "FSR 4: if AMD offers it for this card. Otherwise FSR 3.1.","the English words: " + english);
            foreach (string code in Locale.Codes) {
                var l = new Locale(code,code);
                Need(l.Code == code,code + ": the locale runs in " + l.Code);
                string rule = l.T("fsr4Rule");
                Need(rule != "fsr4Rule" && rule.Length > 0 && (code == "en" || rule != english),code + ": the line translated");
                Need(rule.StartsWith("FSR 4",StringComparison.Ordinal) && rule.Contains("AMD") && rule.Contains("FSR 3.1"),code + ": FSR 4 first, AMD, FSR 3.1 (" + rule + ")");
                Need(rule.IndexOf('{') < 0 && rule.IndexOf('\n') < 0 && rule.IndexOf("  ",StringComparison.Ordinal) < 0,code + ": one plain line (" + rule + ")");
                foreach (var pair in l.Strings.Where(p => p.Key.StartsWith("fsr4",StringComparison.Ordinal)))
                    Need(pair.Value.IndexOf("9000",StringComparison.Ordinal) < 0 && pair.Value.IndexOf("RDNA",StringComparison.OrdinalIgnoreCase) < 0,code + ": " + pair.Key + " names a series (" + pair.Value + ")");
            }
        } finally { Environment.SetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch,before); }
        Console.WriteLine("fsr4Line43: the switch, FSR 4 from the version's major, the line and the reasons with and without it, the words in " + Locale.Codes.Length + " languages");
    }
}

internal sealed partial class Shell {
    internal static void Fsr4Line43WindowChecks(string home) {
        UiContext();
        Motion.Still = true;
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("fsr4Line43: " + what); };
        string before = Environment.GetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch);
        try {
            foreach (string code in Locale.Codes) {
                var shell = new Shell(home,new Preferences { onboarded = true, language = code },true);
                need(shell.locale.Code == code,code + ": the window runs in " + shell.locale.Code);
                string rule = shell.T("fsr4Rule"), loaded = GameMenu.Choice("fsr",code) + " 4.1.2 · " + shell.T("loadedLastSession");
                Func<string,int> lines = text => Logical(shell.stage).OfType<TextBlock>().Count(t => t.Text == text);
                Func<string> reasons = () => String.Join(" | ",Logical(shell.stage).OfType<TextBlock>().Where(t => t.Tag is Reason)
                    .Select(t => String.Join(",",((Reason)t.Tag).Keys)).Where(k => k.StartsWith("fsr4",StringComparison.Ordinal)).ToArray());
                Func<GraphicsSettings> fsr = () => { var g = GraphicsSettings.Defaults(); g.Upscaler = "fsr"; g.FrameGeneration = "off"; return g; };
                foreach (string mode in new[]{"1","0"}) {
                    bool on = mode == "1";
                    string at = " (KELVAROQ_FSR4_LINE=" + mode + ")";
                    Environment.SetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch,on ? null : "0");
                    BuildUpscaling(shell,"fsr4Line43","AMD Radeon RX 7900 XTX",0x1002,24,Fsr4Line43Checks.AmdCaps("4.1.2",true,null,24),fsr());
                    need(lines(loaded) >= 1,code + ": RX 7900 XTX, the version line (" + loaded + ")" + at);
                    need(lines(rule) == (on ? 0 : 1),code + ": RX 7900 XTX under FSR 4.1.2, the fixed line " + (on ? "left" : "said") + at);
                    need(reasons().Length == 0,code + ": RX 7900 XTX offered FSR 4, no reason (" + reasons() + ")" + at);
                    BuildUpscaling(shell,"fsr4Line43","AMD Radeon RX 7900 XTX",0x1002,24,null,fsr());
                    need(lines(rule) == 1,code + ": RX 7900 XTX before any game, the fixed line" + at);
                    BuildUpscaling(shell,"fsr4Line43","AMD Radeon RX 6600",0x1002,8,Fsr4Line43Checks.AmdCaps("3.1.6",false,"not_offered",8),fsr());
                    need(reasons() == (on ? "fsr4Here" : "fsr4Card") && lines(rule) == 0,code + ": RX 6600 not offered FSR 4, " + reasons() + at);
                    BuildUpscaling(shell,"fsr4Line43","NVIDIA GeForce RTX 4070",0x10de,12,null,fsr());
                    need(lines(rule) == 0,code + ": RTX 4070, no line" + at);
                }
            }
        } finally { Environment.SetEnvironmentVariable(ConfigReasons.Fsr4LineSwitch,before); }
        Console.WriteLine("fsr4Line43 (window): RX 7900 XTX under FSR 4.1.2 the version line alone, the fixed line before any game, an RX 6600 not offered"
            + " the configuration, nothing on an RTX 4070, test.42's lines at 0, in " + Locale.Codes.Length + " languages");
    }
}
}
