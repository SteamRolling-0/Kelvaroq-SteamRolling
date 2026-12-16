using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Web.Script.Serialization;
using Microsoft.Win32.SafeHandles;

namespace Kelvaroq {
internal sealed class SharedUpdateFile {
    [StructLayout(LayoutKind.Sequential)]
    struct FileInfo {
        internal uint Attributes, CreatedLow, CreatedHigh, AccessLow, AccessHigh, WriteLow, WriteHigh;
        internal uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow;
        internal long Written { get { return ((long)WriteHigh << 32) | WriteLow; } }
    }

    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool GetFileInformationByHandle(SafeFileHandle file,out FileInfo info);
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern SafeFileHandle CreateFileW(string path,uint access,uint share,IntPtr security,uint disposition,uint flags,IntPtr template);
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool SetFileInformationByHandle(SafeFileHandle file,int info,ref int disposition,uint size);

    readonly string path;
    readonly FileInfo info;
    readonly byte[] bytes;
    readonly int limit;

    SharedUpdateFile(string path,FileStream file,int limit) {
        this.path = path;
        this.limit = limit;
        if (!ProfileFile.SingleFile(file.SafeFileHandle,path) || file.Length > limit ||
            !GetFileInformationByHandle(file.SafeFileHandle,out info) ||
            (info.Attributes & (uint)FileAttributes.ReparsePoint) != 0) throw new IOException();
        using (var buffer = new MemoryStream()) {
            file.CopyTo(buffer);
            bytes = buffer.ToArray();
        }
    }

    internal static SharedUpdateFile Read(string path,int limit = 8 * 1024 * 1024) {
        using (var file = File.OpenRead(path)) return new SharedUpdateFile(path,file,limit);
    }

    internal string Text {
        get { using (var input = new StreamReader(new MemoryStream(bytes))) return input.ReadToEnd(); }
    }

    internal bool Same(SharedUpdateFile other) {
        return other != null && info.Volume == other.info.Volume && info.IndexHigh == other.info.IndexHigh &&
            info.IndexLow == other.info.IndexLow && info.Written == other.info.Written && bytes.SequenceEqual(other.bytes);
    }

    internal SharedUpdateFile Notice(string tag,bool applied) {
        if (Environment.GetEnvironmentVariable("KELVAROQ_LEGACY_NOTICE") == "0" ||
            String.IsNullOrEmpty(tag) || !System.Text.RegularExpressions.Regex.IsMatch(tag,@"\Av[0-9]+\.[0-9]+\.[0-9]+-test\.[0-9]+\z"))
            return null;
        string version = tag.Substring(1);
        string queue = Path.GetDirectoryName(path);
        try {
            var notice = Read(Path.Combine(Path.GetDirectoryName(queue),"notice.json"),65536);
            if (applied) {
                string staged = Path.Combine(queue,tag,"staged");
                if (!Directory.Exists(staged) || notice.info.Written > info.Written ||
                    notice.info.Written < Directory.GetLastWriteTimeUtc(staged).ToFileTimeUtc()) return null;
            } else if (notice.info.Written < info.Written) return null;
            var doc = new JavaScriptSerializer().Deserialize<Dictionary<string,object>>(notice.Text);
            if (doc == null || doc.Count != 4 || !doc.ContainsKey("id") || !doc.ContainsKey("kind") ||
                !doc.ContainsKey("version") || !doc.ContainsKey("text") || doc["id"] as string != "update-" + version ||
                doc["kind"] as string != "update" || doc["version"] as string != version) return null;
            var text = doc["text"] as Dictionary<string,object>;
            var locales = InterfaceLanguages.Bundled;
            return text != null && (text.Count == 7 || text.Count == locales.Length) &&
                locales.Take(text.Count).All(text.ContainsKey) &&
                text.Values.All(v => v is string && ((string)v).Contains(version))
                ? notice : null;
        } catch (Exception e) {
            if (!(Unavailable(e) || e is ArgumentException || e is InvalidOperationException || e is FormatException ||
                e is OverflowException)) throw;
            return null;
        }
    }

    static bool Unavailable(Exception e) {
        return e is IOException || e is UnauthorizedAccessException || e is System.Security.SecurityException;
    }

    internal void RetireNotice() {
        try { Retire(null); }
        catch (Exception e) { if (!Unavailable(e)) throw; }
    }

    internal void Retire(SharedUpdateFile notice) {
        const uint readDelete = 0x80010000, openExisting = 3, openReparsePoint = 0x00200000;
        using (var handle = CreateFileW(path,readDelete,0,IntPtr.Zero,openExisting,openReparsePoint,IntPtr.Zero)) {
            if (handle.IsInvalid) {
                int error = Marshal.GetLastWin32Error();
                if (error == 2 || error == 3) return;
                throw new IOException();
            }
            using (var stream = new FileStream(handle,FileAccess.Read)) {
                if (!Same(new SharedUpdateFile(path,stream,limit))) return;
                int remove = 1;
                if (!SetFileInformationByHandle(handle,4,ref remove,4)) throw new IOException();
                if (notice != null) notice.RetireNotice();
            }
        }
    }
}
}
