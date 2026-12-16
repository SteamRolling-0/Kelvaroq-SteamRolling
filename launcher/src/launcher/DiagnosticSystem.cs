// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Forms;

namespace Kelvaroq {
internal static class DiagnosticSystem {
    static string Show(object value) {
        return value == null || String.IsNullOrWhiteSpace(value.ToString()) ? "unknown" :
            Convert.ToString(value,CultureInfo.InvariantCulture);
    }
    static string Hash(string value) {
        return value != null && Regex.IsMatch(value,@"\A(?:[0-9a-f]{40}|[0-9a-f]{64})\z",RegexOptions.IgnoreCase) ? value : "unknown";
    }
    static string DriverDate(Gpu gpu) { return gpu.driver_date ?? Requirements.ReadDriverDate(gpu); }
    static void Space(StringBuilder s,string label,string path) {
        string size = "unknown", free = "unknown";
        try {
            if (!Diagnostics.InInstallation(path)) size = Files.Size(path).ToString(CultureInfo.InvariantCulture);
            free = new DriveInfo(Path.GetPathRoot(path)).AvailableFreeSpace.ToString(CultureInfo.InvariantCulture);
        } catch (Exception e) { if (!Diagnostics.Unavailable(e) && !(e is ArgumentException)) throw; }
        s.AppendLine(label + " bytes: " + size + " | free disk bytes: " + free);
    }
    static string PublicValue(string key,string value,DiagnosticPrivacy privacy) {
        if (key.EndsWith("_DIR") || key.EndsWith("_PATH") || key.EndsWith("_EXE")) return privacy.Folder(value);
        if (Regex.IsMatch(value,@"^-?[0-9]{1,10}(?:\.[0-9]{1,6})?$") ||
            (key == "KELVAROQ_LANGUAGE" && Locale.Codes.Contains(value))) return value;
        return "[set; value withheld]";
    }
    static void EnvironmentReport(StringBuilder s,Preferences p,Hardware h,Locale locale,bool dark,DiagnosticPrivacy privacy) {
        var start = new ProcessStartInfo();
        var inherited = Environment.GetEnvironmentVariables();
        Product.Configure(start,new Installation { Root = "[folder]" },p,locale,dark,h);
        Product.ApplyCardDiagnostics(start,p,Product.CleanEngineEnvironment);
        var assembly = Assembly.GetExecutingAssembly();
        using (var reader = new StreamReader(assembly.GetManifestResourceStream("diagnostic-switches.txt"))) {
            var keys = reader.ReadToEnd().Split(new[]{'\r','\n'},StringSplitOptions.RemoveEmptyEntries)
                .Concat(ProfileRule.Rules.Select(r => r.Key)).Distinct().OrderBy(k => k,StringComparer.Ordinal).ToArray();
            s.AppendLine("User environment:");
            foreach (var k in keys) if (inherited.Contains(k))
                s.AppendLine(k + "=" + PublicValue(k,(string)inherited[k],privacy));
            s.AppendLine("Effective launcher environment for the current settings:");
            foreach (var k in keys) if (start.EnvironmentVariables.ContainsKey(k))
                s.AppendLine(k + "=" + PublicValue(k,start.EnvironmentVariables[k],privacy));
        }
    }
    internal static string Describe(Preferences p,Hardware h,Product.Receipt receipt,Locale locale,bool dark,DiagnosticPrivacy privacy) {
        var s = new StringBuilder();
        var assembly = Assembly.GetExecutingAssembly();
        s.AppendLine("Launcher: " + Product.Version + " | build: " + assembly.ManifestModule.ModuleVersionId);
        s.AppendLine("Engine revision: " + Hash(receipt.revision));
        s.AppendLine("Engine patched tree: " + Hash(receipt.patched_tree));
        var patch = receipt.patches == null ? null : receipt.patches.LastOrDefault();
        s.AppendLine("Engine patch: " + (patch != null && Regex.IsMatch(patch.name ?? "",@"^[0-9]{4}-") ? patch.name.Substring(0,4) : "unknown"));
        const string os = @"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        int build;
        var product = Int32.TryParse(h.Build,out build) && build >= 22000 ? "Windows 11" : Show(Hardware.ReadName(os,"ProductName"));
        s.AppendLine("Windows: " + product + " " + Show(Hardware.ReadName(os,"DisplayVersion")) + " | build: " + Show(h.Build) + "." + Show(Hardware.ReadName(os,"UBR")));
        s.AppendLine("CPU: " + Show(h.Cpu) + " | physical cores: " + h.physical + " | logical cores: " + h.logical);
        s.AppendLine("RAM total bytes: " + Show(h.ram) + " | available bytes: " + Show(h.available_ram));
        if (h.gpus == null || h.gpus.Length == 0) s.AppendLine("GPU: unknown");
        foreach (var g in h.gpus ?? new Gpu[0]) {
            s.AppendLine("GPU: " + g.VendorName + " | " + Show(g.name) + " | dedicated VRAM bytes: " + g.vram);
            s.AppendLine("Driver: " + Show(g.driver) + " | date: " + Show(DriverDate(g)));
            s.AppendLine("FL 12.0: " + g.fl12 + " | SM 6.6: " + Show(g.sm66) + " | mesh shaders: " + Show(g.mesh) +
                " | binding tier 3: " + Show(g.bindless) + " | root signature 1.1: " + Show(g.root11) +
                " | enhanced barriers: " + Show(g.barriers) + " | GPU upload heap: " + Show(g.upload_heap) +
                    " | CPU-visible video memory: " + (g.cpu_visible.HasValue ? (g.cpu_visible.Value >> 20) + " MiB (Resizable BAR " + (g.Rebar == true ? "on" : "off") + ")" : "unknown") +
                " | UMA: " + Show(g.uma) + " | wave lanes: " + g.wave_min + "-" + g.wave_max);
        }
        foreach (var monitor in Screen.AllScreens)
            s.AppendLine("Monitor: " + monitor.Bounds.Width + "x" + monitor.Bounds.Height + (monitor.Primary ? " (primary)" : ""));
        s.AppendLine("Hardware profile: " + (p.customProfile ? "Custom" : "Automatic") + " | enabled: " + ProfileRule.Enabled);
        EnvironmentReport(s,p,h,locale,dark,privacy);
        Space(s,"Cache",p.ActiveCache); Space(s,"Data",p.ActiveData);
        return s.ToString();
    }
}
}
