// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Kelvaroq {
internal static class Hints {
    internal static readonly DependencyProperty IsHintProperty = DependencyProperty.RegisterAttached("IsHint",typeof(bool),typeof(Hints),new FrameworkPropertyMetadata(false));
    internal static T Mark<T>(T e) where T : DependencyObject { if (e != null) e.SetValue(IsHintProperty,true); return e; }
    internal static bool Is(DependencyObject e) { return (bool)e.GetValue(IsHintProperty); }
}
internal static class CopyCount {
    static readonly System.Web.Script.Serialization.JavaScriptSerializer Json = new System.Web.Script.Serialization.JavaScriptSerializer();
    static readonly Regex Word = new Regex(@"[\p{L}\p{N}][\p{L}\p{N}'’\-]*");
    internal static void Write(FrameworkElement top,string file,Size size,int depth = 4) {
        var texts = new List<KeyValuePair<string,bool>>();
        Collect(top,top,new Rect(size),false,texts);
        int words = texts.Sum(t => Word.Matches(t.Key).Count), hints = texts.Count(t => t.Value), hintWords = texts.Where(t => t.Value).Sum(t => Word.Matches(t.Key).Count);
        var parts = file.Split(Path.DirectorySeparatorChar,'/');
        string shot = Path.GetFileNameWithoutExtension(file), dims = depth == 4 ? parts[parts.Length - 2] : size.Width + "x" + size.Height;
        string theme = parts[parts.Length - depth + 1], lang = parts[parts.Length - depth];
        string root = String.Join(Path.DirectorySeparatorChar.ToString(),parts.Take(parts.Length - depth));
        var line = new StringBuilder("{");
        line.Append("\"lang\":").Append(Json.Serialize(lang)).Append(",\"theme\":").Append(Json.Serialize(theme)).Append(",\"size\":").Append(Json.Serialize(dims));
        line.Append(",\"shot\":").Append(Json.Serialize(shot)).Append(",\"words\":").Append(words).Append(",\"hints\":").Append(hints).Append(",\"hintWords\":").Append(hintWords);
        line.Append(",\"texts\":").Append(Json.Serialize(texts.Select(t => (t.Value ? "· " : "") + t.Key).ToList())).Append("}\n");
        File.AppendAllText(Path.Combine(root,"copy-metrics.jsonl"),line.ToString(),new UTF8Encoding(false));
    }
    static void Collect(DependencyObject node,FrameworkElement top,Rect view,bool hint,List<KeyValuePair<string,bool>> texts) {
        var ui = node as UIElement;
        if (ui != null && (ui.Visibility != Visibility.Visible || ui.Opacity < 0.05)) return;
        hint = hint || Hints.Is(node);
        var block = node as TextBlock;
        if (block != null) {
            string text = block.Text;
            if (!String.IsNullOrWhiteSpace(text) && block.ActualWidth > 0 && block.ActualHeight > 0) {
                Rect at;
                try { at = block.TransformToAncestor(top).TransformBounds(new Rect(block.RenderSize)); } catch (InvalidOperationException) { return; }
                if (at.IntersectsWith(view)) texts.Add(new KeyValuePair<string,bool>(text.Trim(),hint));
            }
            return;
        }
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(node); i++) Collect(VisualTreeHelper.GetChild(node,i),top,view,hint,texts);
    }
}
}
