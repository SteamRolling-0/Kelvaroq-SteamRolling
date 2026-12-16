// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static partial class GameMenu {
    internal static readonly string[] Contexts = {"on_foot","vehicle","boat","aircraft","passenger","menu"};
    internal const string ContextComment = "# The keys in this context. An action not listed has the context's default keys.";
    internal static bool ContextsSwitch(string value) {
        if (value == null) return true;
        string v = value.Trim();
        return v != "0" && !String.Equals(v,"off",StringComparison.OrdinalIgnoreCase);
    }
    internal static bool ContextsOn { get { return ContextsSwitch(Environment.GetEnvironmentVariable("KELVAROQ_KEY_CONTEXTS")); } }

    static readonly int[][] Driving = {
        new[]{0x20,0x0D}, new[]{0x123,0x08}, new[]{0x113,0}, new[]{0x121,0},
        new[]{0x02,0x09}, new[]{0x01,0x06}, new[]{0x11F,0}, new[]{0x111,0},
        new[]{0x122,0xA0}, new[]{0x12E,0x04}, new[]{0x12F,0}, new[]{0x1B,0x119},
        new[]{0x26,0}, new[]{0x28,0}, new[]{0x25,0x0E}, new[]{0x27,0x0F},
        new[]{0xA0,0xA1}, new[]{0xA2,0xA3}, new[]{0x11E,0}, new[]{0x120,0},
        new[]{0x117,0}, new[]{0x125,0}, new[]{0x124,0}, new[]{0x126,0} };
    static readonly int[][] Flying = {
        new[]{0x0D,0}, new[]{0x120,0}, new[]{0x11E,0}, new[]{0x121,0},
        new[]{0x02,0x09}, new[]{0x01,0x20}, new[]{0x11F,0}, new[]{0x111,0},
        new[]{0x122,0}, new[]{0x12E,0x04}, new[]{0x12F,0}, new[]{0x1B,0x119},
        new[]{0x26,0}, new[]{0x28,0}, new[]{0x25,0x0E}, new[]{0x27,0x0F},
        new[]{0xA0,0x68}, new[]{0xA2,0x65}, new[]{0x110,0x64}, new[]{0x112,0x66},
        new[]{0x117,0}, new[]{0x125,0}, new[]{0x124,0}, new[]{0x126,0} };
    internal static int[][] ContextTable(int context) {
        int[][] table;
        switch (context) {
            case 1: case 2: table = Driving; break;
            case 3: table = Flying; break;
            default: table = Defaults; break;
        }
        var copy = table.Select(pair => pair.ToArray()).ToArray();
        if (context == 5) { copy[4] = new[]{0x110,0x09}; copy[5] = new[]{0x112,0x06}; }
        return copy;
    }
    internal static int[][] ContextDefaults(int context) {
        return ContextTable(context).Select(pair => new[]{Place(pair[0]),Place(pair[1])}).ToArray();
    }
    internal static char QwertyLetter(int scan) { char c; return Qwerty.TryGetValue(scan,out c) ? c : '\0'; }
    internal static int KeyAtPlace(int scan) { return Place(0x100 + scan); }

    internal static string ContextSection(int context) { return context == 0 ? "keys" : "keys." + Contexts[context]; }
    internal static int ContextOfSection(string name) {
        string n = (name ?? "").Trim();
        if (n == "keys") return 0;
        if (!n.StartsWith("keys.",StringComparison.Ordinal)) return -1;
        string word = n.Substring(5).Trim();
        for (int c = 1; c < Contexts.Length; c++) if (Contexts[c] == word) return c;
        return -1;
    }
    internal static int[][] ReadContextKeys(string text,int context) {
        if (context == 0) return ReadKeys(text);
        var keys = ContextDefaults(context);
        string section = "";
        foreach (string raw in (text ?? "").Split((char)10)) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim(); continue; }
            int eq = line.IndexOf('=');
            if (eq < 0 || ContextOfSection(section) != context) continue;
            string name = line.Substring(0,eq).Trim();
            int action = Array.FindIndex(Actions,a => String.Equals(a,name,StringComparison.OrdinalIgnoreCase));
            if (action < 0) continue;
            var pair = new[]{0,0};
            var words = line.Substring(eq + 1).Trim().Trim('"').Split(',');
            for (int n = 0; n < Math.Min(2,words.Length); n++) { int vk = ParseKey(words[n]); if (vk != 0 && !pair.Contains(vk)) pair[n] = vk; }
            keys[action] = pair;
        }
        return keys;
    }
    internal static string ContextText(int[][] keys,int context) {
        if (context == 0) return KeysText(keys);
        var nl = ((char)10).ToString();
        var d = ContextDefaults(context);
        var t = new StringBuilder();
        for (int a = 0; a < Actions.Length; a++) {
            if (keys[a][0] == d[a][0] && keys[a][1] == d[a][1]) continue;
            t.Append(Actions[a] + " = \"" + String.Join(", ",keys[a].Select(k => k == 0 ? "" : KeyName(k) ?? ("0x" + k.ToString("X2")))) + "\"" + nl);
        }
        return t.Length == 0 ? null : "[" + ContextSection(context) + "]" + nl + ContextComment + nl + t.ToString();
    }
    internal static string WithContextKeys(string before,int[][] keys,int context) {
        if (context == 0) return WithKeys(before,keys);
        var nl = ((char)10).ToString();
        var lines = new List<string>();
        string section = "";
        foreach (string raw in (before ?? "").Replace(((char)13).ToString(),"").Split((char)10)) {
            string clean = raw.Split('#')[0].Trim();
            if (clean.StartsWith("[") && clean.EndsWith("]")) section = clean.Substring(1,clean.Length - 2).Trim();
            if (ContextOfSection(section) == context) continue;
            lines.Add(raw);
        }
        while (lines.Count > 0 && lines[lines.Count - 1].Trim().Length == 0) lines.RemoveAt(lines.Count - 1);
        string text = ContextText(keys,context);
        if (text != null) lines.Add(text);
        string all = String.Join(nl,lines);
        return all.Length == 0 || all.EndsWith(nl) ? all : all + nl;
    }
}
}
