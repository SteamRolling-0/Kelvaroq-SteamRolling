#if KELVAROQ_PC_BIND
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;

namespace Kelvaroq {
internal static class SetupScope {
    internal const string Worker = "/machineinstall";
    internal const int PersonalizationFailed = 32;

    internal static bool Enabled { get { return Environment.GetEnvironmentVariable("KELVAROQ_SETUP_ALL_USERS") != "0"; } }

    internal static ProcessStartInfo Elevation(bool allUsers,bool elevated,string arguments) {
        if (!Enabled || !allUsers || elevated) return null;
        string self = Assembly.GetExecutingAssembly().Location;
        return new ProcessStartInfo(self,Worker + " /S /ALLUSERS " + arguments) {
            UseShellExecute = true, Verb = "runas", WorkingDirectory = Path.GetDirectoryName(self)
        };
    }

    internal static ProcessStartInfo Staged(string exe,string args,string claim) {
        if (Environment.GetEnvironmentVariable("KELVAROQ_SETUP_PREFLIGHT") == "0" ||
                Environment.GetEnvironmentVariable("KELVAROQ_SETUP_STAGE") == "0" ||
                String.IsNullOrEmpty(claim) || !TesterField.Format.IsMatch(claim))
            throw new SetupProblem("failPersonalization");
        var start = new ProcessStartInfo(exe,args) { UseShellExecute = false, WorkingDirectory = Path.GetDirectoryName(exe) };
        start.EnvironmentVariables["KELVAROQ_SETUP_MANIFEST"] = claim;
        return start;
    }

    internal static bool DeliveryMatches(Payload payload,string expected,string version) {
        return payload != null && payload.Embedded && payload.version == version && !String.IsNullOrEmpty(expected) &&
            System.Text.RegularExpressions.Regex.IsMatch(expected,@"\A[a-f0-9]{64}\z") &&
            String.Equals(payload.sha256,expected,StringComparison.OrdinalIgnoreCase);
    }

    internal static bool VerifyDelivery(Payload payload) {
        var version = Assembly.GetExecutingAssembly().GetCustomAttributes(typeof(AssemblyInformationalVersionAttribute),false)
            .Cast<AssemblyInformationalVersionAttribute>().Single().InformationalVersion;
        if (!SetupPlaces.TestMode || SetupPlaces.Elevated ||
            !DeliveryMatches(payload,Environment.GetEnvironmentVariable("KELVAROQ_PROOF_PAYLOAD"),version) ||
            Environment.GetEnvironmentVariable("KELVAROQ_SETUP_SIGNED_PROBE") != "1") return false;
        string folder = BackendRun.NewFolder();
        try {
            string exe = payload.Extract(folder,v => {});
            string claim = TesterField.Read(Assembly.GetExecutingAssembly().Location);
            string invalid = claim.Substring(0,claim.Length - 1) + (claim.EndsWith("0",StringComparison.Ordinal) ? "1" : "0");
            foreach (bool good in new[]{true,false}) {
                string progress = Path.Combine(folder,good ? "valid" : "invalid");
                string target = Path.Combine(folder,"untouched");
                string args = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /VERIFYDELIVERY /DIR=" +
                    BackendRun.Quote(target) + " /PROGRESS=" + BackendRun.Quote(progress);
                using (var p = Process.Start(Staged(exe,args,good ? claim : invalid))) {
                    if (p == null || !p.WaitForExit(180000) || p.ExitCode != 7 || Directory.Exists(target) ||
                        File.ReadAllText(progress).Trim() != (good ? "verified 1 1" : "rejected 0 1")) return false;
                }
            }
            return true;
        } finally {
            try { Directory.Delete(folder,true); }
            catch (IOException) {}
            catch (UnauthorizedAccessException) {}
        }
    }

    internal static void Personalize(string folder,bool verifyOnly) {
        string setup = Assembly.GetExecutingAssembly().Location;
        string desktop = Path.Combine(folder,"kelvaroq-desktop.exe");
        string publisher = Payload.Signer(setup);
        if (publisher == null || publisher != Payload.Signer(desktop)) throw new SetupProblem("failPayload");
        Apply(desktop,TesterField.Read(setup),verifyOnly);
    }

    internal static void Apply(string desktop,string claim,bool verifyOnly) {
        if (!verifyOnly) TesterField.Install(desktop,claim);
        if (TesterField.Read(desktop) != claim) throw new InvalidDataException();
    }
}
}
#endif
