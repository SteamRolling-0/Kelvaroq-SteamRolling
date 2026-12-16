// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;

namespace Kelvaroq {
internal static class WheelZoomChecks {
    static void Need(bool ok,string what) { if (!ok) throw new InvalidOperationException("wheelZoom: " + what); }
    static bool Read(string text) { return GameMenu.WheelZoom(text); }
    internal static void Run() {
        Need(Read("[mouse]\nenabled = true\n"),"key absent: on");
        Need(Read(""),"no section: on");
        Need(!Read("[mouse]\nwheel_zoom = false\n"),"wheel_zoom = false: off");
        Need(Read("[mouse]\nwheel_zoom = true\n"),"wheel_zoom = true: on");

        string before = "[mouse]\nenabled = true\nwheel_invert = true\n";
        string after = GameMenu.WithSectionField(before,"mouse","wheel_zoom","false");
        Need(GameMenu.SectionField(after,"mouse","wheel_zoom") == "false" && !Read(after),"written: wheel_zoom = false");
        Need(GameMenu.Truthy(GameMenu.SectionField(after,"mouse","enabled"),false),"the write keeps enabled");
        Need(GameMenu.Truthy(GameMenu.SectionField(after,"mouse","wheel_invert"),false),"the write keeps wheel_invert");
        Need(Read(GameMenu.WithSectionField(after,"mouse","wheel_zoom","true")),"written back: on");

        foreach (string code in Locale.Codes) {
            var texts = GameMenu.Texts(code);
            string label, help;
            Need(texts.TryGetValue("menu.mouse.wheel_zoom",out label) && !String.IsNullOrWhiteSpace(label),code + ": label");
            Need(texts.TryGetValue("menu.mouse.wheel_zoom.help",out help) && !String.IsNullOrWhiteSpace(help),code + ": help");
            Need(!String.Equals(label.Trim(),help.Trim(),StringComparison.OrdinalIgnoreCase) && !help.StartsWith(label,StringComparison.OrdinalIgnoreCase),
                code + ": the help does not repeat the label");
        }
        Console.WriteLine("wheelZoom: absent reads on, false reads off, the write keeps the other [mouse] fields, seven languages name and explain the row");
    }
}
}
