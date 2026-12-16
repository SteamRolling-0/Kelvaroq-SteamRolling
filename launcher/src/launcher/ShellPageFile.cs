// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;

namespace Kelvaroq {
internal sealed partial class Shell {
    PageFileNotice demoPageFile, shownPageFile;
    bool pageFilePending;

    bool SessionUsesCommit {
        get { return CommitAdvice.HeadroomOnly && (playing || warmGame != null); }
    }

    static PageFileNotice DemoPageFileNotice(string shot) {
        switch (shot) {
            case "library-pagefile-restart":
                return PageFileRestore.Notice(new[]{@"?:\pagefile.sys"},true,null);
            case "library-pagefile":
            case "details-pagefile":
                return PageFileRestore.Notice(new[]{@"C:\pagefile.sys 4096 4096"},false,12L << 30);
            case "library-pagefile-room":
                return PageFileRestore.Notice(new[]{@"C:\pagefile.sys 32768 32768"},false,50L << 30);
            case "details-pagefile-room":
                return PageFileRestore.Notice(new[]{@"C:\pagefile.sys 24576 24576"},false,58L << 30);
            default:
                return PageFileNotice.None;
        }
    }

    PageFileNotice ReadPageFileNotice() {
        if (!PageFileRestore.Enabled || SessionUsesCommit) return PageFileNotice.None;
        if (demo) return demoPageFile;
        if (Product.TestHeadless || CliRun != null) return PageFileNotice.None;
        return PageFileRestore.Notice(Requirements.PagingFiles(),pageFilePending,CommitAdvice.AvailableNow());
    }

    void RefreshPageFileNotice() {
        if (!working && (page == "library" || page == "details") && shownPageFile != ReadPageFileNotice())
            RenderPage(false);
    }

    void AddPageFileNotice(Panel body) {
        shownPageFile = ReadPageFileNotice();
        if (shownPageFile == PageFileNotice.None) return;
        bool restart = shownPageFile == PageFileNotice.Restart;
        if (!restart) pageFilePending = false;
        var dock = new DockPanel();
        var mark = Glyph(restart ? "\uE72C" : "\uE783",24,P("Base"));
        mark.Margin = new Thickness(0,0,14,0);
        dock.Children.Add(mark);
        var words = new StackPanel();
        string title = CommitAdvice.HeadroomOnly ? "commitGateTitle" : "pageFileFixed";
        words.Children.Add(Heading(T(restart ? "pageFileRestart" : title),22,P("Base")));
        if (!restart) {
            string advice = CommitAdvice.HeadroomOnly ? T("commitCloseApps") + " " : "";
            var hint = Text(advice + T("pageFileConsent"),15,P("Base"),500);
            hint.Margin = new Thickness(0,4,0,12);
            words.Children.Add(hint);
            var button = Btn(T("pageFileRestore"),RestorePageFile,"DangerStyle");
            button.IsEnabled = !working;
            button.Content = new TextBlock { Text = T("pageFileRestore"), TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center };
            button.HorizontalAlignment = HorizontalAlignment.Left;
            button.Background = P("Surface");
            button.Padding = new Thickness(18,8,18,8);
            button.MinHeight = 44;
            button.FontSize = 16;
            words.Children.Add(button);
        }
        dock.Children.Add(words);
        body.Children.Add(new Border { Background = P(restart ? "Amber" : "Danger"), Child = dock,
            Padding = new Thickness(16,14,16,14), Margin = new Thickness(0,0,0,16) });
    }

    void RestorePageFile() {
        if (demo || Product.TestHeadless || CliRun != null || working || SessionUsesCommit || shownPageFile != PageFileNotice.Fixed) return;
        var result = PageFileResult.Unchanged;
        Work(() => Task.Run(delegate {
            result = PageFileRestore.Restore(Requirements.PagingFiles,WindowsPowerShell.Elevated,CommitAdvice.AvailableNow);
        }),null,delegate {
            pageFilePending = result == PageFileResult.Verified;
        },delegate {
            if (result == PageFileResult.Failed) Toast(T("failedTitle"),T("pageFileFailed"),"error");
        });
    }
}
}
