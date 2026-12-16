// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Linq;
using System.Runtime.InteropServices;

namespace Kelvaroq {
internal static class HardwareProbe {
    [ComImport, Guid("c1b6694f-ff09-44a9-b03c-77900a0a1d17"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDXGIFactory6 {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        void EnumAdapters(); void MakeWindowAssociation(); void GetWindowAssociation(); void CreateSwapChain(); void CreateSoftwareAdapter();
        void EnumAdapters1(); void IsCurrent();
        void IsWindowedStereoEnabled(); void CreateSwapChainForHwnd(); void CreateSwapChainForCoreWindow(); void GetSharedResourceAdapterLuid();
        void RegisterStereoStatusWindow(); void RegisterStereoStatusEvent(); void UnregisterStereoStatus(); void RegisterOcclusionStatusWindow();
        void RegisterOcclusionStatusEvent(); void UnregisterOcclusionStatus(); void CreateSwapChainForComposition();
        void GetCreationFlags();
        void EnumAdapterByLuid(); void EnumWarpAdapter();
        void CheckFeatureSupport();
        [PreserveSig] int EnumAdapterByGpuPreference(uint index,int preference,ref Guid riid,[MarshalAs(UnmanagedType.IUnknown)] out object adapter);
    }
    [ComImport, Guid("645967a4-1392-4310-a798-8053ce3e93fd"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IDXGIAdapter3 {
        void SetPrivateData(); void SetPrivateDataInterface(); void GetPrivateData(); void GetParent();
        void EnumOutputs(); void GetDesc();
        [PreserveSig] int CheckInterfaceSupport(ref Guid name,out long umdVersion);
        [PreserveSig] int GetDesc1(out AdapterDesc1 desc);
        void GetDesc2();
        void RegisterHardwareContentProtectionTeardownStatusEvent(); void UnregisterHardwareContentProtectionTeardownStatus();
        [PreserveSig] int QueryVideoMemoryInfo(uint node,int group,out VideoMemoryInfo info);
    }
    [StructLayout(LayoutKind.Sequential,CharSet = CharSet.Unicode)]
    struct AdapterDesc1 {
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 128)] public string Description;
        public uint VendorId, DeviceId, SubSysId, Revision;
        public UIntPtr DedicatedVideoMemory, DedicatedSystemMemory, SharedSystemMemory;
        public uint LuidLow; public int LuidHigh;
        public uint Flags;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct VideoMemoryInfo { public ulong Budget, CurrentUsage, AvailableForReservation, CurrentReservation; }
    [DllImport("dxgi.dll")] static extern int CreateDXGIFactory1(ref Guid riid,[MarshalAs(UnmanagedType.IUnknown)] out object factory);

    const int HighPerformance = 2, SoftwareFlag = 2, LocalSegment = 0;

    internal static Gpu[] Dxgi() {
        try {
            var factoryId = typeof(IDXGIFactory6).GUID;
            object factoryObject;
            if (CreateDXGIFactory1(ref factoryId,out factoryObject) != 0 || factoryObject == null) return null;
            var factory = (IDXGIFactory6)factoryObject;
            var list = new List<Gpu>();
            var adapterId = typeof(IDXGIAdapter3).GUID;
            for (uint i = 0; i < 16; i++) {
                object adapterObject;
                if (factory.EnumAdapterByGpuPreference(i,HighPerformance,ref adapterId,out adapterObject) != 0 || adapterObject == null) break;
                var adapter = (IDXGIAdapter3)adapterObject;
                AdapterDesc1 desc;
                if (adapter.GetDesc1(out desc) != 0 || (desc.Flags & SoftwareFlag) != 0) continue;
                var gpu = new Gpu { name = (desc.Description ?? "").Trim(), vendor = (int)desc.VendorId, device = (int)desc.DeviceId,
                    vram = (long)desc.DedicatedVideoMemory.ToUInt64(), probed = false };
                var device = new Guid("54ec77fa-1377-44e6-8c32-88fd5f44c84c");
                long version;
                if (adapter.CheckInterfaceSupport(ref device,out version) == 0)
                    gpu.driver = String.Join(".",new[]{48,32,16,0}.Select(shift => ((ushort)(version >> shift)).ToString()));
                VideoMemoryInfo info;
                if (adapter.QueryVideoMemoryInfo(0,LocalSegment,out info) == 0) gpu.budget = (long)info.Budget;
                gpu.uma = gpu.vram >= (2L << 30) ? (bool?)false : null;
                list.Add(gpu);
            }
            return list.Count > 0 ? list.ToArray() : null;
        } catch (Exception e) {
            if (e is DllNotFoundException || e is EntryPointNotFoundException || e is COMException || e is InvalidCastException) return null;
            throw;
        }
    }

    internal static int? PciDevice(string pnp) {
        int at = (pnp ?? "").IndexOf("DEV_",StringComparison.OrdinalIgnoreCase), device;
        return at >= 0 && pnp.Length >= at + 8 && Int32.TryParse(pnp.Substring(at + 4,4),System.Globalization.NumberStyles.HexNumber,null,out device)
            ? (int?)device : null;
    }
    internal static Gpu[] Wmi() {
        try {
            var list = new List<Gpu>();
            using (var search = new System.Management.ManagementObjectSearcher("SELECT Name, AdapterCompatibility, DriverVersion, AdapterRAM, PNPDeviceID FROM Win32_VideoController"))
            foreach (System.Management.ManagementObject item in search.Get()) {
                string name = Convert.ToString(item["Name"]) ?? "", pnp = Convert.ToString(item["PNPDeviceID"]) ?? "";
                if (name.IndexOf("Basic Display",StringComparison.OrdinalIgnoreCase) >= 0 || name.IndexOf("Basic Render",StringComparison.OrdinalIgnoreCase) >= 0) continue;
                var gpu = new Gpu { name = name.Trim(), driver = Convert.ToString(item["DriverVersion"]), probed = false };
                int at = pnp.IndexOf("VEN_",StringComparison.OrdinalIgnoreCase);
                int vendor;
                if (at >= 0 && pnp.Length >= at + 8 && Int32.TryParse(pnp.Substring(at + 4,4),System.Globalization.NumberStyles.HexNumber,null,out vendor)) gpu.vendor = vendor;
                gpu.device = PciDevice(pnp);
                long ram;
                if (Int64.TryParse(Convert.ToString(item["AdapterRAM"]),out ram)) gpu.vram = ram;
                gpu.uma = gpu.vram >= (2L << 30) ? (bool?)false : null;
                list.Add(gpu);
            }
            return list.Count > 0 ? list.OrderByDescending(g => g.vram).ToArray() : null;
        } catch (Exception e) {
            if (e is System.Management.ManagementException || e is COMException || e is UnauthorizedAccessException || e is TypeInitializationException) return null;
            throw;
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    sealed class MemoryStatus {
        public uint Length = (uint)Marshal.SizeOf(typeof(MemoryStatus)), Load;
        public ulong TotalPhys, AvailPhys, TotalPageFile, AvailPageFile, TotalVirtual, AvailVirtual, AvailExtendedVirtual;
    }
    [DllImport("kernel32.dll",SetLastError = true)] static extern bool GlobalMemoryStatusEx([In,Out] MemoryStatus status);

    internal static bool CommitLimit(out long ram,out long limit) {
        long available;
        return CommitLimit(out ram,out limit,out available);
    }

    internal static bool CommitLimit(out long ram,out long limit,out long available) {
        var status = new MemoryStatus();
        bool known = GlobalMemoryStatusEx(status);
        ram = known ? (long)status.TotalPhys : 0; limit = known ? (long)status.TotalPageFile : 0;
        available = known ? (long)status.AvailPageFile : 0;
        return known && ram > 0;
    }

    internal static void Fill(Hardware machine) {
        if (!machine.ram.HasValue) {
            var status = new MemoryStatus();
            if (GlobalMemoryStatusEx(status)) { machine.ram = (long)status.TotalPhys; machine.available_ram = (long)status.AvailPhys; }
        }
        if (machine.logical <= 0) machine.logical = Environment.ProcessorCount;
        if (machine.physical <= 0) {
            try {
                int cores = 0;
                using (var search = new System.Management.ManagementObjectSearcher("SELECT NumberOfCores FROM Win32_Processor"))
                foreach (System.Management.ManagementObject item in search.Get()) cores += Convert.ToInt32(item["NumberOfCores"]);
                if (cores > 0) machine.physical = cores;
            } catch (Exception e) {
                if (!(e is System.Management.ManagementException || e is COMException || e is UnauthorizedAccessException || e is TypeInitializationException)) throw;
            }
        }
    }
}

internal static class RebarProbe {
    internal const long Window = 256L << 20, Room = 64L << 20;
    internal static bool? On(long? visible) { if (!visible.HasValue || visible.Value <= 0) return null; return visible.Value > Window + Room; }
    [StructLayout(LayoutKind.Sequential)]
    struct InstanceInfo { public int Type; public IntPtr Next; public uint Flags; public IntPtr App; public uint Layers; public IntPtr LayerNames; public uint Extensions; public IntPtr ExtensionNames; }
    [DllImport("vulkan-1.dll")] static extern int vkCreateInstance(ref InstanceInfo info,IntPtr allocator,out IntPtr instance);
    [DllImport("vulkan-1.dll")] static extern int vkEnumeratePhysicalDevices(IntPtr instance,ref uint count,[Out] IntPtr[] devices);
    [DllImport("vulkan-1.dll")] static extern void vkGetPhysicalDeviceProperties(IntPtr device,IntPtr properties);
    [DllImport("vulkan-1.dll")] static extern void vkGetPhysicalDeviceMemoryProperties(IntPtr device,IntPtr properties);
    [DllImport("vulkan-1.dll")] static extern void vkDestroyInstance(IntPtr instance,IntPtr allocator);
    internal static long Visible(byte[] memory) {
        uint types = BitConverter.ToUInt32(memory,0), heaps = BitConverter.ToUInt32(memory,260);
        long best = 0;
        for (int i = 0; i < types && i < 32; i++) {
            uint flags = BitConverter.ToUInt32(memory,4 + i * 8), heap = BitConverter.ToUInt32(memory,8 + i * 8);
            if ((flags & 3) != 3 || heap >= heaps || heap >= 16) continue;
            long size = BitConverter.ToInt64(memory,264 + (int)heap * 16);
            if (size > best) best = size;
        }
        return best;
    }
    internal static int Run() {
        IntPtr instance;
        var info = new InstanceInfo { Type = 1 };
        try { if (vkCreateInstance(ref info,IntPtr.Zero,out instance) != 0) return 2; }
        catch (Exception e) { if (e is DllNotFoundException || e is EntryPointNotFoundException) return 2; throw; }
        try {
            uint n = 0;
            if (vkEnumeratePhysicalDevices(instance,ref n,null) < 0 || n == 0 || n > 16) return 3;
            var devices = new IntPtr[n];
            if (vkEnumeratePhysicalDevices(instance,ref n,devices) < 0) return 3;
            IntPtr props = Marshal.AllocHGlobal(4096), memory = Marshal.AllocHGlobal(1024);
            try {
                for (int d = 0; d < n; d++) {
                    vkGetPhysicalDeviceProperties(devices[d],props);
                    uint vendor = (uint)Marshal.ReadInt32(props,8), device = (uint)Marshal.ReadInt32(props,12);
                    vkGetPhysicalDeviceMemoryProperties(devices[d],memory);
                    var bytes = new byte[520]; Marshal.Copy(memory,bytes,0,bytes.Length);
                    Console.WriteLine(vendor.ToString(CultureInfo.InvariantCulture) + " " + device.ToString(CultureInfo.InvariantCulture) + " "
                        + Visible(bytes).ToString(CultureInfo.InvariantCulture));
                }
            } finally { Marshal.FreeHGlobal(props); Marshal.FreeHGlobal(memory); }
            return 0;
        } finally { vkDestroyInstance(instance,IntPtr.Zero); }
    }
    internal static Dictionary<long,long> Parse(string output) {
        var found = new Dictionary<long,long>();
        foreach (string line in (output ?? "").Split('\n')) {
            var p = line.Trim().Split(' ');
            uint vendor, device; long bytes;
            if (p.Length == 3 && UInt32.TryParse(p[0],NumberStyles.None,CultureInfo.InvariantCulture,out vendor) && UInt32.TryParse(p[1],NumberStyles.None,CultureInfo.InvariantCulture,out device)
                && Int64.TryParse(p[2],NumberStyles.None,CultureInfo.InvariantCulture,out bytes))
                found[((long)vendor << 32) | device] = bytes;
        }
        return found;
    }
    internal static void Fill(Gpu[] gpus,int wait = 8000) {
        if (gpus == null || gpus.Length == 0) return;
        if (!File.Exists(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System),"vulkan-1.dll"))) return;
        string output = null;
        try {
            string self;
            using (var me = Process.GetCurrentProcess()) self = me.MainModule.FileName;
            var start = new ProcessStartInfo(self,"--rebar-probe") { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true,
                StandardOutputEncoding = new UTF8Encoding(false) };
            start.EnvironmentVariables["VK_LOADER_LAYERS_DISABLE"] = "~implicit~";
            using (var p = Process.Start(start)) {
                var read = p.StandardOutput.ReadToEndAsync();
                if (!p.WaitForExit(wait)) { try { p.Kill(); } catch (Exception e) { if (!(e is InvalidOperationException || e is System.ComponentModel.Win32Exception)) throw; } return; }
                if (read.Wait(2000)) output = read.Result;
            }
        } catch (Exception e) {
            if (e is System.ComponentModel.Win32Exception || e is InvalidOperationException || e is IOException || e is UnauthorizedAccessException) return;
            throw;
        }
        var found = Parse(output);
        foreach (var g in gpus) {
            long bytes;
            if (g.device.HasValue && found.TryGetValue(((long)(uint)g.vendor << 32) | (uint)g.device.Value,out bytes)) { g.cpu_visible = bytes; continue; }
            var same = found.Where(f => (f.Key >> 32) == (uint)g.vendor).ToList();
            if (!g.device.HasValue && same.Count == 1 && gpus.Count(x => x.vendor == g.vendor) == 1) g.cpu_visible = same[0].Value;
        }
    }
}
}
