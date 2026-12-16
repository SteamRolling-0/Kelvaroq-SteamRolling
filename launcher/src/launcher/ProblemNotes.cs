// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Text.RegularExpressions;

namespace Kelvaroq {
internal static class ProblemNotes {
    internal const string EmailMask = "[e-mail]", LinkMask = "[link]";
    static readonly Regex Email = new Regex(@"(?<![\w.+-])(?:mailto:)?[\w.+-]+@[\w-]+(?:\.[\w-]+)+",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    static readonly Regex Link = new Regex(@"\b(?:[a-z][a-z0-9+.-]{1,15}://|www\.)[^\s<>""]+",RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    internal static string Mask(string text) {
        if (String.IsNullOrEmpty(text)) return text;
        return Link.Replace(Email.Replace(text,EmailMask),m => {
            string url = m.Value;
            int keep = url.Length;
            while (keep > 0 && (".,;:!?'\"’”»".IndexOf(url[keep - 1]) >= 0 || Unopened(url,keep))) keep--;
            return LinkMask + url.Substring(keep);
        });
    }
    static bool Unopened(string url,int keep) {
        int pair = ")]}".IndexOf(url[keep - 1]);
        if (pair < 0) return false;
        char open = "([{"[pair], close = url[keep - 1];
        int depth = 0;
        for (int i = 0; i < keep; i++) { if (url[i] == open) depth++; else if (url[i] == close) depth--; }
        return depth < 0;
    }
}
}
