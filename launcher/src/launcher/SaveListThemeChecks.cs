// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Kelvaroq {
internal sealed partial class Shell {
    static void SaveListCheck(bool ok,string detail) {
        if (!ok) throw new InvalidOperationException("saveListTheme: " + detail);
    }

    internal static void SaveListThemeChecks(string home) {
        const string key = "KELVAROQ_SAVE_LIST_THEME";
        string previous = Environment.GetEnvironmentVariable(key);
        bool still = Motion.Still;
        var rendering = RenderOptions.ProcessRenderMode;
        try {
            RenderOptions.ProcessRenderMode = System.Windows.Interop.RenderMode.SoftwareOnly;
            UiContext();
            Motion.Still = true;
            SaveListCheck(!SystemParameters.HighContrast,"requires a standard desktop palette");
            foreach (string flag in new[]{null,"1","0"}) {
                Environment.SetEnvironmentVariable(key,flag);
                foreach (string theme in new[]{"dark","light"}) {
                    var shell = new Shell(home,new Preferences { theme = theme, language = "en", onboarded = true },true);
                    try {
                        SaveListCheck(shell.saveListTheme == (flag != "0") && shell.dark == (theme == "dark"),"configuration");
                        Point reference = shell.ShowSaveCards();
                        foreach (int count in new[]{1,2}) {
                            ((ListBoxItem)shell.saveFilesList.Items[2]).IsSelected = count == 2;
                            foreach (int percent in new[]{100,150})
                                shell.CheckSaveQuestion((flag ?? "default") + " " + theme + " " + percent + "% " + count,count,percent / 100.0,reference);
                        }
                        foreach (var list in new[]{shell.saveFilesList,shell.historyList}) {
                            shell.ApplySaveListTemplate(list,true);
                            SaveListCheck(list.ReadLocalValue(Control.TemplateProperty) == DependencyProperty.UnsetValue,"high contrast");
                            shell.ApplySaveListTemplate(list,false);
                            SaveListCheck((list.Template == shell.Resources["SaveListTemplate"]) == (flag != "0"),"restore template");
                        }
                    } finally { shell.Close(); }
                }
            }
        } finally {
            Environment.SetEnvironmentVariable(key,previous);
            Motion.Still = still;
            RenderOptions.ProcessRenderMode = rendering;
        }
    }

    Point ShowSaveCards() {
        WindowStartupLocation = WindowStartupLocation.Manual;
        Left = Top = -24000;
        Width = 1280; Height = 920; ShowInTaskbar = false;
        Show();
        layout.Children.Clear();
        layout.ColumnDefinitions.Clear();
        layout.Background = P("Base");
        var cards = new Columns { MinColumn = 440 };
        layout.Children.Add(cards);
        SaveFilesCard(cards);
        Saves(cards);
        var reference = new ListBox { Height = 48, Background = Brushes.Transparent, BorderThickness = new Thickness(0) };
        Card(cards,null).Children.Add(reference);
        historyList.MaxHeight = 170;
        saveFilesList.SelectedIndex = 0;
        UpdateLayout();
        SaveListCheck(saveFilesList.SelectionMode == SelectionMode.Extended && historyList.SelectionMode == SelectionMode.Single,"selection modes");
        foreach (var list in new[]{saveFilesList,historyList}) {
            SaveListCheck(saveListTheme ? list.Template == Resources["SaveListTemplate"] :
                list.ReadLocalValue(Control.TemplateProperty) == DependencyProperty.UnsetValue,"template");
            var scroll = Below<ScrollViewer>(list).Single();
            SaveListCheck(scroll.ScrollableHeight > 0 && scroll.HorizontalScrollBarVisibility == ScrollBarVisibility.Disabled &&
                Below<ScrollBar>(scroll).Any(b => b.Orientation == Orientation.Vertical && b.IsVisible),"vertical scroll bar");
            scroll.ScrollToEnd(); UpdateLayout();
            SaveListCheck(scroll.VerticalOffset > 0,"scroll down");
            scroll.ScrollToTop(); UpdateLayout();
        }
        return reference.TranslatePoint(new Point(10,12),root);
    }

    void CheckSaveQuestion(string step,int count,double scale,Point reference) {
        bool invoked = false;
        saveDelete.Focus();
        var before = SaveFrame(root,scale);
        string title = count == 1 ? T("saveDeleteOne",((SaveSlot)((ListBoxItem)saveFilesList.Items[0]).Tag).Label) : T("saveDeleteMany",count);
        Ask(title,T("saveDeleteBody"),T("saveDelete").TrimEnd('…'),delegate { invoked = true; },true);
        UpdateLayout();
        var shade = (Grid)overlay.Children[0];
        var cancel = Below<Button>(shade).Single(b => NameOf(b) == T("cancel"));
        Func<bool> focused = () => cancel.IsKeyboardFocused || FocusManager.GetFocusedElement(this) == cancel;
        Pump(focused,1500);
        SaveListCheck(focused() && !layout.IsEnabled && !saveDelete.IsEnabled && !saveDelete.Focus(),step + " cancel focus");
        foreach (var list in new[]{saveFilesList,historyList}) {
            var point = list.TranslatePoint(new Point(8,16),root);
            SaveListCheck(!list.IsEnabled && !list.Focus() && root.InputHitTest(point) == shade,step + " input blocked");
        }
        cancel.RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice,PresentationSource.FromVisual(cancel),0,Key.Delete) {
            RoutedEvent = Keyboard.KeyDownEvent
        });
        SaveListCheck(focused() && !invoked && !working && overlay.Children.Count == 1 &&
            saveFilesList.SelectedItems.Count == count && historyList.SelectedIndex == 0,step + " background action");
        var disabled = SaveFrame(layout,scale);
        var covered = SaveFrame(root,scale);
        var escape = new KeyEventArgs(Keyboard.PrimaryDevice,PresentationSource.FromVisual(cancel),0,Key.Escape) {
            RoutedEvent = Keyboard.PreviewKeyDownEvent
        };
        cancel.RaiseEvent(escape);
        var after = SaveFrame(root,scale);
        SaveListCheck(escape.Handled && overlay.Children.Count == 0 && layout.IsEnabled && saveDelete.IsEnabled &&
            saveFilesList.IsEnabled && historyList.IsEnabled && !invoked && !working,step + " escape");
        SaveListCheck(saveFilesList.SelectedItems.Count == count && ((ListBoxItem)saveFilesList.Items[0]).IsSelected &&
            ((ListBoxItem)saveFilesList.Items[2]).IsSelected == (count == 2) && historyList.SelectedIndex == 0,step + " selection");
        var fill = saveListTheme ? pal["Surface"] : SavePixel(disabled,reference);
        CheckSavePixels(step + " files",saveFilesList,fill,before,disabled,covered,after);
        CheckSavePixels(step + " history",historyList,fill,before,disabled,covered,after);
    }

    static RenderTargetBitmap SaveFrame(FrameworkElement element,double scale) {
        element.UpdateLayout();
        var frame = new RenderTargetBitmap((int)Math.Ceiling(element.ActualWidth * scale),(int)Math.Ceiling(element.ActualHeight * scale),
            96 * scale,96 * scale,PixelFormats.Pbgra32);
        frame.Render(element);
        return frame;
    }

    static Color SavePixel(BitmapSource frame,Point at) {
        int x = (int)(at.X * frame.DpiX / 96), y = (int)(at.Y * frame.DpiY / 96);
        var bytes = new byte[4];
        frame.CopyPixels(new Int32Rect(x,y,1,1),bytes,4,0);
        return Color.FromArgb(bytes[3],bytes[2],bytes[1],bytes[0]);
    }

    static bool SaveColorNear(Color actual,Color expected) {
        return actual.A == 255 && Math.Abs(actual.R - expected.R) <= 2 &&
            Math.Abs(actual.G - expected.G) <= 2 && Math.Abs(actual.B - expected.B) <= 2;
    }

    void CheckSavePixels(string step,ListBox list,Color fill,BitmapSource before,BitmapSource disabled,BitmapSource covered,BitmapSource after) {
        var row = (ListBoxItem)list.Items[1];
        var selected = (ListBoxItem)list.Items[0];
        var shade = pal["Shade"];
        Func<byte,byte,byte> blend = (front,back) => (byte)((front * shade.A + back * (255 - shade.A) + 127) / 255);
        var points = new[] {
            row.TranslatePoint(new Point(6,5),root),
            row.TranslatePoint(new Point(row.ActualWidth / 2,5),root),
            row.TranslatePoint(new Point(row.ActualWidth - 6,5),root),
            list.TranslatePoint(new Point(list.ActualWidth - 2,18),root),
            selected.TranslatePoint(new Point(8,6),root)
        };
        for (int i = 0; i < points.Length; i++) {
            var point = points[i];
            var start = SavePixel(before,point);
            var under = SavePixel(disabled,point);
            var seen = SavePixel(covered,point);
            bool marked = i == points.Length - 1;
            SaveListCheck(SaveColorNear(start,pal[marked ? "Selection" : "Surface"]) &&
                SaveColorNear(SavePixel(after,point),start),step + " rest/escape " + i);
            Color expected = marked ? pal["Selection"] : fill;
            var target = Color.FromRgb(blend(shade.R,expected.R),blend(shade.G,expected.G),blend(shade.B,expected.B));
            SaveListCheck(SaveColorNear(seen,target),step + " veil " + i + " expected=" + target + " actual=" + seen);
            SaveListCheck(SaveColorNear(under,expected),step + " disabled " + i + " actual=" + under);
        }
        Console.WriteLine("saveListTheme: " + step + " ok " + SavePixel(before,points[0]) + " " +
            SavePixel(disabled,points[0]) + " " + SavePixel(covered,points[0]) + " " + SavePixel(after,points[0]));
    }
}
}
