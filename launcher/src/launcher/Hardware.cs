// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;

namespace Kelvaroq {
internal sealed class Gpu {
    public string name { get; set; }
    public int vendor { get; set; }
    public int? device { get; set; }
    public long? cpu_visible { get; set; }
    internal bool? Rebar { get { return RebarProbe.On(cpu_visible); } }
    internal int EngineSeries;
    public long vram { get; set; }
    public long? budget { get; set; }
    public bool? probed { get; set; }
    public string driver { get; set; }
    public bool fl12 { get; set; }
    public bool? uma { get; set; }
    public bool? sm66 { get; set; }
    public bool? mesh { get; set; }
    public bool? bindless { get; set; }
    public bool? root11 { get; set; }
    public bool? barriers { get; set; }
    public bool? upload_heap { get; set; }
    public int? dxr { get; set; }
    public int wave_min { get; set; }
    public int wave_max { get; set; }
    public string driver_date { get; set; }

    internal string VendorName {
        get {
            switch (vendor) {
                case 0x10de: return "NVIDIA";
                case 0x1002: return "AMD";
                case 0x8086: return "Intel";
                default: return "0x" + vendor.ToString("X4");
            }
        }
    }
    internal bool PreferredCandidate {
        get { return fl12 && sm66 != false && bindless != false && barriers != false && mesh != false && root11 != false; }
    }
    internal bool Compatible { get { return probed == false || (fl12 && sm66 != false && mesh == true && bindless == true && root11 == true); } }
    internal bool Nvidia { get { return vendor == 0x10de; } }
    internal bool Rtx { get { return Nvidia && (name ?? "").IndexOf("RTX",StringComparison.OrdinalIgnoreCase) >= 0; } }
    internal bool Amd { get { return vendor == 0x1002; } }
    internal bool Dxr11 {
        get {
            if (dxr.HasValue) return dxr.Value >= 11;
            return probed == false && (Rtx || RadeonSeries >= 6000);
        }
    }
    internal bool DxrEmulated { get { return Nvidia && !Rtx && dxr.HasValue && dxr.Value >= 10; } }
    internal int RadeonSeries {
        get {
            var m = System.Text.RegularExpressions.Regex.Match(name ?? "",@"\bRX\s*([5-9])[0-9]{3}",System.Text.RegularExpressions.RegexOptions.IgnoreCase);
            return Amd && m.Success ? (m.Groups[1].Value[0] - '0') * 1000 : 0;
        }
    }
    internal int RtxSeries { get { return Rtx ? GpuFamily.Series(EngineSeries,device,name) : 0; } }
}

internal sealed class Hardware {
    public Gpu[] gpus { get; set; }
    public int physical { get; set; }
    public int logical { get; set; }
    public long? ram { get; set; }
    public long? available_ram { get; set; }
    public string Cpu { get; set; }
    public string Build { get; set; }
    public string Release { get; set; }
    internal static bool Enabled { get { return Product.Enabled("KELVAROQ_LAUNCHER_HARDWARE") && !Product.TestHeadless; } }

    internal static Hardware Cached(string home) {
        try {
            var file = System.IO.Path.Combine(home,"hardware.json");
            if (!System.IO.File.Exists(file)) return null;
            var machine = Files.Json.Deserialize<Hardware>(System.IO.File.ReadAllText(file));
            return machine != null && machine.gpus != null ? machine : null;
        } catch (Exception e) { if (e is OutOfMemoryException) throw; return null; }
    }
    internal void Save(string home) {
        string temp = Files.Unique(home);
        try {
            System.IO.File.WriteAllText(temp,Files.Json.Serialize(this));
            Files.Publish(temp,System.IO.Path.Combine(home,"hardware.json"));
        } finally { System.IO.File.Delete(temp); }
    }

    internal Gpu Preferred {
        get { return gpus == null ? null : gpus.OrderByDescending(g => Product.Enabled("KELVAROQ_DEDICATED_GPU") && g.PreferredCandidate)
            .ThenByDescending(g => g.fl12)
            .ThenByDescending(g => g.uma == false).FirstOrDefault(); }
    }
    internal bool OneDiscrete { get { return gpus != null && gpus.Count(g => g.fl12 && g.uma == false) == 1; } }
    internal bool Multiple { get { return gpus != null && gpus.Length > 1; } }

    [DefaultDllImportSearchPaths(DllImportSearchPath.ApplicationDirectory | DllImportSearchPath.System32)]
    [DllImport("kelvaroq_simd.dll", ExactSpelling = true)]
    static extern UIntPtr kelvaroq_hardware([Out] byte[] buffer, UIntPtr capacity);

    internal static string ReadName(string key,string value) {
        try { return Convert.ToString(Registry.GetValue(key,value,null)).Trim(); }
        catch (System.Security.SecurityException) { return null; }
        catch (UnauthorizedAccessException) { return null; }
        catch (System.IO.IOException) { return null; }
    }
    internal static Hardware Detect() {
        var machine = new Hardware();
        try {
            var bytes = new byte[64 * 1024];
            int size = checked((int)kelvaroq_hardware(bytes,(UIntPtr)bytes.Length).ToUInt64());
            if (size > 0) machine = Files.Json.Deserialize<Hardware>(Encoding.UTF8.GetString(bytes,0,size));
        } catch (DllNotFoundException) {}
          catch (EntryPointNotFoundException) {}
          catch (BadImageFormatException) {}
        if (machine == null) machine = new Hardware();
        if (machine.gpus == null || machine.gpus.Length == 0) machine.gpus = HardwareProbe.Dxgi() ?? HardwareProbe.Wmi();
        HardwareProbe.Fill(machine);
        RebarProbe.Fill(machine.gpus);
        machine.Cpu = ReadName(@"HKEY_LOCAL_MACHINE\HARDWARE\DESCRIPTION\System\CentralProcessor\0","ProcessorNameString");
        machine.Build = ReadName(@"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion","CurrentBuildNumber");
        machine.Release = ReadName(@"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion","DisplayVersion");
        foreach (var gpu in machine.gpus ?? new Gpu[0]) gpu.driver_date = Requirements.ReadDriverDate(gpu);
        int build;
        if (Int32.TryParse(machine.Build,out build) && build < Requirements.Windows11Build)
            foreach (var gpu in machine.gpus ?? new Gpu[0]) {
                if (gpu.fl12 && gpu.sm66 == false) gpu.sm66 = null;
                if (gpu.barriers == false) gpu.barriers = null;
            }
        return machine;
    }

    internal static long GiB(long bytes) { return (bytes + (1L << 29)) >> 30; }

    internal static Hardware Sample() {
        var gpu = new Gpu { name = "NVIDIA GeForce RTX 5080", vendor = 0x10de, vram = 16L << 30,
            driver = "32.0.16.2114", driver_date = "2026-10-28", budget = 15947792384L, fl12 = true, uma = false, sm66 = true, mesh = true,
            bindless = true, root11 = true, wave_min = 32, wave_max = 32, barriers = true, upload_heap = true, dxr = 11, cpu_visible = 16L << 30 };
        return new Hardware { gpus = new[]{gpu}, Cpu = "AMD Ryzen 9 7950X", physical = 16, logical = 32,
            ram = 64L << 30, Build = "26100", Release = "24H2" };
    }
}

internal sealed class ProfileRule {
    internal readonly string Key, Label;
    internal readonly int[] Choices;
    internal readonly Func<Hardware,int?> Automatic;
    ProfileRule(string key,string label,int[] choices,Func<Hardware,int?> automatic) {
        Key = "KELVAROQ_" + key; Label = label; Choices = choices; Automatic = automatic;
    }

    static int? Tier(Hardware h,int small,int medium,int large) {
        var g = h.Preferred;
        if (g.uma != false || g.vram == 0 || !h.ram.HasValue) return null;
        long video = Hardware.GiB(g.vram), system = Hardware.GiB(h.ram.Value);
        if (video >= 16 && system >= 32) return large;
        if (video >= 10 && system >= 16) return medium;
        return small;
    }

    internal static readonly ProfileRule[] Rules = {
        new ProfileRule("CARD_BUFFERS_MB","cardBuffers",new[]{256,512,1024},h => Tier(h,256,512,1024)),
        new ProfileRule("WIDE_THREADS","copyWorkers",Enumerable.Range(1,12).ToArray(),h =>
            h.physical > 0 ? (int?)Math.Max(1,Math.Min(12,h.physical / 2)) : null),
        new ProfileRule("WAVE64_PAIRED","pairedWaves",new[]{0,1},h => {
            var g = h.Preferred;
            return g.wave_min > 0 && g.wave_min <= 32 && g.wave_max == 32 ? (int?)0 : null;
        })
    };

    internal int? Value(Hardware h,Preferences prefs) {
        if (h == null || h.Preferred == null || !h.Preferred.Compatible) return null;
        var value = Automatic(h);
        int custom;
        if (value.HasValue && prefs.customProfile && prefs.profileValues != null &&
            prefs.profileValues.TryGetValue(Key,out custom) && Choices.Contains(custom)) return custom;
        return value;
    }

    internal static bool Enabled { get { return false; } }
    internal static void Apply(System.Diagnostics.ProcessStartInfo start,Hardware hardware,Preferences prefs) {
        if (!Enabled) return;
        foreach (var rule in Rules) {
            var value = rule.Value(hardware,prefs);
            if (value.HasValue && !start.EnvironmentVariables.ContainsKey(rule.Key))
                start.EnvironmentVariables[rule.Key] = value.Value.ToString(CultureInfo.InvariantCulture);
        }
    }
}
}
