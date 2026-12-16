// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;

namespace Kelvaroq {
internal static class InterfaceLanguages {
    internal static readonly bool Extended = Environment.GetEnvironmentVariable("KELVAROQ_LANGS_39") != "0";
    internal static readonly string[] Bundled = {"en","fr","es","de","it","pt-BR","ru","pl","zh-CN"};
    static readonly string[] Native = {"English","Français","Español","Deutsch","Italiano","Português (Brasil)","Русский","Polski","简体中文"};
    internal static readonly string[] Codes = Extended ? Bundled : Bundled.Take(7).ToArray();
    internal static readonly string[] Names = Native.Take(Codes.Length).ToArray();

    internal static string Match(string tag) {
        if (String.IsNullOrWhiteSpace(tag)) return null;
        string[] parts = tag.Trim().ToLowerInvariant().Split('-','_');
        string primary = parts[0];
        if (primary == "zh" && parts.Length > 1 && parts[1] != "cn" && parts[1] != "sg" && parts[1] != "hans")
            return null;
        return Codes.FirstOrDefault(c => String.Equals(c.Split('-')[0],primary,StringComparison.OrdinalIgnoreCase));
    }
}
}
