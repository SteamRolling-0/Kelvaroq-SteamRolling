// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;

namespace Kelvaroq {
internal sealed class MenuSetting {
    internal string Key, Label, About, When, Env;
    internal int Page;
    internal bool Untested;
    internal string[] Choices;
    internal bool NoReader { get { return About.Contains("no reader"); } }
}

internal static partial class GameMenu {
    internal static readonly string[] Tabs = {"menu.page.image","menu.page.upscaling","menu.page.raytracing","menu.page.game",
        "menu.page.panel","menu.page.controls","menu.page.language","menu.page.sound","about"};
    static readonly string[] Picture = {"resolution","frame_rate","scaling_mode","taa","motion_blur","motion_blur_limit","motion_blur_scale","gamma","sync_interval"};
    internal static readonly string[][] Missing = {
        new[]{"panel.lod_bias","panel.adapter","panel.toggles.4","panel.toggles.0","panel.toggles.3"},
        new string[0],
        new[]{"panel.toggles.1","panel.toggles.2"},
        new[]{"panel.skip_intro"},
    };
    internal static string MissingReason(string key) {
        switch (key) {
            case "panel.adapter": return "ui.adapter_missing";
            case "menu.prompts": return "ui.prompts_missing";
            case "panel.lod_bias": return "ui.lod_missing";
            case "panel.skip_intro": return "ui.intro_missing";
            default: return key.StartsWith("panel.toggles.",StringComparison.Ordinal) ? "ui.pass_missing" : "ui.unsupported";
        }
    }
    internal static readonly string[] Sections = {"pacing","graph","cpu","gpu","memory","config","pools"};
    internal const string BandSwitch = "KELVAROQ_F9_BAND";
    internal static bool BandEnabled { get { return Product.Enabled(BandSwitch); } }

    internal static bool SimpleTopCenter(string home) {
        return BandEnabled && OverlayKey.Field(home,"simple_top_center",true) == "true";
    }

    internal static readonly string[] Corners = {"top-left","top-right","bottom-left","bottom-right"};
    internal static readonly string[] BenchPositions = {"top-left","top-right","bottom-left","bottom-right","top-center","bottom-center"};
    internal static readonly string[] BenchSizes = {"compact","full"};
    internal static readonly int[] Scales = {50,75,100,125,150,175,200};
    internal static int ScaleOf(string said) {
        int v;
        if (said == null || !int.TryParse(said.Trim().Trim('"').TrimEnd('%'),System.Globalization.NumberStyles.Integer,System.Globalization.CultureInfo.InvariantCulture,out v)) v = 100;
        v = Math.Max(50,Math.Min(200,v));
        return Scales.OrderBy(s => Math.Abs(s - v)).ThenBy(s => s).First();
    }
    internal static void PanelSizeChecks() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("panelSize: " + what); };
        need(ScaleOf(null) == 100 && ScaleOf("100") == 100 && ScaleOf("125%") == 125 && ScaleOf("\"150\"") == 150 && ScaleOf("1.5") == 100 && ScaleOf("large") == 100,"the scale's words");
        need(ScaleOf("300") == 200 && ScaleOf("10") == 50 && ScaleOf("88") == 100 && ScaleOf("87") == 75 && ScaleOf("112") == 100 && ScaleOf("113") == 125,"the scale's bounds and steps");
        need(Scales.SequenceEqual(new[]{50,75,100,125,150,175,200}) && BenchSizes.SequenceEqual(new[]{"compact","full"})
            && BenchPositions.SequenceEqual(new[]{"top-left","top-right","bottom-left","bottom-right","top-center","bottom-center"}),"the engine's words");
        foreach (string code in Locale.Codes)
            foreach (string key in new[]{"panel.scale","panel.help.scale","panel.bench_size","panel.bench_sizes.0","panel.bench_sizes.1","panel.help.bench_size",
                                         "panel.bench_position","panel.centers.0","panel.centers.1"})
                need(!String.IsNullOrEmpty(Tr(code,key)) && Tr(code,key) != key,key + " in " + code);
        Console.WriteLine("panelSize: the scale as the engine reads it, the benchmark panel's places and sizes, the rows' words in every language");
    }
    internal static readonly string[] Presets = {"default","recommended","j","k","l","m"};
    internal static readonly int[] Limits = {0,4096,5120,6144,7168,8192,9216,10240,11264,12288,13312,14336,15360,16384};
    internal static readonly string[] Consoles = {null,"series-x","series-s"};

    static readonly Dictionary<string,Dictionary<string,string>> tables = new Dictionary<string,Dictionary<string,string>>();
    internal static Dictionary<string,string> Texts(string code) { return Table(code); }
    static Dictionary<string,string> Table(string code) {
        Dictionary<string,string> t;
        if (tables.TryGetValue(code,out t)) return t;
        t = new Dictionary<string,string>();
        var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("menu-" + code + ".json");
        if (stream != null)
            using (var r = new StreamReader(stream,Encoding.UTF8)) Flatten(Files.Json.Deserialize<Dictionary<string,object>>(r.ReadToEnd()),"",t);
        using (var extra = Assembly.GetExecutingAssembly().GetManifestResourceStream("regeneration.json"))
        using (var reader = new StreamReader(extra,Encoding.UTF8)) {
            var words = Files.Json.Deserialize<Dictionary<string,object>>(reader.ReadToEnd());
            Flatten(words.Get(code) as Dictionary<string,object>,"",t);
        }
        tables[code] = t;
        return t;
    }
    static void Flatten(Dictionary<string,object> d,string prefix,Dictionary<string,string> into) {
        if (d == null) return;
        foreach (var pair in d) {
            string key = prefix + pair.Key;
            var child = pair.Value as Dictionary<string,object>;
            var list = pair.Value as ArrayList;
            if (child != null) Flatten(child,key + ".",into);
            else if (list != null) for (int i = 0; i < list.Count; i++) into[key + "." + i] = Convert.ToString(list[i]);
            else if (pair.Value != null) into[key] = Convert.ToString(pair.Value);
        }
    }
    internal static string Text(string code,string key) {
        string v;
        if (Table(code).TryGetValue(key,out v)) return v;
        return Table("en").TryGetValue(key,out v) ? v : null;
    }
    internal static string Tr(string code,string key) { return Text(code,key) ?? key; }
    internal static string Format(string text,params string[] args) {
        for (int i = 0; i < args.Length; i++) text = text.Replace("{" + i + "}",args[i]);
        return text;
    }
    internal static string RateLabel(string code,bool about,bool displayed) {
        if (displayed) return Tr(code,about ? "panel.help.title.1" : "panel.title_labels.1");
        return Tr(code,about ? "panel.help.base_rate" : "panel.base_rate");
    }
    internal static string Label(MenuSetting s,string code,bool about) {
        if (s.Key == "frame_rate") return RateLabel(code,about,GraphicsSettings.DisplayedCap);
        int at = Array.IndexOf(Picture,s.Key);
        string id = at >= 0 ? (about ? "panel.help.title." : "panel.title_labels.") + at : "title." + s.Key + (about ? ".about" : ".label");
        string found = Text(code,id);
        if (found != null) return found;
        string key = null;
        switch (s.Key) {
            case "upscaler": key = about ? "ui.help.upscaler" : "panel.upscaler"; break;
            case "upscaler_mode": key = about ? "ui.help.scale" : "ui.scale"; break;
            case "render_scale": key = about ? "ui.help.render_scale" : "ui.render_scale"; break;
            case "upscaler_sharpening": key = about ? "ui.help.sharpen" : "panel.sharpen"; break;
            case "frame_generation": key = about ? "ui.help.fg" : "panel.frame_generation"; break;
            case "frame_generator": key = about ? "ui.help.generator" : "ui.generator"; break;
            case "reflex": key = about ? "panel.help.reflex" : "panel.reflex"; break;
            case "texture_detail": key = about ? "ui.help.texture" : "ui.texture"; break;
        }
        return key != null ? Tr(code,key) : about ? s.About : s.Label;
    }
    internal static string Choice(string text,string code) {
        if (text == "on" || text == "off") return Tr(code,text);
        if (text == "dlss" || text == "fsr") return text.ToUpperInvariant();
        if (text == "xess") return "XeSS";
        string word = Text(code,"choice." + text.Replace(' ','_'));
        if (word != null) return word;
        double n;
        if (code != "en" && text.Contains(".") && Double.TryParse(text,System.Globalization.NumberStyles.Float,System.Globalization.CultureInfo.InvariantCulture,out n)) return text.Replace('.',',');
        return text;
    }

    internal static readonly string[] Actions = {"A","B","X","Y","LB","RB","LT","RT","LS","RS","View","Menu","DpadUp","DpadDown","DpadLeft","DpadRight",
        "MoveUp","MoveDown","MoveLeft","MoveRight","LookUp","LookDown","LookLeft","LookRight"};
    internal static readonly string[] Groups = {"face","shoulders","buttons","dpad","move","look"};
    internal static string GroupOf(int action) { return Groups[action / 4]; }
    static readonly int[][] Defaults = {
        new[]{0x0D,0x20}, new[]{0x08,0xA2}, new[]{0x113,0}, new[]{0x121,0}, new[]{0x09,0x05}, new[]{0x110,0x06}, new[]{0x02,0}, new[]{0x01,0},
        new[]{0xA0,0}, new[]{0x12E,0x04}, new[]{0x12F,0}, new[]{0x1B,0x119},
        new[]{0x26,0}, new[]{0x28,0}, new[]{0x25,0x0E}, new[]{0x27,0x0F},
        new[]{0x111,0}, new[]{0x11F,0}, new[]{0x11E,0}, new[]{0x120,0}, new[]{0x117,0}, new[]{0x125,0}, new[]{0x124,0}, new[]{0x126,0} };
    static readonly Dictionary<int,char> Qwerty = new Dictionary<int,char> {
        {0x10,'Q'},{0x11,'W'},{0x12,'E'},{0x13,'R'},{0x15,'Y'},{0x19,'P'},{0x17,'I'},{0x1E,'A'},{0x1F,'S'},{0x20,'D'},{0x21,'F'},{0x22,'G'},{0x23,'H'},{0x24,'J'},
        {0x25,'K'},{0x26,'L'},{0x2C,'Z'},{0x2D,'X'},{0x2E,'C'},{0x2F,'V'} };
    [DllImport("user32.dll")] static extern uint MapVirtualKeyW(uint code,uint type);
    static readonly int[] Classic = {0x0D,0x08,0x12D,0x115,0x110,0x112,0x12C,0x12E,0x121,0x123,0x09,0x1B,0x26,0x28,0x25,0x27,
        0x111,0x11F,0x11E,0x120,0x117,0x125,0x124,0x126};
    static int DefaultKey(int i,int slot) { return Place(Defaults[i][slot]); }
    static int Place(int d) {
        if (d < 0x100) return d;
        int scan = d - 0x100;
        int vk = (int)(MapVirtualKeyW((uint)scan,1) & 0xFF);
        if (vk != 0 && KeyName(vk) != null) return vk;
        char c; return Qwerty.TryGetValue(scan,out c) ? c : 0;
    }
    internal static int[][] DefaultKeys() { return Enumerable.Range(0,Actions.Length).Select(i => new[]{DefaultKey(i,0),DefaultKey(i,1)}).ToArray(); }
    internal static int[][] ClassicKeys() { return Enumerable.Range(0,Actions.Length).Select(i => new[]{Place(Classic[i]),0}).ToArray(); }
    internal static int LayoutOf(int[][] keys) {
        if (SameKeys(keys,ClassicKeys())) return 0;
        return SameKeys(keys,DefaultKeys()) ? 1 : -1;
    }
    static bool SameKeys(int[][] a,int[][] b) {
        return a.Length == b.Length && Enumerable.Range(0,a.Length).All(i => a[i][0] == b[i][0] && a[i][1] == b[i][1]);
    }
    internal static string WithLayout(string before,int layout) {
        string text = layout == 1 ? WithSectionField(before,"mouse","enabled","true") : before;
        return WithKeys(text,layout == 1 ? DefaultKeys() : ClassicKeys());
    }
    static readonly Dictionary<int,string> Names = new Dictionary<int,string> {
        {0x08,"Backspace"},{0x09,"Tab"},{0x0C,"Clear"},{0x0D,"Enter"},{0x13,"Pause"},{0x14,"CapsLock"},{0x1B,"Esc"},{0x20,"Space"},{0x21,"PageUp"},{0x22,"PageDown"},
        {0x23,"End"},{0x24,"Home"},{0x25,"Left"},{0x26,"Up"},{0x27,"Right"},{0x28,"Down"},{0x2D,"Insert"},{0x2E,"Delete"},
        {0x60,"Numpad0"},{0x61,"Numpad1"},{0x62,"Numpad2"},{0x63,"Numpad3"},{0x64,"Numpad4"},{0x65,"Numpad5"},{0x66,"Numpad6"},{0x67,"Numpad7"},{0x68,"Numpad8"},{0x69,"Numpad9"},
        {0x6A,"NumpadMultiply"},{0x6B,"NumpadAdd"},{0x6D,"NumpadSubtract"},{0x6E,"NumpadDecimal"},{0x6F,"NumpadDivide"},
        {0x70,"F1"},{0x71,"F2"},{0x72,"F3"},{0x73,"F4"},{0x74,"F5"},{0x75,"F6"},{0x76,"F7"},{0x77,"F8"},{0x78,"F9"},{0x79,"F10"},
        {0x7B,"F12"},{0x7C,"F13"},{0x7D,"F14"},{0x7E,"F15"},{0x7F,"F16"},{0x80,"F17"},{0x81,"F18"},{0x82,"F19"},{0x83,"F20"},{0x84,"F21"},{0x85,"F22"},{0x86,"F23"},{0x87,"F24"},
        {0x90,"NumLock"},{0x91,"ScrollLock"},{0xA0,"LShift"},{0xA1,"RShift"},{0xA2,"LCtrl"},{0xA3,"RCtrl"},{0xA4,"LAlt"},{0xA5,"RAlt"},
        {0xBA,"Semicolon"},{0xBB,"Equals"},{0xBC,"Comma"},{0xBD,"Minus"},{0xBE,"Period"},{0xBF,"Slash"},{0xC0,"Backquote"},
        {0x01,"Mouse1"},{0x02,"Mouse2"},{0x04,"Mouse3"},{0x05,"Mouse4"},{0x06,"Mouse5"},{0x0E,"WheelUp"},{0x0F,"WheelDown"},{0xDB,"LeftBracket"},{0xDC,"Backslash"},{0xDD,"RightBracket"},{0xDE,"Quote"},{0xDF,"Oem8"},{0xE2,"Oem102"} };
    static readonly Dictionary<string,int> Aliases = new Dictionary<string,int>(StringComparer.OrdinalIgnoreCase) {
        {"Escape",0x1B},{"Return",0x0D},{"Back",0x08},{"Shift",0xA0},{"Ctrl",0xA2},{"Control",0xA2},{"Alt",0xA4},{"RightShift",0xA1},{"RightCtrl",0xA3},{"RightAlt",0xA5},{"AltGr",0xA5},{"Grave",0xC0} };
    internal static string KeyName(int vk) {
        if ((vk >= '0' && vk <= '9') || (vk >= 'A' && vk <= 'Z')) return ((char)vk).ToString();
        string n; return Names.TryGetValue(vk,out n) ? n : null;
    }
    internal static int ParseKey(string word) {
        word = (word ?? "").Trim();
        int vk = 0;
        if (word.Length == 1 && Char.IsLetterOrDigit(word[0]) && word[0] < 128) vk = Char.ToUpperInvariant(word[0]);
        else if (word.StartsWith("0x",StringComparison.OrdinalIgnoreCase)) { if (!Int32.TryParse(word.Substring(2),System.Globalization.NumberStyles.HexNumber,null,out vk)) vk = 0; }
        else {
            var named = Names.FirstOrDefault(p => String.Equals(p.Value,word,StringComparison.OrdinalIgnoreCase));
            if (named.Value != null) vk = named.Key; else if (!Aliases.TryGetValue(word,out vk)) vk = 0;
        }
        return vk != 0x7A && KeyName(vk) != null ? vk : 0;
    }
    internal static string KeyLabel(int vk) {
        switch (vk) {
            case 0: return "—";
            case 0x01: return "Left Click"; case 0x02: return "Right Click"; case 0x04: return "Middle Click"; case 0x05: return "Mouse 4"; case 0x06: return "Mouse 5";
            case 0x0E: return "Wheel Up"; case 0x0F: return "Wheel Down";
            case 0x14: return "Caps Lock"; case 0x21: return "Page Up"; case 0x22: return "Page Down";
            case 0x6A: return "Num *"; case 0x6B: return "Num +"; case 0x6D: return "Num -"; case 0x6E: return "Num ."; case 0x6F: return "Num /";
            case 0x90: return "Num Lock"; case 0x91: return "Scroll Lock";
            case 0xA0: return "Left Shift"; case 0xA1: return "Right Shift"; case 0xA2: return "Left Ctrl"; case 0xA3: return "Right Ctrl"; case 0xA4: return "Left Alt"; case 0xA5: return "Right Alt";
        }
        if (vk >= 0x60 && vk <= 0x69) return "Num " + (vk - 0x60);
        if (vk >= 0x70 && vk <= 0x87) return "F" + (vk - 0x6F);
        if (vk >= 0xBA) {
            uint c = MapVirtualKeyW((uint)vk,2) & 0xFFFF;
            if (c > 32 && !Char.IsControl((char)c)) return Char.ToUpper((char)c).ToString();
        }
        return KeyName(vk) ?? ("0x" + vk.ToString("X2"));
    }
    internal static string Reserved(int vk,int panel) {
        if ((vk == panel && vk != 0) || vk == 0x78 || vk == 0x79) return "panel";
        if (vk == 0x7A) return "window";
        return KeyName(vk) == null ? "system" : null;
    }
    internal static int[][] ReadKeys(string text) {
        var keys = DefaultKeys();
        string section = "";
        foreach (string raw in (text ?? "").Split((char)10)) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim(); continue; }
            int eq = line.IndexOf('=');
            if (section != "keys" || eq < 0) continue;
            int action = Array.FindIndex(Actions,a => String.Equals(a,line.Substring(0,eq).Trim(),StringComparison.OrdinalIgnoreCase));
            if (action < 0) continue;
            var pair = new[]{0,0};
            var words = line.Substring(eq + 1).Trim().Trim('"').Split(',');
            for (int n = 0; n < Math.Min(2,words.Length); n++) { int vk = ParseKey(words[n]); if (vk != 0 && !pair.Contains(vk)) pair[n] = vk; }
            keys[action] = pair;
        }
        return keys;
    }
    internal static string KeysText(int[][] keys) {
        var nl = ((char)10).ToString();
        var t = new StringBuilder("[keys]" + nl +
            "# The keyboard's stand-in pad (the title sees it while no pad is connected):" + nl +
            "# action = \"key, key\" (two keys at most). An action not listed has its default keys." + nl);
        var d = DefaultKeys();
        for (int a = 0; a < Actions.Length; a++) {
            if (keys[a][0] == d[a][0] && keys[a][1] == d[a][1]) continue;
            t.Append(Actions[a] + " = \"" + String.Join(", ",keys[a].Select(k => k == 0 ? "" : KeyName(k) ?? ("0x" + k.ToString("X2")))) + "\"" + nl);
        }
        return t.ToString();
    }
    internal static string WithKeys(string before,int[][] keys) {
        var nl = ((char)10).ToString();
        var lines = new List<string>();
        string section = "";
        foreach (string raw in (before ?? "").Replace(((char)13).ToString(),"").Split((char)10)) {
            string clean = raw.Split('#')[0].Trim();
            if (clean.StartsWith("[") && clean.EndsWith("]")) section = clean.Substring(1,clean.Length - 2).Trim();
            if (section == "keys") continue;
            lines.Add(raw);
        }
        while (lines.Count > 0 && lines[lines.Count - 1].Trim().Length == 0) lines.RemoveAt(lines.Count - 1);
        lines.Add(KeysText(keys));
        return String.Join(nl,lines);
    }
    internal static readonly double[] MouseSteps = {0.25,0.4,0.5,0.65,0.8,1,1.25,1.5,2,2.5,3,4,6};
    internal static string SectionField(string text,string section,string name) {
        string at = "", found = null;
        foreach (string raw in (text ?? "").Replace(((char)13).ToString(),"").Split((char)10)) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { at = line.Substring(1,line.Length - 2).Trim(); continue; }
            int eq = line.IndexOf('=');
            if (at == section && eq > 0 && String.Equals(line.Substring(0,eq).Trim(),name,StringComparison.OrdinalIgnoreCase)) found = line.Substring(eq + 1).Trim().Trim('"');
        }
        return found;
    }
    internal static string WithSectionField(string before,string section,string name,string value,params string[] comment) {
        var nl = ((char)10).ToString();
        var lines = (before ?? "").Replace(((char)13).ToString(),"").Split((char)10).ToList();
        string at = ""; int sectionEnd = -1; bool done = false;
        for (int i = 0; i < lines.Count; i++) {
            string line = lines[i].Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { at = line.Substring(1,line.Length - 2).Trim(); if (at == section) sectionEnd = i + 1; continue; }
            if (at != section || lines[i].Trim().Length == 0) continue;
            sectionEnd = i + 1;
            int eq = line.IndexOf('=');
            if (eq > 0 && String.Equals(line.Substring(0,eq).Trim(),name,StringComparison.OrdinalIgnoreCase)) {
                int hash = lines[i].IndexOf('#');
                lines[i] = name + " = " + value + (hash > 0 ? " " + lines[i].Substring(hash).TrimEnd() : "");
                done = true;
            }
        }
        if (!done) {
            if (sectionEnd < 0) {
                while (lines.Count > 0 && lines[lines.Count - 1].Trim().Length == 0) lines.RemoveAt(lines.Count - 1);
                if (lines.Count > 0) lines.Add("");
                lines.Add("[" + section + "]"); sectionEnd = lines.Count;
            }
            lines.InsertRange(sectionEnd,(comment ?? new string[0]).Concat(new[]{name + " = " + value}));
        }
        string text = String.Join(nl,lines);
        return text.EndsWith(nl) ? text : text + nl;
    }
    internal static bool WheelZoom(string overlayText) { return Truthy(SectionField(overlayText,"mouse","wheel_zoom"),true); }
    internal static bool Truthy(string value,bool otherwise) {
        if (value == null) return otherwise;
        string v = value.Trim().ToLowerInvariant();
        if (v == "true" || v == "on" || v == "1" || v == "yes") return true;
        if (v == "false" || v == "off" || v == "0" || v == "no") return false;
        return otherwise;
    }

    internal static readonly string[] PadButtons = {"A","B","X","Y","LB","RB","LT","RT","LS","RS","View","Menu","DPadUp","DPadDown","DPadLeft","DPadRight"};
    internal static readonly string[] PadPlayStation = {"Cross","Circle","Square","Triangle","L1","R1","L2","R2","L3","R3","Create","Options"};
    static readonly KeyValuePair<string,int>[] PadAliases = {
        new KeyValuePair<string,int>("Cross",0), new KeyValuePair<string,int>("Circle",1), new KeyValuePair<string,int>("Square",2), new KeyValuePair<string,int>("Triangle",3),
        new KeyValuePair<string,int>("L1",4), new KeyValuePair<string,int>("R1",5), new KeyValuePair<string,int>("L2",6), new KeyValuePair<string,int>("R2",7),
        new KeyValuePair<string,int>("L3",8), new KeyValuePair<string,int>("R3",9), new KeyValuePair<string,int>("Create",10), new KeyValuePair<string,int>("Share",10),
        new KeyValuePair<string,int>("Touchpad",10), new KeyValuePair<string,int>("Options",11) };
    internal static int PadIndex(string name) {
        string n = (name ?? "").Trim().Trim('"','\'').Trim();
        for (int i = 0; i < PadButtons.Length; i++) if (String.Equals(PadButtons[i],n,StringComparison.OrdinalIgnoreCase)) return i;
        foreach (var a in PadAliases) if (String.Equals(a.Key,n,StringComparison.OrdinalIgnoreCase)) return a.Value;
        return -1;
    }
    internal static int[] ReadPad(string text) {
        var map = Enumerable.Range(0,PadButtons.Length).ToArray();
        string section = "";
        foreach (string raw in (text ?? "").Replace(((char)13).ToString(),"").Split((char)10)) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim(); continue; }
            if (section != "pad") continue;
            int eq = line.IndexOf('=');
            if (eq < 0) continue;
            int from = PadIndex(line.Substring(0,eq)), to = PadIndex(line.Substring(eq + 1));
            if (from >= 0 && to >= 0) map[from] = to;
        }
        return map;
    }
    const string PadHead = "# The real pad's buttons: <button pressed> = \"<console button the game gets>\"; absent: its own.";
    static readonly string[] PadHeads = { PadHead,
        "# The controller's buttons: physical button = \"console button it plays\". A swap is two lines (A = \"B\", B = \"A\").",
        "# Names: A B X Y LB RB LT RT LS RS View Menu DPadUp DPadDown DPadLeft DPadRight (or Cross Circle Square Triangle",
        "# L1 R1 L2 R2 L3 R3 Create Options). A button not listed plays its own; no line at all: the defaults." };
    static bool PadButtonKey(string key) {
        return PadIndex(key) >= 0 || String.Equals((key ?? "").Trim().Trim('"','\'').Trim(),"PS",StringComparison.OrdinalIgnoreCase);
    }
    internal static string WithPad(string before,int[] map) {
        var nl = ((char)10).ToString();
        var lines = new List<string>();
        var kept = new List<string>();
        var comments = new List<string>();
        string section = "";
        foreach (string raw in (before ?? "").Replace(((char)13).ToString(),"").Split((char)10)) {
            string clean = raw.Split('#')[0].Trim();
            if (clean.StartsWith("[") && clean.EndsWith("]")) {
                if (section == "pad") { kept.AddRange(comments); comments.Clear(); }
                section = clean.Substring(1,clean.Length - 2).Trim();
                if (section == "pad") continue;
            }
            if (section != "pad") { lines.Add(raw); continue; }
            if (clean.Length == 0) {
                if (raw.Trim().Length > 0 && !PadHeads.Contains(raw.Trim())) comments.Add(raw);
                continue;
            }
            int eq = clean.IndexOf('=');
            if (eq >= 0 && PadButtonKey(clean.Substring(0,eq))) { comments.Clear(); continue; }
            kept.AddRange(comments); comments.Clear();
            kept.Add(raw);
        }
        kept.AddRange(comments);
        while (lines.Count > 0 && lines[lines.Count - 1].Trim().Length == 0) lines.RemoveAt(lines.Count - 1);
        if (lines.Count > 0) lines.Add("");
        lines.Add("[pad]");
        lines.Add(PadHead);
        for (int i = 0; i < map.Length; i++) if (map[i] != i) lines.Add(PadButtons[i] + " = \"" + PadButtons[map[i]] + "\"");
        lines.AddRange(kept);
        return String.Join(nl,lines) + nl;
    }

    internal static readonly string[] MenuOpenWays = {"auto","guide","view_menu","off"};
    internal static readonly string[] MenuOpenComment = {
        "# The layer's menu from a pad: auto (the PS or Home button held 0.5 s; View and Menu held together 1 s on",
        "# the pads whose guide button the engine may not get, such as Xbox pads), guide, view_menu or off." };
    internal static int ReadPadMenuOpen(string text) {
        int way = 0;
        string section = "";
        foreach (string raw in (text ?? "").Replace(((char)13).ToString(),"").Split((char)10)) {
            string line = raw.Split('#')[0].Trim();
            if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1,line.Length - 2).Trim(); continue; }
            int eq = line.IndexOf('=');
            if (section != "pad" || eq < 0 || line.Substring(0,eq).Trim() != "menu_open") continue;
            string word = line.Substring(eq + 1).Trim().Trim('"').Trim();
            int at = Array.FindIndex(MenuOpenWays,w => String.Equals(w,word,StringComparison.OrdinalIgnoreCase));
            if (at >= 0) way = at;
        }
        return way;
    }
    internal static string WithPadMenuOpen(string before,int way) {
        bool has = SectionField(before,"pad","menu_open") != null;
        return WithSectionField(before,"pad","menu_open","\"" + MenuOpenWays[way] + "\"",has ? new string[0] : MenuOpenComment);
    }
    internal static void Bind(int[][] keys,int action,int slot,int vk) {
        int old = keys[action][slot];
        for (int a = 0; a < keys.Length; a++)
            for (int s = 0; s < 2; s++)
                if (keys[a][s] == vk && !(a == action && s == slot)) keys[a][s] = a == action ? 0 : old;
        keys[action][slot] = vk;
    }
}
}
