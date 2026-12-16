// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class XefgMfg {
    internal const string Field = "xefg_mfg";
    internal const string Env = "KELVAROQ_XEFG_MFG";
    internal const string MenuKey = "menu.xefg_mfg";
    internal static readonly string[] Multipliers = {"3x","4x"};

    internal static bool On(GraphicsSettings g) { object v = g.Field(Field); return !(v is bool) || (bool)v; }
    internal static void Set(GraphicsSettings g,bool on) { g.SetField(Field,on ? null : (object)false); }
    internal static bool ByDefault(GraphicsSettings g) { return g.Field(Field) == null; }
    internal static string Lock(string variable,string forcedText) { return MfgUnlocker.Forced(variable) == null ? null : GameMenu.Format(forcedText,Env); }
    internal static bool? ForcedOn(string value) {
        string v = (MfgUnlocker.Forced(value) ?? "").ToLowerInvariant();
        if (v == "0" || v == "off" || v == "false" || v == "no") return false;
        if (v == "1" || v == "on" || v == "true" || v == "yes") return true;
        return null;
    }
    internal static bool Effective(string variable) { return ForcedOn(variable) == true; }

    internal static bool? IntelSaid(string family,string tier) {
        foreach (string word in new[]{family,tier})
            if (!String.IsNullOrEmpty(word) && word != "unknown" && word != "not_checked") return word == "intel";
        return null;
    }

    internal static string[] Status(XefgReport last) {
        if (last == null || last.State != "refused") return null;
        return new[]{"xefgRefused",RefusedWhy(last.ReasonId),Plain(last.Reason) ?? last.ReasonId};
    }
    internal static string RefusedWhy(string reasonId) {
        switch (reasonId) {
            case "runtime_version": return "xefgWhyVersion";
            case "runtime_digest": return "xefgWhyDigest";
            case "runtime_image": return "xefgWhyImage";
            case "site_changed": return "xefgWhySite";
            case "page_refused": return "xefgWhyPage";
            case "write_failed": return "xefgWhyWrite";
            default: return null;
        }
    }
    internal static readonly string[] RefusedKeys = {"xefgWhyVersion","xefgWhyDigest","xefgWhyImage","xefgWhySite","xefgWhyPage","xefgWhyWrite"};
    static string Plain(string reason) { return String.IsNullOrWhiteSpace(reason) ? null : reason.Trim().TrimEnd('.'); }
}

internal sealed class XefgReport {
    internal bool? Setting;
    internal string State, ReasonId, Reason, Family, Runtime, Most;
    internal bool Ring, Experimental;
    internal bool Unlocked { get { return State == "unlocked"; } }
    internal static XefgReport From(Dictionary<string,object> root) {
        var b = root == null ? null : root.Get(XefgMfg.Field) as Dictionary<string,object>;
        if (b == null) return null;
        return new XefgReport {
            Setting = b.Get("setting") is bool ? (bool?)(bool)b.Get("setting") : null,
            State = b.Get("state") as string, ReasonId = b.Get("reason_id") as string, Reason = b.Get("reason") as string,
            Family = b.Get("family") as string, Runtime = b.Get("runtime") as string, Most = b.Get("most") as string,
            Ring = b.Get("ring") is bool && (bool)b.Get("ring"),
            Experimental = b.Get("experimental") is bool && (bool)b.Get("experimental"),
        };
    }
    internal static XefgReport Read(string capabilities) { return From(FrameGen.Read(capabilities)); }
}
}
