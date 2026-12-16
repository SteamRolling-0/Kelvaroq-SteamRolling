// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using Microsoft.Win32;
using System;
using System.IO;

namespace Kelvaroq {
internal static class AslrPolicy {
    internal const string Switch = "KELVAROQ_FORCE_BOTTOMUP_ASLR";
    internal static bool Force { get { return Product.Enabled(Switch); } }
    internal static bool Check { get { return Product.Enabled("KELVAROQ_ASLR_CHECK"); } }

    internal static bool Disabled(object value) {
        var bytes = value as byte[];
        if (bytes != null && bytes.Length >= 8 && bytes.Length % 8 == 0) value = BitConverter.ToInt64(bytes,0);
        return value is long && ((long)value & 0x30000L) == 0x20000L;
    }
    internal static bool SystemDisabled() {
        try {
            using (var key = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Session Manager\Kernel",false))
                return key != null && Disabled(key.GetValue("MitigationOptions"));
        } catch (UnauthorizedAccessException) { return false; }
          catch (System.Security.SecurityException) { return false; }
          catch (IOException) { return false; }
    }

    internal static HardwareCheck Warning(Locale locale,bool force) {
        return new HardwareCheck { Key = "bottomUpAslr", State = CheckState.Warn, Glyph = "\uE964",
            Label = locale.T("checkAslr"), Value = locale.T("aslrSystemOff"),
            Advice = locale.T(force ? "aslrEngineOn" : "aslrEngineOff") };
    }
}
}
