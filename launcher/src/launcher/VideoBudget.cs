// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Globalization;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;

namespace Kelvaroq {
internal static class VideoBudget {
    internal static bool Wide { get { return Environment.GetEnvironmentVariable("KELVAROQ_VRAM_WIDE_LIMITS") != "0"; } }
    internal const int Minimum = 2048;

    internal static bool Accepts(long mib) {
        return Wide ? mib == 0 || (mib >= Minimum && mib <= Int32.MaxValue)
            : GameMenu.Limits.Any(n => n == mib);
    }

    internal static int Capacity(Gpu gpu) {
        return gpu == null ? 0 : (int)Math.Min(Int32.MaxValue,Math.Max(0,gpu.vram >> 20));
    }

    internal static int[] Steps(int capacity) {
        int gib = capacity / 1024;
        var list = GameMenu.Limits.Where(n => n <= capacity).ToList();
        for (int n = 18; n <= gib; n += 2) list.Add(n * 1024);
        return list.ToArray();
    }

    internal static bool TryMib(string text,int capacity,out int mib) {
        string digits = (text ?? "").Trim();
        return Int32.TryParse(digits,NumberStyles.None,CultureInfo.InvariantCulture,out mib)
            && mib >= Minimum && mib <= capacity && digits.All(c => c >= '0' && c <= '9');
    }
}

internal sealed partial class Shell {
    void VideoBudgetRow(Panel panel,string name,string when,string hint,int value,bool edit,Action<int> save) {
        int capacity = VideoBudget.Capacity(SettingsGpu);
        var steps = VideoBudget.Steps(capacity);
        int selected = Array.IndexOf(steps,value);
        var controls = new WrapPanel { Orientation = Orientation.Horizontal, IsEnabled = edit };
        var labels = steps.Select(n => n == 0 ? M("menu.prompts.auto") : BudgetText(n)).ToList();
        if (selected < 0 && value >= VideoBudget.Minimum && value <= capacity) {
            selected = labels.Count;
            labels.Add(BudgetText(value));
        } else if (selected < 0) {
            hint += " " + M("panel.limit") + " · " + BudgetText(value);
        }
        var picker = Choices(name,labels.ToArray(),selected,i => {
            if (i < steps.Length) save(steps[i]);
        },edit);
        if (selected < 0) picker.SelectedIndex = -1;
        controls.Children.Add(picker);
        var error = Text("",12.5,P("Amber"));
        error.Visibility = Visibility.Collapsed;
        if (edit && capacity >= VideoBudget.Minimum) {
            string unit = M("panel.mib");
            string range = T("cardBudgetRange",capacity.ToString(CultureInfo.InvariantCulture));
            var field = new TextBox { Style = S("FieldStyle"), Width = 84, VerticalAlignment = VerticalAlignment.Center,
                Margin = new Thickness(8,0,4,0), ToolTip = range,
                Text = value > 0 && value <= capacity ? value.ToString(CultureInfo.InvariantCulture) : "" };
            AutomationProperties.SetName(field,name + " (" + unit + ")");
            controls.Children.Add(field);
            var suffix = Text(unit,13,P("Muted"));
            suffix.VerticalAlignment = VerticalAlignment.Center;
            controls.Children.Add(suffix);
            Action apply = delegate {
                int mib;
                if (VideoBudget.TryMib(field.Text,capacity,out mib)) save(mib);
                else {
                    error.Text = range;
                    error.Visibility = Visibility.Visible;
                    field.Focus();
                }
            };
            var ok = Btn(T("ok"),apply);
            ok.Margin = new Thickness(8,0,0,0);
            controls.Children.Add(ok);
            field.TextChanged += (sender,e) => { error.Visibility = Visibility.Collapsed; e.Handled = true; };
            ok.Click += (sender,e) => { e.Handled = error.Visibility == Visibility.Visible; };
            field.PreviewKeyDown += (sender,e) => {
                if (e.Key != Key.Enter) return;
                e.Handled = true;
                ok.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            };
        }
        Opt(panel,name,when,hint,controls,error);
    }
}
}
