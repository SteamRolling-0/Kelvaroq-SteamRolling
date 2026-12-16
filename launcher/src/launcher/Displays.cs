// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;

namespace Kelvaroq {
internal sealed class Display {
    internal string Device, Name;
    internal int Width, Height, Refresh, Dpi;
    internal int NativeWidth, NativeHeight;
    internal bool Primary;
    internal List<KeyValuePair<int,int>> Sizes = new List<KeyValuePair<int,int>>();
    internal double Ratio { get { return Height > 0 ? (double)Width / Height : 0; } }
    internal bool Wide { get { return Ratio > 1.85; } }
    internal string Aspect {
        get {
            double r = Ratio;
            if (r > 3.2) return "32:9";
            if (r > 2.2) return "21:9";
            if (r > 1.7) return "16:9";
            if (r > 1.55) return "16:10";
            return Width + ":" + Height;
        }
    }
}

internal static class Displays {
    [StructLayout(LayoutKind.Sequential,CharSet = CharSet.Unicode)]
    struct DisplayDevice {
        public int Size;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 32)] public string DeviceName;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 128)] public string DeviceString;
        public int StateFlags;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 128)] public string DeviceID;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 128)] public string DeviceKey;
    }
    [StructLayout(LayoutKind.Sequential,CharSet = CharSet.Unicode)]
    struct DevMode {
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 32)] public string DeviceName;
        public short SpecVersion, DriverVersion, Size, DriverExtra;
        public int Fields, PositionX, PositionY, DisplayOrientation, DisplayFixedOutput;
        public short Color, Duplex, YResolution, TTOption, Collate;
        [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 32)] public string FormName;
        public short LogPixels;
        public int BitsPerPel, PelsWidth, PelsHeight, DisplayFlags, DisplayFrequency;
        public int IcmMethod, IcmIntent, MediaType, DitherType, Reserved1, Reserved2, PanningWidth, PanningHeight;
    }
    [StructLayout(LayoutKind.Sequential)] struct Point { public int X, Y; }
    [DllImport("user32.dll",CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevices(string device,uint index,ref DisplayDevice info,uint flags);
    [DllImport("user32.dll",CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string device,int mode,ref DevMode info);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromPoint(Point point,uint flags);
    [DllImport("shcore.dll")] static extern int GetDpiForMonitor(IntPtr monitor,int type,out uint x,out uint y);
    const int AttachedToDesktop = 1, PrimaryDevice = 4, CurrentSettings = -1;

    internal static int DpiAt(int left,int top,uint fallback) {
        try {
            uint x, y;
            var handle = MonitorFromPoint(new Point { X = left, Y = top },fallback);
            if (handle != IntPtr.Zero && GetDpiForMonitor(handle,0,out x,out y) == 0 && x > 0) return (int)x;
        } catch (DllNotFoundException) {} catch (EntryPointNotFoundException) {}
        return 0;
    }

    internal static List<Display> Read() {
        var list = new List<Display>();
        try {
            for (uint i = 0; i < 16; i++) {
                var adapter = new DisplayDevice { Size = Marshal.SizeOf(typeof(DisplayDevice)) };
                if (!EnumDisplayDevices(null,i,ref adapter,0)) break;
                if ((adapter.StateFlags & AttachedToDesktop) == 0) continue;
                var mode = new DevMode { Size = (short)Marshal.SizeOf(typeof(DevMode)) };
                if (!EnumDisplaySettings(adapter.DeviceName,CurrentSettings,ref mode)) continue;
                var monitor = new DisplayDevice { Size = Marshal.SizeOf(typeof(DisplayDevice)) };
                string name = EnumDisplayDevices(adapter.DeviceName,0,ref monitor,0) && !String.IsNullOrWhiteSpace(monitor.DeviceString) ? monitor.DeviceString.Trim() : adapter.DeviceString;
                var d = new Display { Device = adapter.DeviceName, Name = name, Width = mode.PelsWidth, Height = mode.PelsHeight,
                    Refresh = mode.DisplayFrequency, Primary = (adapter.StateFlags & PrimaryDevice) != 0, Dpi = 96 };
                int dpi = DpiAt(mode.PositionX + mode.PelsWidth / 2,mode.PositionY + mode.PelsHeight / 2,2);
                if (dpi > 0) d.Dpi = dpi;
                var seen = new HashSet<long>();
                for (int m = 0; m < 1024; m++) {
                    var each = new DevMode { Size = (short)Marshal.SizeOf(typeof(DevMode)) };
                    if (!EnumDisplaySettings(adapter.DeviceName,m,ref each)) break;
                    if (each.PelsWidth < 1280 || each.PelsHeight < 720) continue;
                    if (seen.Add(((long)each.PelsWidth << 32) | (uint)each.PelsHeight)) d.Sizes.Add(new KeyValuePair<int,int>(each.PelsWidth,each.PelsHeight));
                }
                d.Sizes = d.Sizes.OrderByDescending(s => (long)s.Key * s.Value).ToList();
                var native = DisplayColor.PreferredSize(d.Device);
                if (native != null) { d.NativeWidth = native[0]; d.NativeHeight = native[1]; }
                list.Add(d);
            }
        } catch (Exception e) { if (!(e is DllNotFoundException || e is EntryPointNotFoundException)) throw; }
        return list.OrderByDescending(d => d.Primary).ToList();
    }
    internal static List<Display> Sample() {
        var wide = new Display { Device = @"\\.\DISPLAY1", Name = "Ultrawide 34\"", Width = 3440, Height = 1440, Refresh = 144, Dpi = 96, Primary = true,
            NativeWidth = 3440, NativeHeight = 1440 };
        foreach (var s in new[]{new[]{3440,1440},new[]{2560,1080},new[]{1920,1080}}) wide.Sizes.Add(new KeyValuePair<int,int>(s[0],s[1]));
        var side = new Display { Device = @"\\.\DISPLAY2", Name = "27\" QHD", Width = 2560, Height = 1440, Refresh = 165, Dpi = 120, Primary = false,
            NativeWidth = 2560, NativeHeight = 1440 };
        foreach (var s in new[]{new[]{2560,1440},new[]{1920,1080}}) side.Sizes.Add(new KeyValuePair<int,int>(s[0],s[1]));
        return new List<Display>{wide,side};
    }
}

internal static class DisplayColor {
    [StructLayout(LayoutKind.Sequential)] struct Luid { public uint Low; public int High; }
    [StructLayout(LayoutKind.Sequential)] struct Rational { public uint Numerator, Denominator; }
    [StructLayout(LayoutKind.Sequential)] struct SourceInfo { public Luid Adapter; public uint Id, ModeIndex, Status; }
    [StructLayout(LayoutKind.Sequential)] struct TargetInfo { public Luid Adapter; public uint Id, ModeIndex, Technology, Rotation, Scaling; public Rational Refresh; public uint ScanLines; public int Available; public uint Status; }
    [StructLayout(LayoutKind.Sequential)] struct PathInfo { public SourceInfo Source; public TargetInfo Target; public uint Flags; }
    [StructLayout(LayoutKind.Sequential)] struct ModeInfo { public uint Type, Id; public Luid Adapter; public long A, B, C, D, E, F; }
    [StructLayout(LayoutKind.Sequential)] struct Header { public uint Type, Size; public Luid Adapter; public uint Id; }
    [StructLayout(LayoutKind.Sequential,CharSet = CharSet.Unicode)] struct SourceName { public Header Header; [MarshalAs(UnmanagedType.ByValTStr,SizeConst = 32)] public string Gdi; }
    [StructLayout(LayoutKind.Sequential)] struct PreferredMode {
        public Header Header; public uint Width, Height;
        public ulong PixelRate; public uint HNum, HDen, VNum, VDen, ActiveX, ActiveY, TotalX, TotalY, Standard, ScanLines;
    }
    const uint OnlyActive = 2, GetSourceName = 1, GetPreferredMode = 4;
    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags,out uint paths,out uint modes);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags,ref uint paths,[Out] PathInfo[] pathArray,ref uint modes,[Out] ModeInfo[] modeArray,IntPtr topology);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(ref SourceName info);
    [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(ref PreferredMode info);

    internal static int[] PreferredSize(string device) {
        if (String.IsNullOrEmpty(device)) return null;
        try {
            uint np, nm;
            if (GetDisplayConfigBufferSizes(OnlyActive,out np,out nm) != 0 || np == 0) return null;
            var paths = new PathInfo[np]; var modes = new ModeInfo[nm];
            if (QueryDisplayConfig(OnlyActive,ref np,paths,ref nm,modes,IntPtr.Zero) != 0) return null;
            for (int i = 0; i < np; i++) {
                var name = new SourceName { Header = new Header { Type = GetSourceName, Size = (uint)Marshal.SizeOf(typeof(SourceName)), Adapter = paths[i].Source.Adapter, Id = paths[i].Source.Id } };
                if (DisplayConfigGetDeviceInfo(ref name) != 0 || !String.Equals(name.Gdi,device,StringComparison.OrdinalIgnoreCase)) continue;
                var mode = new PreferredMode { Header = new Header { Type = GetPreferredMode, Size = (uint)Marshal.SizeOf(typeof(PreferredMode)), Adapter = paths[i].Target.Adapter, Id = paths[i].Target.Id } };
                if (DisplayConfigGetDeviceInfo(ref mode) != 0 || mode.Width == 0 || mode.Height == 0 || mode.Width > 16384 || mode.Height > 16384) return null;
                return new[]{ (int)mode.Width, (int)mode.Height };
            }
            return null;
        } catch (Exception e) {
            if (e is EntryPointNotFoundException || e is DllNotFoundException || e is MarshalDirectiveException) return null;
            throw;
        }
    }
}
}
