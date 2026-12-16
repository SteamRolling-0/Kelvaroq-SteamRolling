// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

namespace Kelvaroq {
internal sealed class AudioOutput {
    internal string Id, Name;
    internal bool Default;
}

internal static class AudioOutputs {
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}
    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator {
        [PreserveSig] int EnumAudioEndpoints(int dataFlow,int stateMask,out IMMDeviceCollection devices);
        [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow,int role,out IMMDevice device);
    }
    [ComImport, Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceCollection {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int Item(uint index,out IMMDevice device);
    }
    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice {
        [PreserveSig] int Activate(ref Guid iid,int context,IntPtr parameters,[MarshalAs(UnmanagedType.IUnknown)] out object instance);
        [PreserveSig] int OpenPropertyStore(int access,out IPropertyStore store);
        [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
        [PreserveSig] int GetState(out int state);
    }
    [ComImport, Guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IPropertyStore {
        [PreserveSig] int GetCount(out uint count);
        [PreserveSig] int GetAt(uint index,out PropertyKey key);
        [PreserveSig] int GetValue(ref PropertyKey key,out PropVariant value);
    }
    [StructLayout(LayoutKind.Sequential)] struct PropertyKey { public Guid Format; public int Id; }
    [StructLayout(LayoutKind.Sequential)] struct PropVariant { public ushort Type; ushort r1, r2, r3; public IntPtr Value; IntPtr extra; }
    [DllImport("ole32.dll")] static extern int PropVariantClear(ref PropVariant value);
    const int Render = 0, ConsoleRole = 0, Active = 1, ReadAccess = 0, LpWStr = 31;
    static readonly Guid NameFormat = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0");

    internal static List<AudioOutput> Read() {
        var list = new List<AudioOutput>();
        try {
            var enumerator = (IMMDeviceEnumerator)new MMDeviceEnumerator();
            string defaultId = null;
            IMMDevice fallback;
            if (enumerator.GetDefaultAudioEndpoint(Render,ConsoleRole,out fallback) == 0 && fallback != null) fallback.GetId(out defaultId);
            IMMDeviceCollection devices;
            if (enumerator.EnumAudioEndpoints(Render,Active,out devices) != 0 || devices == null) return list;
            uint count;
            if (devices.GetCount(out count) != 0) return list;
            for (uint i = 0; i < count && i < 64; i++) {
                IMMDevice device;
                if (devices.Item(i,out device) != 0 || device == null) continue;
                string id;
                if (device.GetId(out id) != 0 || String.IsNullOrEmpty(id)) continue;
                list.Add(new AudioOutput { Id = id, Name = NameOf(device) ?? id, Default = id == defaultId });
            }
        } catch (Exception e) {
            if (!(e is COMException || e is InvalidCastException || e is UnauthorizedAccessException)) throw;
        }
        list.Sort((a,b) => a.Default != b.Default ? (a.Default ? -1 : 1) : String.Compare(a.Name,b.Name,StringComparison.CurrentCultureIgnoreCase));
        return list;
    }
    static string NameOf(IMMDevice device) {
        IPropertyStore store;
        if (device.OpenPropertyStore(ReadAccess,out store) != 0 || store == null) return null;
        var key = new PropertyKey { Format = NameFormat, Id = 14 };
        PropVariant value;
        if (store.GetValue(ref key,out value) != 0) return null;
        try { return value.Type == LpWStr && value.Value != IntPtr.Zero ? Marshal.PtrToStringUni(value.Value) : null; }
        finally { PropVariantClear(ref value); }
    }
    internal static List<AudioOutput> Sample() {
        return new List<AudioOutput> {
            new AudioOutput { Id = "{0.0.0.00000000}.{sample-1}", Name = "Speakers (Realtek High Definition Audio)", Default = true },
            new AudioOutput { Id = "{0.0.0.00000000}.{sample-2}", Name = "Headset (Wireless Gaming Headset)" },
            new AudioOutput { Id = "{0.0.0.00000000}.{sample-3}", Name = "LG ULTRAGEAR (NVIDIA High Definition Audio)" },
        };
    }
}
}
