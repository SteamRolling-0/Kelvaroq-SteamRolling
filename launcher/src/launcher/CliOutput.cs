// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;

namespace Kelvaroq {
internal static partial class Cli {
    internal static void Utf8Console() {
        try {
            if (Console.IsOutputRedirected) Console.SetOut(Utf8(Console.OpenStandardOutput()));
            if (Console.IsErrorRedirected) Console.SetError(Utf8(Console.OpenStandardError()));
        } catch (IOException) {}
    }
    internal static TextWriter Utf8(Stream stream) { return new StreamWriter(stream,new System.Text.UTF8Encoding(false)) { AutoFlush = true }; }
}
}
