// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Runtime.InteropServices;

namespace Kelvaroq {
internal static partial class PqNative {
    internal const int EdPublic = 32, MlPublic = 1952, Signature = 3373;
    const int Ok = 0;
    [DefaultDllImportSearchPaths(DllImportSearchPath.ApplicationDirectory | DllImportSearchPath.System32)]
    [DllImport("kelvaroq_pq.dll",ExactSpelling = true,CallingConvention = CallingConvention.Cdecl)]
    static extern uint kvpq_abi();
    [DefaultDllImportSearchPaths(DllImportSearchPath.ApplicationDirectory | DllImportSearchPath.System32)]
    [DllImport("kelvaroq_pq.dll",ExactSpelling = true,CallingConvention = CallingConvention.Cdecl)]
    static extern int kvpq_verify(byte[] ed,byte[] ml,byte[] message,UIntPtr messageLength,byte[] signature,UIntPtr signatureLength);

    static int available = -1;
    internal static bool Available {
        get {
            if (available < 0) {
                try { available = kvpq_abi() == 1 ? 1 : 0; }
                catch (Exception e) {
                    if (!(e is DllNotFoundException || e is EntryPointNotFoundException || e is BadImageFormatException)) throw;
                    available = 0;
                }
            }
            return available == 1;
        }
    }
    internal static bool Verify(byte[] ed,byte[] ml,byte[] message,byte[] signature) {
        if (ed == null || ml == null || message == null || signature == null || ed.Length != EdPublic || ml.Length != MlPublic || signature.Length != Signature) return false;
        return kvpq_verify(ed,ml,message,(UIntPtr)message.Length,signature,(UIntPtr)signature.Length) == Ok;
    }
}
}
