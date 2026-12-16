using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;

namespace Kelvaroq {
internal sealed partial class SetupWindow {
    readonly Installed personalCopy, sharedCopy;
    bool? chosenScope;

    internal static bool? ChooseCopy(string language,Payload payload,Installed user,Installed machine,
            Action<SetupWindow> present = null) {
        var dialog = new SetupWindow(language,payload,null,false,false,null,user,machine);
        if (present == null) dialog.ShowDialog();
        else present(dialog);
        return dialog.chosenScope;
    }

    void CopyChoices(StackPanel content,StackPanel buttons) {
        content.Children.Add(Heading(T("chooseTarget"),26));
        CopyChoice(content,"chooseMine",personalCopy);
        CopyChoice(content,"chooseEveryone",sharedCopy);
        var cancel = Btn(T("cancel"),Close,"Ghost");
        cancel.IsCancel = true;
        AddButton(buttons,cancel);
    }

    void CopyChoice(StackPanel content,string key,Installed copy) {
        var panel = new StackPanel();
        var action = Btn(T(key),delegate {
            chosenScope = copy.AllUsers;
            Close();
        });
        action.HorizontalAlignment = HorizontalAlignment.Left;
        string path = SetupPlaces.Shown(copy.Location);
        AutomationProperties.SetHelpText(action,path);
        panel.Children.Add(action);
        var location = Text(path,14,P("Muted"));
        location.Margin = new Thickness(0,8,0,0);
        panel.Children.Add(location);
        content.Children.Add(Card(panel,18));
    }

    static bool CanRetarget { get { return Environment.GetEnvironmentVariable("KELVAROQ_SETUP_RETARGET") != "0"; } }
    SetupTarget Selection() {
        return new SetupTarget { AllUsers = allUsers, Folder = folder, Existing = installed };
    }
    void SelectTarget(bool shared,string path) {
        var next = SetupTarget.Select(shared,path,Installed.Find(false),Installed.Find(true));
        if (!Selection().SameOperation(next)) {
            string description = next.Existing == null ? T("welcomeLine",Version) : T("updateLine",next.Existing.Version,Version);
            string prompt = description + "\n" + SetupPlaces.Shown(next.Folder) + "\n" + T(next.AllUsers ? "allUsersHint" : "perUserHint");
            if (MessageBox.Show(this,prompt,Title,MessageBoxButton.YesNo,MessageBoxImage.Question,MessageBoxResult.No) != MessageBoxResult.Yes) {
                Show("welcome",false);
                return;
            }
        }
        installed = next.Existing;
        allUsers = next.AllUsers;
        folder = next.Folder;
        Show("welcome",false);
    }
    void Welcome(StackPanel content,StackPanel buttons) {
        content.Children.Add(Heading(T("welcomeTitle"),26));
        string line = installed != null ? T("updateLine",installed.Version,Version) : T("welcomeLine",Version);
        var l = Hints.Mark(Text(line,14,P("Muted"))); l.Margin = new Thickness(0,6,0,0); content.Children.Add(l);
        var licence = new StackPanel();
        var lh = new DockPanel();
        var toggle = Btn(licenseOpen ? T("licenseHide") : T("licenseFull"),delegate { licenseOpen = !licenseOpen; Show("welcome",false); },"Ghost",0xE8A5);
        DockPanel.SetDock(toggle,Dock.Right); lh.Children.Add(toggle);
        lh.Children.Add(Text(T("licenseTitle"),15,P("Ink"),600));
        licence.Children.Add(lh);
        var summary = Hints.Mark(Text(T("licenseSummary"),13,P("Muted"))); summary.Margin = new Thickness(0,6,0,0); licence.Children.Add(summary);
        if (licenseOpen) {
            var full = new TextBox { Text = Gpl(), IsReadOnly = true, TextWrapping = TextWrapping.Wrap, FontFamily = Mono, FontSize = 11, Foreground = P("Ink"),
                Background = P("Field"), BorderBrush = P("Edge"), BorderThickness = new Thickness(1), Padding = new Thickness(10), Height = 150,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Margin = new Thickness(0,10,0,0) };
            AutomationProperties.SetName(full,T("licenseTitle"));
            licence.Children.Add(full);
        }
        content.Children.Add(Card(licence,18));
        var where = new StackPanel();
        var wh = new DockPanel();
        var change = Btn(T("change"),delegate {
            string chosen = FolderPicker.Show(this,T("folderPick"),Directory.Exists(folder) ? folder : System.IO.Path.GetDirectoryName(folder));
            if (chosen == null) return;
            SelectTarget(allUsers,System.IO.Path.GetFileName(chosen.TrimEnd('\\')).Equals("Kelvaroq",StringComparison.OrdinalIgnoreCase) ? chosen.TrimEnd('\\') : System.IO.Path.Combine(chosen,"Kelvaroq"));
        },"Button",0xE8DA);
        change.IsEnabled = installed == null && CanRetarget;
        DockPanel.SetDock(change,Dock.Right); wh.Children.Add(change);
        var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        words.Children.Add(Text(T("folderTitle"),15,P("Ink"),600));
        var path = Text(SetupPlaces.Shown(folder),12.5,P("Muted")); path.FontFamily = Mono; path.Margin = new Thickness(0,4,0,0); words.Children.Add(path);
        wh.Children.Add(words);
        where.Children.Add(wh);
        long need = payload != null ? payload.installed_bytes : 0, free = SetupPlaces.Free(folder);
        if (need > 0) {
            bool short_ = free >= 0 && free < need + (64L << 20);
            var space = Text(short_ ? T("noSpace",System.IO.Path.GetPathRoot(folder),SetupPlaces.Size(need,text.Culture),SetupPlaces.Size(free,text.Culture))
                                    : T("space",SetupPlaces.Size(need,text.Culture),free >= 0 ? SetupPlaces.Size(free,text.Culture) : "?"),12,short_ ? P("Danger") : P("Faint"));
            space.Margin = new Thickness(0,6,0,0); where.Children.Add(space);
        }
        where.Children.Add(new Border { Height = 1, Background = P("Edge"), Margin = new Thickness(0,14,0,12) });
        var everyone = new DockPanel();
        var check = new CheckBox { Style = S("Switch"), IsChecked = allUsers, IsEnabled = CanRetarget, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(check,T("allUsers"));
        check.Checked += delegate { Guard(delegate { SelectTarget(true,null); }); };
        check.Unchecked += delegate { Guard(delegate { SelectTarget(false,null); }); };
        DockPanel.SetDock(check,Dock.Right); everyone.Children.Add(check);
        var ew = new StackPanel();
        ew.Children.Add(Text(T("allUsers"),14,P("Ink"),600));
        var eh = Hints.Mark(Text(T(allUsers ? "allUsersHint" : "perUserHint"),12.5,P("Muted"))); eh.Margin = new Thickness(0,3,0,0); ew.Children.Add(eh);
        everyone.Children.Add(ew);
        where.Children.Add(everyone);
        content.Children.Add(Card(where));
        if (payload == null) { var none = Text(T("noPayload"),12.5,P("Amber")); none.Margin = new Thickness(2,12,0,0); content.Children.Add(none); }
        int build = Capturing ? 26100 : SetupPlaces.WindowsBuild;
        bool tooOld = build > 0 && build < SetupPlaces.MinimumBuild;
        if (tooOld) { var old = Text(T("windowsTooOld",build),13,P("Danger"),600); old.Margin = new Thickness(2,12,0,0); content.Children.Add(old); }
        AddButton(buttons,Btn(T("cancel"),delegate { Close(); },"Ghost"));
        var go = Main(T(installed != null ? (installed.Version == Version ? "reinstall" : "update") : "install"),
            "Kelvaroq " + Version + (need > 0 ? "  ·  " + SetupPlaces.Size(need,text.Culture) : ""),"download",StartInstall);
        go.IsEnabled = payload != null && !tooOld;
        AddButton(buttons,go);
        if (!Capturing) Dispatcher.BeginInvoke(new Action(delegate { go.Focus(); }),DispatcherPriority.Input);
    }
    string Gpl() {
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("LICENSE.txt"))
        using (var reader = new StreamReader(stream)) return reader.ReadToEnd();
    }
    void ApplyShortcuts() {
        if (Capturing || (desktop && startMenu)) return;
        try {
            var start = Selection().ShortcutWorker(!desktop,!startMenu);
            if (start == null) SetupPlaces.RemoveShortcuts(!desktop,!startMenu,false);
            else Process.Start(start);
        } catch (Exception e) { if (!(e is IOException || e is UnauthorizedAccessException || e is System.ComponentModel.Win32Exception)) throw; }
    }
}
}
