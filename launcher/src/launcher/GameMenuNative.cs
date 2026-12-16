// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;

namespace Kelvaroq {
internal static partial class GameMenu {
    internal const string NativeSection = "keys.native";
    internal const string NativeComment = "# The native keyboard's own keys. A key not listed has its default.";
    internal const int PressureDefault = 0xA4;
    internal static bool NativeOn { get { return ContextsSwitch(Environment.GetEnvironmentVariable("KELVAROQ_NATIVE_KBM")); } }
    internal const bool NativeKbmDefault = false;

    internal static bool ReadNativeEnabled(string text) { return Truthy(SectionField(text,NativeSection,"enabled"),NativeKbmDefault); }
    internal static bool NativeEffective(string text) { return NativeOn && ReadNativeEnabled(text); }

    internal static int ReadPressure(string text) {
        int vk = PressureDefault;
        string section = "";
        foreach (string raw in (text ?? "").Split((char)10)) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim(); continue; }
            int eq = line.IndexOf('=');
            if (eq < 0 || section != NativeSection || !String.Equals(line.Substring(0,eq).Trim(),"pressure",StringComparison.OrdinalIgnoreCase)) continue;
            string word = line.Substring(eq + 1).Trim().Trim('"').Trim();
            if (word.Length == 0) { vk = 0; continue; }
            int parsed = ParseKey(word);
            vk = parsed != 0 ? parsed : PressureDefault;
        }
        return vk;
    }
    internal static string NativeText(int pressure) { return NativeText(pressure,NativeKbmDefault); }
    internal static string NativeText(int pressure,bool enabled) {
        if (pressure == PressureDefault && enabled == NativeKbmDefault) return null;
        var nl = ((char)10).ToString();
        string text = "[" + NativeSection + "]" + nl + NativeComment + nl;
        if (pressure != PressureDefault) {
            string name = pressure == 0 ? "" : KeyName(pressure) ?? ("0x" + pressure.ToString("X2"));
            text += "pressure = \"" + name + "\"" + nl;
        }
        if (enabled != NativeKbmDefault) text += "enabled = " + (enabled ? "true" : "false") + nl;
        return text;
    }
    internal static string WithNativeKeys(string before,int pressure) { return WithNativeKeys(before,pressure,ReadNativeEnabled(before)); }
    internal static string WithNativeEnabled(string before,bool enabled) { return WithNativeKeys(before,ReadPressure(before),enabled); }
    internal static string WithNativeKeys(string before,int pressure,bool enabled) {
        var nl = ((char)10).ToString();
        var lines = new List<string>();
        string section = "";
        foreach (string raw in (before ?? "").Replace(((char)13).ToString(),"").Split((char)10)) {
            string clean = raw.Split('#')[0].Trim();
            if (clean.StartsWith("[") && clean.EndsWith("]")) section = clean.Substring(1,clean.Length - 2).Trim();
            if (section == NativeSection) continue;
            lines.Add(raw);
        }
        while (lines.Count > 0 && lines[lines.Count - 1].Trim().Length == 0) lines.RemoveAt(lines.Count - 1);
        string text = NativeText(pressure,enabled);
        if (text != null) lines.Add(text);
        string all = String.Join(nl,lines);
        return all.Length == 0 || all.EndsWith(nl) ? all : all + nl;
    }
    internal static int[] KeyHolder(IList<int[][]> keys,int vk) {
        if (vk == 0) return null;
        for (int c = 0; c < keys.Count; c++) {
            if (keys[c] == null) continue;
            for (int a = 0; a < keys[c].Length; a++) if (keys[c][a].Contains(vk)) return new[]{c,a};
        }
        return null;
    }
    internal static int[][][] AllContextKeys(string text,bool contexts) {
        return Enumerable.Range(0,contexts ? Contexts.Length : 1).Select(c => ReadContextKeys(text,c)).ToArray();
    }

    internal static string KeysLabel(int[] pair) {
        var shown = pair.Where(k => k != 0).Select(KeyLabel).ToList();
        return shown.Count == 0 ? KeyLabel(0) : String.Join(", ",shown);
    }
    internal static List<KeyValuePair<string,string>> ControlMap(string code,int[][] keys,int pressure) {
        var lines = Enumerable.Range(0,Actions.Length).Select(a => new KeyValuePair<string,string>(Tr(code,"bind." + Actions[a]),KeysLabel(keys[a]))).ToList();
        lines.Add(new KeyValuePair<string,string>(Tr(code,"menu.keys.native.pressure"),KeyLabel(pressure)));
        return lines;
    }
}
}
