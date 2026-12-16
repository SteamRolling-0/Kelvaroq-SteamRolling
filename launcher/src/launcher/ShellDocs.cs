// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Diagnostics;
using System.IO;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    string GuidePath(string topic) { return demo ? Guides.Name(topic,locale.Code) : Guides.Find(Product.Base,topic,locale.Code); }
    Button DocsButton(string topic,string caption = null,string style = "Ghost") {
        return GuideButton(GuidePath(topic),caption ?? T("docsGuide"),style);
    }
    Button NotesButton(string caption,string style) {
        return GuideButton(demo ? Guides.ReleaseNotes : Guides.Notes(Product.Base),caption,style);
    }
    Button GuideButton(string path,string caption,string style) {
        if (path == null) return null;
        var button = Btn(caption,delegate { OpenGuide(path); },style,Icons.Of("file-text"));
        button.ToolTip = Path.GetFileName(path);
        return button;
    }
    void OpenGuide(string path) {
        if (OpenProbe != null) { OpenProbe(path); return; }
        if (demo) return;
        if (!File.Exists(path)) { RenderPage(false); return; }
        try { Process.Start(new ProcessStartInfo(path) { UseShellExecute = true }); }
        catch (System.ComponentModel.Win32Exception) {
            Process.Start(new ProcessStartInfo(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows),"notepad.exe"),"\"" + path + "\"") { UseShellExecute = false });
        }
    }
}
}
