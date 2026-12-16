using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Kelvaroq {
internal static class ProfileFile {
    [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)]
    static extern uint GetFinalPathNameByHandleW(SafeFileHandle h,StringBuilder path,uint size,uint flags);
    [StructLayout(LayoutKind.Sequential)]
    struct StandardInfo {
        internal long AllocationSize, EndOfFile;
        internal uint Links;
        internal byte DeletePending, Directory;
    }
    [DllImport("kernel32.dll",SetLastError=true)]
    static extern bool GetFileInformationByHandleEx(SafeFileHandle h,int info,out StandardInfo standard,uint bytes);
    internal static bool SingleFile(SafeFileHandle handle,string path) {
        StandardInfo info;
        return Matches(handle,path) && GetFileInformationByHandleEx(handle,1,out info,(uint)Marshal.SizeOf(typeof(StandardInfo))) &&
            info.Links == 1 && info.Directory == 0;
    }
    internal static bool Matches(SafeFileHandle h,string path) {
        var name = new StringBuilder(32768);
        uint count = GetFinalPathNameByHandleW(h,name,(uint)name.Capacity,0);
        string expected = Path.GetFullPath(path);
        string actual = name.ToString();
        if (actual.StartsWith(@"\\?\UNC\",StringComparison.OrdinalIgnoreCase)) actual = @"\\" + actual.Substring(8);
        else if (actual.StartsWith(@"\\?\",StringComparison.Ordinal)) actual = actual.Substring(4);
        return count > 0 && count < name.Capacity && String.Equals(actual,expected,StringComparison.OrdinalIgnoreCase);
    }

    internal static bool Held(string folder) {
        if (!Path.IsPathRooted(folder)) return false;
        try { using (new FileStream(Path.Combine(folder,"session.lock"),FileMode.Open,FileAccess.Read,FileShare.ReadWrite | FileShare.Delete)) return false; }
        catch (IOException e) { int code = e.HResult & 0xFFFF; return code == 32 || code == 33; }
        catch (UnauthorizedAccessException) { return false; }
        catch (NotSupportedException) { return false; }
        catch (System.Security.SecurityException) { return false; }
    }
}
}
