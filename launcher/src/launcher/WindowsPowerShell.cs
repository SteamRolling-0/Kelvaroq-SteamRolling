// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Text;

namespace Kelvaroq {
internal static class WindowsPowerShell {
    internal static string Arguments(string script) {
        return "-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand " + Convert.ToBase64String(Encoding.Unicode.GetBytes(script));
    }
    internal static string Decoded(string arguments) {
        string marker = "-EncodedCommand ";
        int at = arguments.IndexOf(marker,StringComparison.Ordinal);
        return at < 0 ? null : Encoding.Unicode.GetString(Convert.FromBase64String(arguments.Substring(at + marker.Length)));
    }
    internal static string Executable { get { return Path.Combine(Environment.SystemDirectory,"WindowsPowerShell","v1.0","powershell.exe"); } }

    internal static int Elevated(string program,string arguments) {
        if (Product.TestHeadless) throw new InvalidOperationException("no elevation in the headless tests");
        using (var p = Process.Start(StartInfo(program,arguments))) {
            if (!p.WaitForExit(120000)) {
                try { p.Kill(); } catch (InvalidOperationException) {} catch (Win32Exception) {}
                return -1;
            }
            return p.ExitCode;
        }
    }

    internal static ProcessStartInfo StartInfo(string program,string arguments) {
        return new ProcessStartInfo(program,arguments) { UseShellExecute = true, Verb = "runas", WindowStyle = ProcessWindowStyle.Hidden,
            WorkingDirectory = Environment.SystemDirectory };
    }
}
}
