// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Linq;
using System.Text;

namespace Kelvaroq {
internal static class LongLineChecks {
    internal static void Run() {
        Action<bool,string> need = (ok,what) => { if (!ok) throw new InvalidOperationException("longLine: " + what); };
        string users = "C:" + Path.DirectorySeparatorChar + "Users" + Path.DirectorySeparatorChar;
        var privacy = new DiagnosticPrivacy(users + "SampleAccount","SampleAccount","SAMPLE-PC");
        int most = DiagnosticPrivacy.LongestLine;
        string mark = DiagnosticPrivacy.Truncated;
        Func<int,string> breadcrumbs = count => {
            var b = new StringBuilder("ERROR present: the device was removed (DXGI_ERROR_DEVICE_HUNG 0x887a0006); DRED breadcrumbs:");
            for (int i = 0; b.Length < count; i++) b.Append(" [list ").Append(i).Append(" op 47 of 120: DrawIndexedInstanced, done 46]");
            return b.ToString();
        };
        string dred = breadcrumbs(40000);
        string head = "at " + users + "SampleAccount" + Path.DirectorySeparatorChar + "AppData" + Path.DirectorySeparatorChar + "engine.log on SAMPLE-PC from 192.0.2.20: ";
        string kept = privacy.Line(head + dred);
        need(kept.EndsWith(mark,StringComparison.Ordinal) && kept.Length <= most + mark.Length,"a long line not cut at " + most + " with its mark (" + kept.Length + ")");
        need(kept.Contains("DRED breadcrumbs:") && kept.Contains("DXGI_ERROR_DEVICE_HUNG 0x887a0006") && kept.Contains("[list 0 op 47 of 120"),"the device's reason and the first breadcrumbs not kept");
        need(!kept.Contains("SampleAccount") && !kept.Contains("SAMPLE-PC") && !kept.Contains("192.0.2.20") && kept.Contains("%USERPROFILE%") && kept.Contains("[ip]"),"the head not masked: " + kept.Substring(0,200));
        foreach (int shift in new[]{ 4, 7, 12 }) {
            string filler = new string('x',most - shift - 1) + " ";
            string across = privacy.Line(filler + "SampleAccount and SAMPLE-PC, then " + dred);
            need(across.EndsWith(mark,StringComparison.Ordinal) && !across.Contains("Sampl") && !across.Contains("SAMPL"),"a name across the cut half kept (" + shift + ")");
            string path = privacy.Line(filler + users + "SampleAccount" + Path.DirectorySeparatorChar + "Documents" + Path.DirectorySeparatorChar + "notes.txt " + dred);
            need(!path.Contains("Sampl") && !path.Contains("Users"),"a path across the cut half kept (" + shift + ")");
        }
        string huge = privacy.Line(breadcrumbs(300000));
        need(huge.EndsWith(mark,StringComparison.Ordinal) && huge.Length <= most + mark.Length && huge.StartsWith("ERROR present: the device was removed",StringComparison.Ordinal),"a very long line");
        var links = new StringBuilder();
        while (links.Length < 3 * most) links.Append("https://example.com/").Append(new string('p',400)).Append(' ');
        string shrunk = privacy.Line(links + users + "SampleAccount" + Path.DirectorySeparatorChar + "save.dat");
        need(shrunk.Length < most && !shrunk.EndsWith(mark,StringComparison.Ordinal) && shrunk.EndsWith("%USERPROFILE%" + Path.DirectorySeparatorChar + "save.dat",StringComparison.Ordinal),"a line long only before it is masked: " + shrunk.Substring(Math.Max(0,shrunk.Length - 80)));
        need(privacy.Line(new string('-',5) + "BEGIN" + " SAMPLE BLOCK" + new string('-',5) + " " + dred) == "[private line]","a long line of a secret not private");
        string pair = privacy.Line(new string('a',most - 1) + "\U0001F600" + dred);
        string body = pair.Substring(0,pair.Length - mark.Length);
        need(pair.EndsWith(mark,StringComparison.Ordinal) && !Char.IsHighSurrogate(body[body.Length - 1]),"half a character at the cut");
        string full = new string('y',most);
        need(privacy.Line(full) == full && privacy.Line("Device removed: 0x887a0005") == "Device removed: 0x887a0005","a line up to the limit changed");
        string log = "INFO start\n" + dred + "\nINFO after the loss\n";
        byte[] clean = privacy.Log(Encoding.UTF8.GetBytes(log),1 << 20,false);
        string said = clean == null ? "" : Encoding.UTF8.GetString(clean);
        var lines = said.Split('\n');
        need(lines.Length >= 3 && lines[0] == "INFO start" && lines[1].StartsWith("ERROR present: the device was removed",StringComparison.Ordinal)
            && lines[1].EndsWith(mark,StringComparison.Ordinal) && lines[2] == "INFO after the loss","the log's lines: " + said.Length);
        need(!said.Contains("[long line omitted]"),"a long line still dropped");
        Console.WriteLine("longLine: a long line keeps its head (" + most + " characters), masked, then \"" + mark.Trim() + "\"; never dropped");
    }
}
}
