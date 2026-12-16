// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class GpuFamily {
    internal static int Series(int engine,int? device,string name) {
        if (engine >= 20) return engine;
        int byDevice = device.HasValue ? OfDevice(device.Value) : 0;
        if (byDevice > 0) return byDevice;
        int byName = OfName(name);
        return byName > 0 ? byName : 20;
    }
    internal static int OfDevice(int device) {
        if (device >= 0x1E00 && device <= 0x1FFF || device >= 0x2180 && device <= 0x21FF) return 20;
        if (device >= 0x2200 && device <= 0x22FF || device >= 0x2400 && device <= 0x25FF) return 30;
        if (device >= 0x2680 && device <= 0x28FF) return 40;
        if (device >= 0x2900 && device <= 0x29FF || device >= 0x2B80 && device <= 0x2FFF) return 50;
        return 0;
    }
    internal static int OfName(string name) {
        string n = name ?? "";
        const RegexOptions i = RegexOptions.IgnoreCase | RegexOptions.CultureInvariant;
        if (Regex.IsMatch(n,@"\bQuadro\s+RTX\b",i)) return 20;
        if (Regex.IsMatch(n,@"\bRTX\s+A\d{3,4}\b",i)) return 30;
        if (Regex.IsMatch(n,@"\bAda\b",i)) return 40;
        if (Regex.IsMatch(n,@"\bBlackwell\b",i)) return 50;
        if (Regex.IsMatch(n,@"\bRTX\s+PRO\b",i)) return 0;
        var m = Regex.Match(n,@"\bRTX\s*([2-9])0\d{2}\b",i);
        return m.Success ? (m.Groups[1].Value[0] - '0') * 10 : 0;
    }
    internal static int OfTier(string tier) {
        int s;
        return tier != null && tier.StartsWith("rtx",StringComparison.Ordinal) && Int32.TryParse(tier.Substring(3),out s) && s >= 20 ? s : 0;
    }
}
}
