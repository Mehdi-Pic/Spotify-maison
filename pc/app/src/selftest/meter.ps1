# Reads the peak level of one process's audio session on the default output device
# (IAudioMeterInformation): proof that non-silent samples reach the device. Used by the
# audio-live self-test.
# Usage: meter.ps1 <process id> <seconds> <folder>
# Writes <folder>\ready once set up, waits for <folder>\go, measures, writes <folder>\peak.json.
param([int]$ProcessId, [double]$Seconds, [string]$Dir)
$ErrorActionPreference = 'Stop'
$out = Join-Path $Dir 'peak.json'
try {
  Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Threading;

[ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumerator {}

[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDeviceEnumerator {
  int EnumAudioEndpoints(int flow, int mask, out IntPtr devices);
  int GetDefaultAudioEndpoint(int flow, int role, out IMMDevice device);
}
[Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IMMDevice {
  int Activate(ref Guid iid, int ctx, IntPtr p, [MarshalAs(UnmanagedType.IUnknown)] out object o);
}
[Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioSessionManager2 {
  int GetAudioSessionControl(IntPtr a, int b, out IntPtr c);
  int GetSimpleAudioVolume(IntPtr a, int b, out IntPtr c);
  int GetSessionEnumerator(out IAudioSessionEnumerator e);
}
[Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioSessionEnumerator {
  int GetCount(out int n);
  int GetSession(int i, [MarshalAs(UnmanagedType.IUnknown)] out object s);
}
[Guid("bfb7ff88-7239-4fc9-8fa2-07c950be9c6d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioSessionControl2 {
  int GetState(out int s); int GetDisplayName(out IntPtr n); int SetDisplayName(IntPtr n, IntPtr g);
  int GetIconPath(out IntPtr p); int SetIconPath(IntPtr p, IntPtr g); int GetGroupingParam(out Guid g);
  int SetGroupingParam(IntPtr g, IntPtr c); int RegisterAudioSessionNotification(IntPtr n);
  int UnregisterAudioSessionNotification(IntPtr n);
  int GetSessionIdentifier(out IntPtr s); int GetSessionInstanceIdentifier(out IntPtr s);
  int GetProcessId(out uint pid);
}
[Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAudioMeterInformation { int GetPeakValue(out float peak); }

public static class Meter {
  // Every reading: ms since the start, peak.
  public static System.Collections.Generic.List<double[]> Series = new System.Collections.Generic.List<double[]>();
  static IAudioMeterInformation Find(uint pid) {
    var en = (IMMDeviceEnumerator)new MMDeviceEnumerator();
    IMMDevice dev; Marshal.ThrowExceptionForHR(en.GetDefaultAudioEndpoint(0, 1, out dev));
    var iid = typeof(IAudioSessionManager2).GUID; object o;
    Marshal.ThrowExceptionForHR(dev.Activate(ref iid, 23, IntPtr.Zero, out o));
    IAudioSessionEnumerator list; Marshal.ThrowExceptionForHR(((IAudioSessionManager2)o).GetSessionEnumerator(out list));
    int n; list.GetCount(out n);
    for (int i = 0; i < n; i++) {
      object s; list.GetSession(i, out s);
      uint p; ((IAudioSessionControl2)s).GetProcessId(out p);
      if (p == pid) return (IAudioMeterInformation)s;
    }
    return null;
  }
  // The session, waiting up to 10 s for the app to open its stream.
  static IAudioMeterInformation Wait(uint pid) {
    for (int i = 0; i < 100; i++) { var m = Find(pid); if (m != null) return m; Thread.Sleep(100); }
    return null;
  }
  // Waits for the session, writes <dir>\ready, waits for <dir>\go, then measures.
  public static float[] Run(uint pid, double seconds, string dir) {
    var m = Wait(pid);
    if (m == null) throw new Exception("no audio session for process " + pid + " on the default output device");
    System.IO.File.WriteAllText(System.IO.Path.Combine(dir, "ready"), "ready");
    var go = System.IO.Path.Combine(dir, "go");
    var deadline = DateTime.UtcNow.AddSeconds(30);
    while (!System.IO.File.Exists(go)) { if (DateTime.UtcNow > deadline) throw new Exception("no go signal"); Thread.Sleep(5); }
    return Measure(m, seconds);
  }
  // Highest peak over the time, read every 10 ms; and how many readings were above silence.
  static float[] Measure(IAudioMeterInformation m, double seconds) {
    float max = 0; int loud = 0, all = 0;
    var start = DateTime.UtcNow; Series.Clear();
    var end = DateTime.UtcNow.AddSeconds(seconds);
    while (DateTime.UtcNow < end) {
      float p; m.GetPeakValue(out p); all++;
      if (p > max) max = p;
      if (p > 0.001f) loud++;
      Series.Add(new double[] { Math.Round((DateTime.UtcNow - start).TotalMilliseconds), p });
      Thread.Sleep(10);
    }
    return new float[] { max, loud, all };
  }
}
"@
  $r = [Meter]::Run([uint32]$ProcessId, $Seconds, $Dir)
  $res = @{ peak = $r[0]; loud = $r[1]; readings = $r[2]; series = [Meter]::Series }
} catch {
  $res = @{ error = $_.Exception.Message }
}
$res | ConvertTo-Json -Compress -Depth 4 | Set-Content -Encoding utf8 $out
