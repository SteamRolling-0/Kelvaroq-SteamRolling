// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Web.Script.Serialization;

namespace Kelvaroq {
internal sealed class SetupText {
    internal static readonly string[] Codes = InterfaceLanguages.Codes;
    internal static readonly string[] Names = InterfaceLanguages.Names;
    internal readonly string Code;
    internal readonly CultureInfo Culture;
    readonly Dictionary<string,string> strings;

    internal SetupText(string code) {
        Code = Codes.Contains(code) ? code : "en";
        Culture = CultureInfo.CreateSpecificCulture(Code);
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("setup-" + Code + ".json"))
        using (var reader = new StreamReader(stream))
            strings = new JavaScriptSerializer().Deserialize<Dictionary<string,string>>(reader.ReadToEnd());
    }
    internal string T(string key,params object[] args) {
        string value;
        if (!strings.TryGetValue(key,out value)) return key;
        return args.Length == 0 ? value : String.Format(Culture,value,args);
    }
    internal static string FromSystem() {
        return InterfaceLanguages.Match(CultureInfo.CurrentUICulture.Name) ?? "en";
    }
    internal string Backend { get { return Code == "pt-BR" ? "ptBR" : Code == "zh-CN" ? "zhCN" : Code; } }
}
}
