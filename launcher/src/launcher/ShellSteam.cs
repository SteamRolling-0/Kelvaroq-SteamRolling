// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.IO;
using System.Threading.Tasks;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    static string SteamProgram {
        get {
            string own = Path.Combine(Product.Base,"kelvaroq-desktop.exe");
            return File.Exists(own) ? own : System.Reflection.Assembly.GetExecutingAssembly().Location;
        }
    }
    void SteamButton(WrapPanel actions,GameEntry g) {
        string root = demo ? null : Steam.Root();
        if (!demo && root == null) return;
        int added = 0;
        if (!demo) try { added = Steam.Count(root,SteamProgram,g.path); } catch (Exception e) { if (!Diagnostics.Unavailable(e)) throw; }
        var button = Add(actions,Btn(T(added > 0 ? "steamRemove" : "steamAdd"),delegate { if (!demo) SteamChange(g,root,added == 0); },"Button",GlyphOf(0xE7FC)));
        WhilePlaying(button);
    }
    void SteamChange(GameEntry g,string root,bool add) {
        if (Steam.Users(root).Count == 0) { Toast(T("steamNoUser"),T("steamNoUserBody"),"error"); return; }
        Action change = delegate {
            int done = 0; bool closed = true;
            GamePackage package = null;
            try { package = GamePackage.Read(Installation.Select(g.path).Root); } catch (Exception e) { if (!(e is Problem || Diagnostics.Unavailable(e))) throw; }
            string program = SteamProgram, name = g.Title;
            Work(() => Task.Run(delegate {
                closed = Steam.Shutdown(root);
                if (!closed) return;
                done = add ? Steam.Add(root,program,g.path,name,package) : Steam.Remove(root,program,g.path,name);
            }),T("busy"),null,delegate {
                if (!closed) Toast(T("steamCloseFailed"),null,"error");
                else if (add) Toast(T("steamAdded",done),T("steamAddedBody"),"success");
                else Toast(T("steamRemoved"),null,"success");
                RenderPage(false);
            });
        };
        if (Steam.Running()) Ask(T("steamClose"),T("steamCloseBody"),T(add ? "steamCloseAndAdd" : "steamCloseAndRemove"),change);
        else change();
    }

    bool closeAfterPlay;
    internal void PlayFromSteam(string path) {
        closeAfterPlay = true;
        OpenArgument(path);
    }
    void SteamRequested() {
        string request = Path.Combine(home,Product.SteamRequest);
        if (!File.Exists(request)) return;
        if (working) return;
        try { File.Delete(request); } catch (IOException) {} catch (UnauthorizedAccessException) {}
        if (WarmGivesWay) { warmSkip = true; closeAfterWarmup = true; UpdateWarm(); return; }
        if (warmGame != null) return;
        Close();
    }
}
}
