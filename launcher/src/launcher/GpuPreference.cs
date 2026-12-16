// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;

namespace Kelvaroq {
internal sealed class GpuPref {
    internal int? Level;
    internal string Adapter;
    internal bool Chosen { get { return Level == 2 || !String.IsNullOrEmpty(Adapter); } }
}

internal static class GpuPreference {
    internal const string PreferredPci = "KELVAROQ_PREFERRED_PCI";

    internal static string Dedicated(Hardware machine) {
        if (machine == null || !machine.Multiple || !machine.OneDiscrete) return null;
        var gpu = machine.Preferred;
        if (gpu == null || gpu.uma != false || !gpu.PreferredCandidate || gpu.vendor <= 0 || gpu.vendor > 65535
            || !gpu.device.HasValue || gpu.device.Value <= 0 || gpu.device.Value > 65535) return null;
        return String.Format(CultureInfo.InvariantCulture,"{0:x4}:{1:x4}",gpu.vendor,gpu.device.Value);
    }

    internal static void Configure(System.Diagnostics.ProcessStartInfo start,Hardware machine) {
        var env = start.EnvironmentVariables;
        env.Remove(PreferredPci);
        if (env["KELVAROQ_DEDICATED_GPU"] == "0" || String.Equals(env["KELVAROQ_ADAPTER"],"default",StringComparison.OrdinalIgnoreCase)) return;
        string pci = Dedicated(machine);
        if (pci != null) env[PreferredPci] = pci;
    }

    internal static bool Fallback(string line) {
        return line == "kelvaroq-state adapter fallback" && Product.Enabled("KELVAROQ_DEDICATED_GPU");
    }

    const string Key = @"HKEY_CURRENT_USER\Software\Microsoft\DirectX\UserGpuPreferences";

    internal static GpuPref Parse(string data) {
        if (String.IsNullOrWhiteSpace(data)) return null;
        var found = new GpuPref(); bool any = false;
        foreach (string part in data.Split(';')) {
            int eq = part.IndexOf('=');
            if (eq <= 0) continue;
            string name = part.Substring(0,eq).Trim(), value = part.Substring(eq + 1).Trim();
            if (String.Equals(name,"GpuPreference",StringComparison.OrdinalIgnoreCase)) {
                int level;
                if (Int32.TryParse(value,NumberStyles.None,CultureInfo.InvariantCulture,out level)) { found.Level = level; any = true; }
            } else if (String.Equals(name,"SpecificAdapter",StringComparison.OrdinalIgnoreCase) && value.Length > 0) { found.Adapter = value; any = true; }
        }
        return any ? found : null;
    }
    internal static string Normal(string path) {
        if (String.IsNullOrWhiteSpace(path)) return "";
        string p = path.Trim().Trim('"').Replace('/','\\');
        return p.ToLowerInvariant();
    }
    internal static GpuPref Find(IEnumerable<KeyValuePair<string,string>> values,string enginePath) {
        string want = Normal(enginePath);
        if (want.Length == 0 || values == null) return null;
        foreach (var v in values) if (Normal(v.Key) == want) return Parse(v.Value);
        return null;
    }
    internal static GpuPref Read(string enginePath) {
        try {
            using (var key = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\DirectX\UserGpuPreferences")) {
                if (key == null) return null;
                var all = new List<KeyValuePair<string,string>>();
                foreach (string name in key.GetValueNames()) all.Add(new KeyValuePair<string,string>(name,Convert.ToString(key.GetValue(name))));
                return Find(all,enginePath);
            }
        } catch (System.Security.SecurityException) { return null; }
        catch (UnauthorizedAccessException) { return null; }
        catch (IOException) { return null; }
    }
}
}
