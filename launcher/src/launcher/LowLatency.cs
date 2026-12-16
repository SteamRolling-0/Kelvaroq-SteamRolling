// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;

namespace Kelvaroq {
internal static class LowLatency {
    internal const string OneRowSwitch = "KELVAROQ_LATENCY_ONE_ROW";
    internal const string AntiLagSwitch = "KELVAROQ_ANTILAG2";
    internal const string XellSwitch = "KELVAROQ_XELL";
    internal const string ProfileSwitch = "KELVAROQ_VENDOR_LATENCY_DEFAULT";
    internal const string Reflex = "reflex", AntiLag = "anti_lag", Xell = "xell";
    internal const string NoBoostRefusal = "AMD Anti-Lag 2 has no Boost";
    internal const string NvidiaRefusal = "NVIDIA Reflex needs an NVIDIA card";

    internal static bool OneRow { get { return OneRowBy(Environment.GetEnvironmentVariable(OneRowSwitch)); } }
    internal static bool OneRowBy(string value) { return value == null || value.Trim() != "0"; }

    internal static bool? Asked(string value) {
        if (value == null) return null;
        switch (value.Trim().ToLowerInvariant()) {
            case "1": case "on": return true;
            case "0": case "off": return false;
            default: return null;
        }
    }

    internal static string RowOfVendor(int vendor) {
        switch (vendor) {
            case 0x10de: return Reflex;
            case 0x1002: return AntiLag;
            case 0x8086: return Xell;
            default: return null;
        }
    }

    internal static string Maker(bool oneRow,Gpu gpu,Dictionary<string,object> caps) {
        if (!oneRow) return null;
        string row = Block(caps).Get("row") as string;
        if (row == null && gpu != null) row = RowOfVendor(gpu.vendor);
        return row == AntiLag || row == Xell ? row : null;
    }

    internal static string NameKey(string maker) { return maker == AntiLag ? "menu.antilag" : maker == Xell ? "menu.xell" : "panel.reflex"; }
    internal static string HelpKey(string maker) { return maker == AntiLag ? "menu.antilag.help" : maker == Xell ? "menu.xell.help" : "panel.help.reflex"; }
    internal static bool HasBoost(string maker) { return maker != AntiLag; }

    internal sealed class Unarmed {
        internal string Assignment;
        internal bool OnRequest;
    }

    static string SwitchOf(string maker) { return maker == AntiLag ? AntiLagSwitch : XellSwitch; }

    internal static Unarmed UnarmedBy(string maker,string own,bool requested,string profile) {
        if (maker != AntiLag && maker != Xell) return null;
        bool? said = Asked(own);
        if (said == true) return null;
        if (said == false) return new Unarmed { Assignment = SwitchOf(maker) + "=0" };
        if (requested || Asked(profile) == true) return null;
        return new Unarmed { Assignment = SwitchOf(maker) + "=1", OnRequest = true };
    }

    internal static string Lock(string maker,Dictionary<string,object> caps,bool samples,Func<string,string> env,Func<string,string> m) {
        if (maker != AntiLag && maker != Xell) return null;
        if (Asked(env(SwitchOf(maker))) == false) return GameMenu.Format(m("menu.status.forced"),SwitchOf(maker) + "=0");
        if (maker == Xell) {
            var block = Block(caps);
            string reason = block.Get("row") as string == Xell ? block.Get("reason") as string : null;
            return String.IsNullOrWhiteSpace(reason) ? null : reason.Trim();
        }
        string state = samples ? EngineOffer.AntiLagState(caps,false) : null;
        if (state == "unavailable" || state == "failed")
            return m("menu.antilag.sample") + " \u00B7 " + m(state == "unavailable" ? "unknown" : "menu.antilag.failed");
        return null;
    }

    internal static string WaitNote(string maker,Dictionary<string,object> caps,bool asked,Func<string,string> m) {
        var block = Block(caps);
        if (block == null || block.Get("row") as string != maker || !Object.Equals(block.Get("armed"),false) || !Object.Equals(block.Get("on_request"),true))
            return null;
        return m(asked ? "menu.status.pending" : "menu.status.next");
    }

    internal static string Sample(string maker,Dictionary<string,object> caps,bool samples,Func<string,string> m) {
        string state = maker == AntiLag && samples ? EngineOffer.AntiLagState(caps,false) : null;
        if (state != "on" && state != "off" && state != "pending" && state != "paused") return null;
        return m("menu.antilag.sample") + " · " + m(state == "on" || state == "off" ? state : "menu.antilag." + state);
    }

    internal static int Shown(string maker,string reflex,bool antiLag,bool asked,Func<string,string> env) {
        var next = UnarmedBy(maker,env(SwitchOf(maker)),asked,env(ProfileSwitch));
        if (next != null && next.OnRequest) return 0;
        int at = Math.Max(0,Array.IndexOf(GraphicsSettings.Reflexes,reflex));
        if (maker != AntiLag) return at;
        return antiLag ? Math.Min(at,1) : 0;
    }

    internal static void Choose(GraphicsSettings g,string maker,int index) {
        g.Reflex = GraphicsSettings.Reflexes[index];
        g.VendorLatency = index != 0;
        if (maker == AntiLag && index != 0 && !g.AntiLag) g.AntiLag = true;
    }

    internal static bool ArmedByDefault(Gpu gpu) {
        string maker = gpu == null || !OneRow ? null : RowOfVendor(gpu.vendor);
        if (maker != AntiLag && maker != Xell) return false;
        return UnarmedBy(maker,Environment.GetEnvironmentVariable(SwitchOf(maker)),false,Environment.GetEnvironmentVariable(ProfileSwitch)) == null;
    }

    internal static string LaunchSwitch(int vendor,bool asked,Func<string,string> vars) {
        if (!asked || !OneRowBy(vars(OneRowSwitch))) return null;
        string row = RowOfVendor(vendor);
        if (row != AntiLag && row != Xell) return null;
        return String.IsNullOrEmpty(vars(SwitchOf(row))) ? SwitchOf(row) : null;
    }
    internal static void ApplyLaunch(System.Collections.Specialized.StringDictionary vars,Gpu gpu,bool asked) {
        string name = gpu == null ? null : LaunchSwitch(gpu.vendor,asked,n => vars[n]);
        if (name != null) vars[name] = "1";
    }

    internal static string Refusal(int vendor,string value) {
        string row = OneRow ? RowOfVendor(vendor) : null;
        if (row == Reflex || row == Xell) return null;
        if (row == AntiLag) return value == "boost" ? NoBoostRefusal : null;
        return NvidiaRefusal;
    }

    static Dictionary<string,object> Block(Dictionary<string,object> caps) { return caps.Get("low_latency") as Dictionary<string,object>; }
}
}
